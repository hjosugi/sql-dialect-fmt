//! DDL statements: `CREATE` (tables, views, routines, policies, and the named-object kinds),
//! `DROP`, `ALTER`, and `COMMENT ON`.

use sql_dialect_fmt_syntax::SyntaxKind::*;

use crate::parser::{ContextualKeyword, Parser};

use super::{
    at_block_start, at_stmt_terminator, balanced_parens, balanced_token_run_until, block_stmt,
    call_stmt, column_list, copy_stmt, dml, expr, name_ref, option_value, query_expr, type_name,
};

const CREATE_MODIFIER_CONTEXTUAL_WORDS: &[ContextualKeyword] = &[
    ContextualKeyword::Materialized,
    ContextualKeyword::Local,
    ContextualKeyword::Global,
];

const NAMED_OBJECT_CONTEXTUAL_WORDS: &[ContextualKeyword] = &[
    ContextualKeyword::Schema,
    ContextualKeyword::Database,
    ContextualKeyword::Alert,
    ContextualKeyword::Stage,
    ContextualKeyword::Sequence,
    ContextualKeyword::Stream,
    ContextualKeyword::Dynamic,
    ContextualKeyword::Semantic,
    ContextualKeyword::File,
    ContextualKeyword::Tag,
];

const SEMANTIC_VIEW_CLAUSE_CONTEXTUAL_WORDS: &[ContextualKeyword] = &[
    ContextualKeyword::Tables,
    ContextualKeyword::Relationships,
    ContextualKeyword::Facts,
    ContextualKeyword::Dimensions,
    ContextualKeyword::Metrics,
    ContextualKeyword::AiSqlGeneration,
    ContextualKeyword::AiQuestionCategorization,
    ContextualKeyword::AiVerifiedQueries,
];

const SEMANTIC_VIEW_CONTEXTUAL_WORDS: &[ContextualKeyword] = &[
    ContextualKeyword::Tables,
    ContextualKeyword::Relationships,
    ContextualKeyword::Facts,
    ContextualKeyword::Dimensions,
    ContextualKeyword::Metrics,
    ContextualKeyword::Public,
    ContextualKeyword::Private,
    ContextualKeyword::Primary,
    ContextualKeyword::Key,
    ContextualKeyword::References,
    ContextualKeyword::Synonyms,
    ContextualKeyword::Labels,
    ContextualKeyword::AiSqlGeneration,
    ContextualKeyword::AiQuestionCategorization,
    ContextualKeyword::AiVerifiedQueries,
    ContextualKeyword::Question,
    ContextualKeyword::VerifiedAt,
    ContextualKeyword::OnboardingQuestion,
    ContextualKeyword::VerifiedBy,
    ContextualKeyword::Tag,
];

const DDL_CONSTRAINT_START_CONTEXTUAL_WORDS: &[ContextualKeyword] = &[
    ContextualKeyword::Constraint,
    ContextualKeyword::Primary,
    ContextualKeyword::Unique,
    ContextualKeyword::Foreign,
    ContextualKeyword::Check,
];

const DDL_CONTEXTUAL_WORDS: &[ContextualKeyword] = &[
    ContextualKeyword::Default,
    ContextualKeyword::Primary,
    ContextualKeyword::Key,
    ContextualKeyword::Unique,
    ContextualKeyword::Foreign,
    ContextualKeyword::References,
    ContextualKeyword::Constraint,
    ContextualKeyword::Check,
    ContextualKeyword::Collate,
    ContextualKeyword::Comment,
    ContextualKeyword::Cluster,
    ContextualKeyword::Clone,
    ContextualKeyword::Cascade,
    ContextualKeyword::Restrict,
    ContextualKeyword::Materialized,
    ContextualKeyword::Masking,
    ContextualKeyword::Policy,
    ContextualKeyword::Access,
    ContextualKeyword::Tag,
    ContextualKeyword::AllowedValues,
    ContextualKeyword::Propagate,
    ContextualKeyword::ExemptOtherPolicies,
];

// ---- DDL (Phase 7) ----

/// `IF [NOT] EXISTS`, tolerated wherever Snowflake allows it.
fn if_exists_clause(p: &mut Parser) {
    if p.at(IF_KW) {
        p.bump(IF_KW);
        p.eat(NOT_KW);
        p.eat(EXISTS_KW);
    }
}

pub(super) fn create_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(CREATE_KW);
    if p.at(OR_KW) {
        p.bump(OR_KW);
        if p.at(REPLACE_KW) {
            p.bump(REPLACE_KW);
        } else {
            p.expect(ALTER_KW);
        }
    }
    // Modifiers before the object kind (SECURE / TEMPORARY / TRANSIENT / MATERIALIZED / ...). Stop
    // at the object-kind word so the right sub-rule sees it; also stop at a query/body `AS` and the
    // statement end so a malformed prefix can never run away.
    while !(at_object_kind(p) && !p.nth_at(1, EQ)) && !at_stmt_terminator(p) && !at_create_body(p) {
        // Contextual modifier words (`MATERIALIZED`, `LOCAL`, `GLOBAL`) precede the object kind;
        // up-case them like keywords. Reserved modifiers (SECURE/TEMP/TRANSIENT/…) up-case already.
        if p.nth_any_contextual(0, CREATE_MODIFIER_CONTEXTUAL_WORDS) {
            p.bump_as(CONTEXTUAL_KEYWORD);
        } else {
            p.bump_any();
        }
    }
    if p.at(VIEW_KW) {
        create_view(p);
    } else if p.at(TABLE_KW) {
        create_table(p);
    } else if p.at(PROCEDURE_KW) || p.at(FUNCTION_KW) {
        create_routine(p);
    } else if at_policy_object_kind(p) {
        create_policy(p);
    } else if at_named_object_kind(p) && !p.nth_at(1, EQ) {
        create_object(p);
    } else {
        create_other(p);
    }
    m.complete(p, CREATE_STMT);
}

/// At the keyword/word that names the kind of object being created: a reserved object keyword
/// (`TABLE`, `VIEW`, `PROCEDURE`, `FUNCTION`, `TASK`, `WAREHOUSE`) or one of the contextual object
/// words (`SCHEMA`, `DATABASE`, `STAGE`, `SEQUENCE`, `STREAM`, `PIPE`, `DYNAMIC` table,
/// `FILE` format).
fn at_object_kind(p: &Parser) -> bool {
    p.at(TABLE_KW)
        || p.at(VIEW_KW)
        || p.at(PROCEDURE_KW)
        || p.at(FUNCTION_KW)
        || at_policy_object_kind(p)
        || at_named_object_kind(p)
}

/// At a Phase-7 "named object" kind — the property-region creates this rule structures
/// (`SCHEMA`/`DATABASE`/`WAREHOUSE`/`STAGE`/`SEQUENCE`/`STREAM`/`PIPE`/`TASK`/`DYNAMIC TABLE`/
/// `SEMANTIC VIEW`/`FILE FORMAT`).
fn at_named_object_kind(p: &Parser) -> bool {
    p.at(TASK_KW)
        || p.at(WAREHOUSE_KW)
        || (p.dialect().supports_pipe_ddl() && p.nth_contextual(0, ContextualKeyword::Pipe))
        || p.nth_any_contextual(0, NAMED_OBJECT_CONTEXTUAL_WORDS)
}

/// `CREATE MASKING POLICY` / `CREATE ROW ACCESS POLICY`.
fn at_policy_object_kind(p: &Parser) -> bool {
    (p.nth_contextual(0, ContextualKeyword::Masking)
        && p.nth_contextual(1, ContextualKeyword::Policy))
        || (p.at(ROW_KW)
            && p.nth_contextual(1, ContextualKeyword::Access)
            && p.nth_contextual(2, ContextualKeyword::Policy))
}

/// `CREATE [OR REPLACE] [modifiers] <kind> [IF NOT EXISTS] <name> <property>* [<clause>]* [AS <body>]`
/// for the object kinds whose body is a property region rather than a column list:
/// SCHEMA / DATABASE / WAREHOUSE / STAGE / SEQUENCE / FILE FORMAT, plus the body-bearing
/// STREAM (`ON TABLE …`), TASK (`SCHEDULE = … AFTER … AS <sql>`), DYNAMIC TABLE
/// (`TARGET_LAG = … WAREHOUSE = … AS <query>`), and PIPE (`AUTO_INGEST = … AS COPY INTO …`).
///
/// The object-kind word and any optional column list are kept inline on the `CREATE_STMT` header;
/// each property (`KEY = value`, `KEY = ( … )`, or a bare flag word) becomes an [`OBJECT_PROPERTY`],
/// the stream source a [`STREAM_SOURCE`], a task predecessor list a [`TASK_AFTER`], and the
/// `AS <body>` is parsed structurally so it lays out like any other query/statement.
fn create_object(p: &mut Parser) {
    // The object-kind word(s): one word, or the two-word `FILE FORMAT` / `DYNAMIC TABLE`.
    object_kind_words(p);
    if_exists_clause(p);
    if p.at_name() {
        name_ref(p);
    }
    // A few object kinds carry a column list (DYNAMIC TABLE, sometimes STREAM); keep it inline.
    if p.at(L_PAREN) {
        column_def_list(p);
    }
    p.eat(WITH_KW); // optional `WITH` before the property region (e.g. CREATE WAREHOUSE w WITH …)
    object_property_region(p);
    if at_create_body(p) {
        p.bump(AS_KW);
        create_body(p);
    }
}

/// Consume the object-kind word(s): the two-word kinds `FILE FORMAT` and `DYNAMIC TABLE`, otherwise
/// a single word. `FILE`/`DYNAMIC` are contextual, so they round-trip and the formatter up-cases the
/// whole kind via the [`OBJECT_PROPERTY`]-free header walk.
fn object_kind_words(p: &mut Parser) {
    if p.nth_contextual(0, ContextualKeyword::File) {
        p.bump_as(CONTEXTUAL_KEYWORD); // FILE
        if p.nth_contextual(0, ContextualKeyword::Format) {
            p.bump_as(CONTEXTUAL_KEYWORD); // FORMAT
        }
    } else if p.nth_contextual(0, ContextualKeyword::Dynamic) {
        p.bump_as(CONTEXTUAL_KEYWORD); // DYNAMIC
        if p.at(TABLE_KW) {
            p.bump(TABLE_KW);
        }
    } else if p.nth_contextual(0, ContextualKeyword::Semantic) {
        p.bump_as(CONTEXTUAL_KEYWORD); // SEMANTIC
        if p.at(VIEW_KW) {
            p.bump(VIEW_KW);
        }
    } else if p.nth_contextual(0, ContextualKeyword::Tag) {
        p.bump_as(CONTEXTUAL_KEYWORD);
    } else if p.nth_contextual(0, ContextualKeyword::Database)
        && p.nth_contextual(1, ContextualKeyword::Role)
    {
        p.bump_as(CONTEXTUAL_KEYWORD);
        p.bump_as(CONTEXTUAL_KEYWORD);
    } else if p.at_keyword() {
        // A reserved object keyword (TASK / WAREHOUSE / TABLE / …) — already up-cased by bump_any.
        p.bump_any();
    } else {
        // SCHEMA / DATABASE / STAGE / SEQUENCE / STREAM — contextual words, up-cased like keywords.
        p.bump_as(CONTEXTUAL_KEYWORD);
    }
}

/// `CREATE [OR REPLACE|OR ALTER] {MASKING POLICY|ROW ACCESS POLICY} <name>
/// AS (<arg> <type>[, ...]) RETURNS <type> -> <expr> [options...]`.
///
/// The signature and policy expression surface is intentionally kept as an inline token run: it is
/// expression-like but open-ended, and semicolon-free in valid Snowflake DDL. This gets clean
/// parsing, keyword casing, and lossless formatting without pretending to fully type-check the
/// policy language.
fn create_policy(p: &mut Parser) {
    policy_kind_words(p);
    if_exists_clause(p);
    if p.at_name() {
        name_ref(p);
    }
    while !at_stmt_terminator(p) {
        bump_ddl_word(p);
    }
}

fn policy_kind_words(p: &mut Parser) {
    if p.nth_contextual(0, ContextualKeyword::Masking) {
        p.bump_as(CONTEXTUAL_KEYWORD); // MASKING
        if p.nth_contextual(0, ContextualKeyword::Policy) {
            p.bump_as(CONTEXTUAL_KEYWORD); // POLICY
        }
    } else {
        p.bump(ROW_KW);
        if p.nth_contextual(0, ContextualKeyword::Access) {
            p.bump_as(CONTEXTUAL_KEYWORD); // ACCESS
        }
        if p.nth_contextual(0, ContextualKeyword::Policy) {
            p.bump_as(CONTEXTUAL_KEYWORD); // POLICY
        }
    }
}

/// The defensive property/clause region of an object DDL, terminated by an `AS <body>`, `;`, or EOF.
/// Each iteration must make progress: every branch bumps at least one token, and the catch-all bumps
/// the current token into an [`OBJECT_PROPERTY`] so a surprise token can never stall the loop.
fn object_property_region(p: &mut Parser) {
    while !at_create_body(p) && !at_stmt_terminator(p) {
        if p.dialect().supports_semantic_view() && at_semantic_view_clause_start(p) {
            semantic_view_clause(p);
        } else if p.at(ON_KW) {
            stream_source(p);
        } else if p.at(AFTER_KW) {
            task_after(p);
        } else if p.at(IF_KW) && p.nth_at(1, L_PAREN) {
            // CREATE ALERT … IF (EXISTS (<query>)) THEN <action>.
            let m = p.start();
            p.bump(IF_KW);
            expr(p);
            m.complete(p, OBJECT_PROPERTY);
            if p.at(THEN_KW) {
                p.bump(THEN_KW);
                create_body(p);
            }
        } else if p.at(WHEN_KW) {
            // CREATE TASK … WHEN <boolean_expr>.
            let m = p.start();
            p.bump(WHEN_KW);
            expr(p);
            m.complete(p, OBJECT_PROPERTY);
        } else {
            object_property(p);
        }
    }
}

/// A top-level `CREATE SEMANTIC VIEW` clause. The Snowflake surface is wide and evolving:
/// `TABLES (...)`, `RELATIONSHIPS (...)`, `FACTS (...)`, `DIMENSIONS (...)`, `METRICS (...)`,
/// AI instruction clauses, `WITH TAG (...)`, and `COPY GRANTS`. We structure the top-level clause
/// and the outer comma-separated list items while keeping each item body lossless.
fn semantic_view_clause(p: &mut Parser) {
    let m = p.start();
    if p.at(WITH_KW) {
        p.bump(WITH_KW);
        if p.nth_contextual(0, ContextualKeyword::Tag) {
            p.bump_as(CONTEXTUAL_KEYWORD);
        }
        if p.at(L_PAREN) {
            semantic_view_paren_list(p);
        }
    } else if p.at(COPY_KW) {
        p.bump(COPY_KW);
        p.eat(GRANTS_KW);
    } else {
        semantic_view_word(p);
        if p.at(L_PAREN) {
            semantic_view_paren_list(p);
        } else if !at_semantic_view_clause_start(p)
            && !p.at(SEMICOLON)
            && !p.at_eof()
            && !at_create_body(p)
        {
            // `AI_SQL_GENERATION '<instruction>'` and
            // `AI_QUESTION_CATEGORIZATION '<instruction>'` carry a single literal value.
            semantic_view_word(p);
        }
    }
    m.complete(p, SEMANTIC_VIEW_CLAUSE);
}

fn at_semantic_view_clause_start(p: &Parser) -> bool {
    p.nth_any_contextual(0, SEMANTIC_VIEW_CLAUSE_CONTEXTUAL_WORDS)
        || (p.at(WITH_KW) && p.nth_contextual(1, ContextualKeyword::Tag))
        || (p.at(COPY_KW) && p.nth_at(1, GRANTS_KW))
}

fn semantic_view_paren_list(p: &mut Parser) {
    p.bump(L_PAREN);
    if !p.at(R_PAREN) {
        semantic_view_item(p);
        while p.eat(COMMA) {
            if p.at(R_PAREN) {
                break;
            }
            semantic_view_item(p);
        }
    }
    p.expect(R_PAREN);
}

fn semantic_view_item(p: &mut Parser) {
    let m = p.start();
    balanced_token_run_until(p, |p| p.at(COMMA) || p.at(R_PAREN), semantic_view_word);
    m.complete(p, SEMANTIC_VIEW_ITEM);
}

fn semantic_view_word(p: &mut Parser) {
    if is_semantic_view_contextual_word(p) {
        p.bump_as(CONTEXTUAL_KEYWORD);
    } else {
        p.bump_any();
    }
}

fn is_semantic_view_contextual_word(p: &Parser) -> bool {
    p.nth_any_contextual(0, SEMANTIC_VIEW_CONTEXTUAL_WORDS)
}

/// One object property: `KEY = value`, `KEY = ( … )`, the unset/no-prefixed flags (`NOORDER`), or a
/// bare flag word. Always consumes at least one token.
fn object_property(p: &mut Parser) {
    let m = p.start();
    // Clauses of several words and a name, which would otherwise be a property each.
    if p.nth_contextual(0, ContextualKeyword::Clone) {
        p.bump_as(CONTEXTUAL_KEYWORD); // CLONE
        if p.at_name() {
            name_ref(p);
        }
        if super::query::at_time_travel(p) {
            super::query::time_travel(p);
        }
        m.complete(p, OBJECT_PROPERTY);
        return;
    }
    if p.at(FROM_KW) && p.nth_contextual(1, ContextualKeyword::Share) {
        p.bump(FROM_KW);
        p.bump_as(CONTEXTUAL_KEYWORD); // SHARE
        if p.at_name() {
            name_ref(p);
        }
        m.complete(p, OBJECT_PROPERTY);
        return;
    }
    if p.nth_contextual(0, ContextualKeyword::Managed)
        && p.nth_contextual(1, ContextualKeyword::Access)
    {
        p.bump_as(CONTEXTUAL_KEYWORD);
        p.bump_as(CONTEXTUAL_KEYWORD);
        m.complete(p, OBJECT_PROPERTY);
        return;
    }
    let is_allowed_values = p.nth_contextual(0, ContextualKeyword::AllowedValues);
    let is_tag = p.nth_contextual(0, ContextualKeyword::Tag) && p.nth_at(1, L_PAREN);
    if is_allowed_values || is_tag {
        p.bump_as(CONTEXTUAL_KEYWORD);
    } else {
        p.bump_any(); // the property name / flag word (kept verbatim; values are case-sensitive)
    }
    if p.eat(EQ) {
        if p.at(L_PAREN) {
            balanced_parens(p); // KEY = ( sub-option = value, … ) — e.g. FILE_FORMAT = (TYPE = 'CSV')
        } else if !at_create_body(p) && !at_stmt_terminator(p) {
            option_value(p); // a literal / bare-word / qualified-name / @stage value
        }
        // Some values carry trailing units as separate words: `START WITH 1`, `INCREMENT BY 1`.
        while at_property_value_tail(p) {
            p.bump_any();
        }
    } else if is_allowed_values {
        while at_allowed_values_tail(p) {
            p.bump_any();
        }
    } else {
        // Bare option words like `START WITH 1` / `INCREMENT BY 1` where the `=` is omitted, or a
        // standalone flag (`NOORDER`). Absorb the immediate value tail so it stays on one line.
        if p.at(L_PAREN) {
            balanced_parens(p); // `TAG (...)`, `CONTACT (...)`
        }
        while at_property_value_tail(p) {
            p.bump_any();
        }
    }
    m.complete(p, OBJECT_PROPERTY);
}

/// Continuation of `CREATE TAG ... ALLOWED_VALUES 'a', 'b', ...`.
fn at_allowed_values_tail(p: &Parser) -> bool {
    if p.at(COMMA) {
        return true;
    }
    let starts_new_property = p.nth_at(1, EQ);
    !starts_new_property
        && !p.at(SEMICOLON)
        && !p.at(ON_KW)
        && !p.at(AFTER_KW)
        && !p.at(WHEN_KW)
        && !at_create_body(p)
        && !p.at_eof()
        && (p.at(STRING) || p.at(INT_NUMBER) || p.at(FLOAT_NUMBER))
}

/// A continuation token of the current property's value: a `WITH`/`BY` connector or a literal/word
/// that is not the start of the next property, a clause, or the body. Keeps `START WITH 1` and
/// `INCREMENT BY 1` (the `=`-less sequence forms) together on one line.
fn at_property_value_tail(p: &Parser) -> bool {
    if p.at(WITH_KW) || p.at(BY_KW) {
        return true;
    }
    // A bare value word/literal that is not itself a new `KEY = …` property and not a clause/body.
    let starts_new_property = p.nth_at(1, EQ);
    !starts_new_property
        && !p.at(SEMICOLON)
        && !p.at(ON_KW)
        && !p.at(AFTER_KW)
        && !p.at(WHEN_KW)
        && !at_create_body(p)
        && !p.at_eof()
        && (p.at(INT_NUMBER) || p.at(FLOAT_NUMBER) || p.at(STRING) || p.at(VARIABLE))
}

/// A stream's `ON { TABLE | VIEW | STAGE } <name> [ { AT | BEFORE } ( … ) ]` source clause.
fn stream_source(p: &mut Parser) {
    let m = p.start();
    p.bump(ON_KW);
    // The source object kind word (TABLE / VIEW / STAGE / EXTERNAL TABLE …) then the name.
    if p.at(TABLE_KW) || p.at(VIEW_KW) {
        p.bump_any();
    } else if p.nth_contextual(0, ContextualKeyword::Stage) {
        p.bump_as(CONTEXTUAL_KEYWORD);
    } else if p.at_keyword() {
        p.bump_any();
    }
    if p.at_name() {
        name_ref(p);
    }
    // Optional time-travel: `AT ( … )` / `BEFORE ( … )`.
    if p.nth_contextual(0, ContextualKeyword::At) || p.nth_contextual(0, ContextualKeyword::Before)
    {
        p.bump_as(CONTEXTUAL_KEYWORD);
        if p.at(L_PAREN) {
            balanced_parens(p);
        }
    }
    m.complete(p, STREAM_SOURCE);
}

/// A task's `AFTER <pred> [, <pred>]*` predecessor list.
fn task_after(p: &mut Parser) {
    let m = p.start();
    p.bump(AFTER_KW);
    if p.at_name() {
        name_ref(p);
        while p.eat(COMMA) {
            if p.at_name() {
                name_ref(p);
            } else {
                break;
            }
        }
    }
    m.complete(p, TASK_AFTER);
}

/// The `<body>` after `AS` in a body-bearing object DDL: a query (TASK over a SELECT, DYNAMIC TABLE),
/// a DML statement (TASK), a `COPY INTO` load (PIPE), a scripting block, or a parenthesized query.
/// Parsed structurally so it lays out like a standalone statement.
fn create_body(p: &mut Parser) {
    if p.dialect().supports_copy_into() && p.at(COPY_KW) {
        copy_stmt(p);
    } else if p.dialect().supports_copy_into()
        && p.at(L_PAREN)
        && p.nth_at(1, COPY_KW)
        && p.nth_at(2, INTO_KW)
    {
        // Snowflake also accepts `CREATE PIPE ... AS (COPY INTO ...)`. Keep the wrapper as a
        // SUBQUERY-shaped node so the formatter preserves and indents the parentheses while the
        // inner COPY statement still receives its structural lowering.
        let m = p.start();
        p.bump(L_PAREN);
        copy_stmt(p);
        p.expect(R_PAREN);
        m.complete(p, SUBQUERY);
    } else if p.at(SELECT_KW)
        || p.at(WITH_KW)
        || p.at(VALUES_KW)
        || (p.at(L_PAREN) && (p.nth_at(1, SELECT_KW) || p.nth_at(1, WITH_KW)))
    {
        query_expr(p);
    } else if p.at(INSERT_KW) {
        dml::insert_stmt(p);
    } else if p.at(UPDATE_KW) {
        dml::update_stmt(p);
    } else if p.at(DELETE_KW) {
        dml::delete_stmt(p);
    } else if p.at(MERGE_KW) {
        dml::merge_stmt(p);
    } else if p.at(CALL_KW) {
        call_stmt(p);
    } else if at_block_start(p) {
        block_stmt(p);
    } else if !at_stmt_terminator(p) {
        // An unmodeled body shape: keep it as an expression statement so it still round-trips.
        let m = p.start();
        expr(p);
        m.complete(p, EXPR_STMT);
    }
}

/// Object kinds this rule does not specialize. Their open-ended header stays a lenient token run,
/// but an unambiguous `AS <query>` tail is parsed structurally so new/preview CTAS-like objects get
/// the same query formatting as the object kinds known to this parser. Other `AS` surfaces (for
/// example a policy's `AS (<args>) RETURNS ...`) remain verbatim and are not mistaken for CTAS.
fn create_other(p: &mut Parser) {
    while !at_stmt_terminator(p) {
        if at_create_query_body(p) {
            p.bump(AS_KW);
            query_expr(p);
            return;
        }
        p.bump_any();
    }
}

/// An `AS` whose next token(s) unambiguously start a query. Keeping this narrower than
/// [`at_create_body`] prevents an unknown policy/object signature beginning `AS (...)` from being
/// parsed as a parenthesized query.
fn at_create_query_body(p: &Parser) -> bool {
    p.at(AS_KW)
        && (p.nth_at(1, SELECT_KW)
            || p.nth_at(1, WITH_KW)
            || p.nth_at(1, VALUES_KW)
            || (p.nth_at(1, L_PAREN)
                && (p.nth_at(2, SELECT_KW) || p.nth_at(2, WITH_KW) || p.nth_at(2, VALUES_KW))))
}

/// At an `AS` that introduces a statement/query body (a task's DML, a dynamic-table query, a pipe's
/// `COPY INTO`, a procedural block) rather than an inline option like
/// `CREATE DATABASE d AS REPLICA OF …`. `COPY` must be followed by `INTO` so a `COPY GRANTS`-style
/// option word is never mistaken for a body.
fn at_create_body(p: &Parser) -> bool {
    p.at(AS_KW)
        && ((p.dialect().supports_copy_into() && p.nth_at(1, COPY_KW) && p.nth_at(2, INTO_KW))
            || (p.dialect().supports_copy_into()
                && p.nth_at(1, L_PAREN)
                && p.nth_at(2, COPY_KW)
                && p.nth_at(3, INTO_KW))
            || p.nth_at(1, SELECT_KW)
            || p.nth_at(1, WITH_KW)
            || p.nth_at(1, VALUES_KW)
            || p.nth_at(1, INSERT_KW)
            || p.nth_at(1, UPDATE_KW)
            || p.nth_at(1, DELETE_KW)
            || p.nth_at(1, MERGE_KW)
            || p.nth_at(1, CALL_KW)
            || p.nth_at(1, BEGIN_KW)
            || p.nth_at(1, L_PAREN))
}

/// `CREATE ... PROCEDURE/FUNCTION name (params) RETURNS ... <options> AS <body>`.
///
/// `RETURNS <type>` and `LANGUAGE <language>` are structured signature clauses; the remaining
/// open-ended option surface stays lenient. Delimited bodies (`$$ … $$` or a quoted string) remain
/// a single token, while unquoted Snowflake Scripting bodies (`AS BEGIN … END` /
/// `AS DECLARE … BEGIN … END`) reuse the block parser so inner `;` separators never split the
/// outer routine statement.
fn create_routine(p: &mut Parser) {
    p.bump_any(); // PROCEDURE or FUNCTION
    name_ref(p);
    if p.at(L_PAREN) {
        column_def_list(p); // parameter list, parsed leniently like column defs
    }
    // Structure the first RETURNS clause (the return type) while leaving a later
    // `RETURNS NULL ON NULL INPUT` behavior phrase in the lenient option run.
    let mut seen_returns = false;
    while !at_routine_body(p) && !at_stmt_terminator(p) {
        if !seen_returns
            && (p.at(RETURNS_KW) || (p.dialect().supports_routine_is_body() && p.at(RETURN_KW)))
        {
            routine_returns_clause(p);
            seen_returns = true;
        } else if p.at(LANGUAGE_KW) {
            routine_language_clause(p);
        } else {
            p.bump_any();
        }
    }
    if at_routine_body(p) {
        if p.at(AS_KW) {
            p.bump(AS_KW);
        } else {
            p.bump(IS_KW); // PL/SQL `IS`
        }
        if p.at(DOLLAR_STRING) || p.at(STRING) {
            p.bump_any(); // the delimited body token
        } else if at_block_start(p) {
            block_stmt(p);
        }
    } else {
        p.error("expected a routine body (AS $$ … $$, AS '…', or AS BEGIN … END)");
    }
}

fn routine_returns_clause(p: &mut Parser) {
    let m = p.start();
    if p.at(RETURN_KW) {
        p.bump(RETURN_KW); // PL/SQL `RETURN <type>`
    } else {
        p.bump(RETURNS_KW);
    }
    if p.at(TABLE_KW) {
        p.bump(TABLE_KW);
        if p.at(L_PAREN) {
            balanced_parens(p);
        }
    } else if !p.at(LANGUAGE_KW) && p.at_name() {
        type_name(p);
    } else {
        p.error("expected a routine return type");
    }
    if p.eat(NOT_KW) {
        p.expect(NULL_KW);
    }
    m.complete(p, ROUTINE_RETURNS_CLAUSE);
}

fn routine_language_clause(p: &mut Parser) {
    let m = p.start();
    p.bump(LANGUAGE_KW);
    if p.at_name() || p.at_keyword() {
        p.bump_any();
    } else {
        p.error("expected a routine language");
    }
    m.complete(p, ROUTINE_LANGUAGE_CLAUSE);
}

/// At `AS` (or PL/SQL `IS`) immediately followed by a routine body (so we don't stop on
/// `EXECUTE AS`).
fn at_routine_body(p: &Parser) -> bool {
    (p.at(AS_KW) || (p.dialect().supports_routine_is_body() && p.at(IS_KW)))
        && (p.nth_at(1, DOLLAR_STRING)
            || p.nth_at(1, STRING)
            || p.nth_at(1, DECLARE_KW)
            || (p.nth_at(1, BEGIN_KW)
                && !p.nth_at(2, SEMICOLON)
                && !p.nth_contextual(2, ContextualKeyword::Transaction)
                && !p.nth_contextual(2, ContextualKeyword::Work)))
}

fn create_view(p: &mut Parser) {
    p.bump(VIEW_KW);
    if_exists_clause(p);
    name_ref(p);
    if p.at(L_PAREN) {
        if has_column_options(p) {
            column_def_list(p); // (a COMMENT '...', b MASKING POLICY p)
        } else {
            column_list(p);
        }
    }
    // Tolerate view options (COMMENT = '...', masking policies, ...) up to the defining query,
    // up-casing recognized DDL words so they format like keywords.
    while !p.at(AS_KW) && !p.at(SELECT_KW) && !p.at(WITH_KW) && !at_stmt_terminator(p) {
        bump_ddl_word(p);
    }
    p.eat(AS_KW);
    if p.at(SELECT_KW) || p.at(WITH_KW) || p.at(VALUES_KW) || p.at(L_PAREN) {
        query_expr(p);
    }
}

/// Whether some entry of the parenthesized column list at hand says more than a name.
fn has_column_options(p: &Parser) -> bool {
    let mut i = 1;
    while i < 4096 {
        if p.nth_at(i, R_PAREN) || p.nth_at(i, EOF) {
            return false;
        }
        if !p.nth_at(i + 1, COMMA) && !p.nth_at(i + 1, R_PAREN) {
            return true;
        }
        if p.nth_at(i + 1, R_PAREN) {
            return false;
        }
        i += 2;
    }
    false
}

fn create_table(p: &mut Parser) {
    p.bump(TABLE_KW);
    if_exists_clause(p);
    name_ref(p);
    if p.at(L_PAREN) {
        column_def_list(p);
    }
    // `CREATE TABLE <name> [SHALLOW|DEEP] CLONE <source> [<time-travel>]` — no CTAS.
    if p.dialect().supports_delta_table_options()
        && (p.nth_contextual(0, ContextualKeyword::Shallow)
            || p.nth_contextual(0, ContextualKeyword::Deep))
        && p.nth_contextual(1, ContextualKeyword::Clone)
    {
        p.bump_as(CONTEXTUAL_KEYWORD);
    }
    if p.nth_contextual(0, ContextualKeyword::Clone) {
        p.bump_as(CONTEXTUAL_KEYWORD); // CLONE
        if p.at_name() {
            name_ref(p);
        }
        if super::query::at_time_travel(p) {
            super::query::time_travel(p);
        }
    }
    // Tolerate table options (CLUSTER BY (...), COMMENT = '...', ...) up to an optional CTAS query,
    // up-casing the recognized DDL words so they format like keywords.
    while !p.at(AS_KW) && !at_stmt_terminator(p) {
        if p.dialect().supports_delta_table_options() && at_databricks_table_option(p) {
            databricks_table_option(p);
        } else {
            bump_ddl_word(p);
        }
    }
    if p.eat(AS_KW) {
        query_expr(p);
    }
}

fn at_databricks_table_option(p: &Parser) -> bool {
    p.at(USING_KW)
        || p.nth_contextual(0, ContextualKeyword::Location)
        || p.nth_contextual(0, ContextualKeyword::Tblproperties)
        || p.nth_contextual(0, ContextualKeyword::Options)
        || p.nth_contextual(0, ContextualKeyword::Comment)
        || (p.nth_contextual(0, ContextualKeyword::Partitioned) && p.nth_at(1, BY_KW))
        || (p.nth_contextual(0, ContextualKeyword::Cluster) && p.nth_at(1, BY_KW))
        || (p.nth_contextual(0, ContextualKeyword::Clustered) && p.nth_at(1, BY_KW))
}

fn databricks_table_option(p: &mut Parser) {
    let m = p.start();
    if p.at(USING_KW) {
        p.bump(USING_KW);
        if p.at_name() {
            name_ref(p);
        } else if !at_databricks_table_option_stop(p) {
            p.bump_any();
        }
    } else if p.nth_contextual(0, ContextualKeyword::Location) {
        p.bump_as(CONTEXTUAL_KEYWORD);
        if !at_databricks_table_option_stop(p) {
            p.bump_any();
        }
    } else if p.nth_contextual(0, ContextualKeyword::Tblproperties)
        || p.nth_contextual(0, ContextualKeyword::Options)
    {
        p.bump_as(CONTEXTUAL_KEYWORD);
        if p.at(L_PAREN) {
            balanced_parens(p);
        } else {
            databricks_table_option_tail(p);
        }
    } else if p.nth_contextual(0, ContextualKeyword::Comment) {
        p.bump_as(CONTEXTUAL_KEYWORD);
        p.eat(EQ);
        if !at_databricks_table_option_stop(p) && !at_databricks_table_option(p) {
            p.bump_any();
        }
    } else if p.nth_contextual(0, ContextualKeyword::Clustered) {
        p.bump_as(CONTEXTUAL_KEYWORD);
        p.expect(BY_KW);
        if p.at(L_PAREN) {
            balanced_parens(p);
        }
        if p.nth_contextual(0, ContextualKeyword::Sorted) {
            p.bump_as(CONTEXTUAL_KEYWORD);
            p.expect(BY_KW);
            if p.at(L_PAREN) {
                balanced_parens(p);
            }
        }
        if p.at(INTO_KW) {
            p.bump(INTO_KW);
            if super::at_expr_start(p) {
                super::expr(p);
            }
            if p.nth_contextual(0, ContextualKeyword::Buckets) {
                p.bump_as(CONTEXTUAL_KEYWORD);
            }
        }
    } else if p.nth_contextual(0, ContextualKeyword::Partitioned)
        || p.nth_contextual(0, ContextualKeyword::Cluster)
    {
        p.bump_as(CONTEXTUAL_KEYWORD);
        p.expect(BY_KW);
        if p.at(L_PAREN) {
            balanced_parens(p);
        } else {
            databricks_table_option_tail(p);
        }
    } else {
        bump_ddl_word(p);
    }
    m.complete(p, OBJECT_PROPERTY);
}

fn databricks_table_option_tail(p: &mut Parser) {
    while !at_databricks_table_option_stop(p) && !at_databricks_table_option(p) {
        if p.at(L_PAREN) {
            balanced_parens(p);
        } else {
            bump_ddl_word(p);
        }
    }
}

fn at_databricks_table_option_stop(p: &Parser) -> bool {
    p.at(AS_KW) || at_stmt_terminator(p)
}

fn column_def_list(p: &mut Parser) {
    let m = p.start();
    p.bump(L_PAREN);
    if !p.at(R_PAREN) {
        column_def(p);
        while p.eat(COMMA) {
            if p.at(R_PAREN) {
                break;
            }
            column_def(p);
        }
    }
    p.expect(R_PAREN);
    m.complete(p, COLUMN_DEF_LIST);
}

/// A column definition or table constraint, captured leniently as `name type constraints...` up to
/// the next top-level comma or the closing paren (balanced inner parens for `NUMBER(10,2)` etc.).
///
/// The structure stays a flat token run (robust against the vast inline-constraint surface), but the
/// recognized constraint words (`NOT NULL`, `DEFAULT`, `PRIMARY KEY`, `UNIQUE`, `FOREIGN KEY`,
/// `REFERENCES`, `CONSTRAINT`, `CHECK`, `COLLATE`, `COMMENT`) are tagged so they up-case like
/// keywords. They remain contextual, so a column literally named `default`/`comment`/`key` still
/// round-trips (it is only ever up-cased, never reparsed differently).
fn column_def(p: &mut Parser) {
    let m = p.start();
    // An out-of-line constraint begins with CONSTRAINT / PRIMARY / UNIQUE / FOREIGN / CHECK. A plain
    // column begins with its name (an identifier — possibly a word that merely *looks* like a DDL
    // option, e.g. a column named `comment`), so that leading token is taken verbatim, never
    // up-cased, before the constraint words that follow it are tagged.
    let starts_with_constraint = p.nth_any_contextual(0, DDL_CONSTRAINT_START_CONTEXTUAL_WORDS);
    // A `(` is not a name: taking it as one would let its `)` close the whole list.
    if !starts_with_constraint && !p.at(L_PAREN) && !p.at(COMMA) && !p.at(R_PAREN) && !p.at_eof() {
        p.bump_any(); // the column name (verbatim, even if it spells a contextual word)
    }
    balanced_token_run_until(p, |p| p.at(COMMA) || p.at(R_PAREN), bump_ddl_word);
    m.complete(p, COLUMN_DEF);
}

/// Consume one token in a lenient DDL run, tagging a recognized constraint/option word as a
/// contextual keyword (so the formatter up-cases it) and everything else verbatim. Real reserved
/// keywords (`NOT`, `NULL`, `BY`, `IN`, …) already up-case via [`Parser::bump_any`].
fn bump_ddl_word(p: &mut Parser) {
    if p.at_keyword() {
        p.bump_any(); // a reserved keyword bumps as itself (already up-cased)
    } else if is_ddl_contextual_word(p) {
        p.bump_as(CONTEXTUAL_KEYWORD); // a contextual DDL word is tagged for up-casing
    } else {
        p.bump_any();
    }
}

/// Whether the current token is a recognized (non-reserved) DDL constraint/option word.
fn is_ddl_contextual_word(p: &Parser) -> bool {
    p.nth_any_contextual(0, DDL_CONTEXTUAL_WORDS)
}

pub(super) fn drop_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(DROP_KW);
    // Object kind (TABLE / VIEW / SCHEMA / ...).
    if !at_stmt_terminator(p) {
        p.bump_any();
    }
    if_exists_clause(p);
    if p.at_name() {
        name_ref(p);
    }
    // Tolerate trailing options (CASCADE / RESTRICT / ...), up-casing the recognized DDL words.
    while !at_stmt_terminator(p) {
        bump_ddl_word(p);
    }
    m.complete(p, DROP_STMT);
}

/// The action-lead words of a structured ALTER statement that are not reserved keywords
/// (`DROP`/`ALTER`/`SET` are reserved and matched by kind).
const ALTER_ACTION_LEAD_CONTEXTUAL_WORDS: &[ContextualKeyword] = &[
    ContextualKeyword::Add,
    ContextualKeyword::Modify,
    ContextualKeyword::Rename,
    ContextualKeyword::Unset,
    ContextualKeyword::Suspend,
    ContextualKeyword::Resume,
    ContextualKeyword::Swap,
    ContextualKeyword::Refresh,
];

/// Non-reserved words recognized inside an ALTER action's lenient token run — tagged so the
/// formatter up-cases them like keywords (`ADD COLUMN`, `RENAME TO`, `ADD SEARCH OPTIMIZATION`,
/// `SET TBLPROPERTIES (...)`, Databricks `ADD COLUMNS (...)`). The DDL constraint/option words
/// (`DEFAULT`, `PRIMARY KEY`, `MASKING POLICY`, `TAG`, …) come from [`DDL_CONTEXTUAL_WORDS`].
const ALTER_RUN_CONTEXTUAL_WORDS: &[ContextualKeyword] = &[
    ContextualKeyword::Column,
    ContextualKeyword::Columns,
    ContextualKeyword::To,
    ContextualKeyword::Search,
    ContextualKeyword::Optimization,
    ContextualKeyword::Tblproperties,
    ContextualKeyword::Options,
];

/// The object kinds whose ALTER statements this parser structures (issue #30): the common
/// Snowflake/Databricks `ALTER TABLE / VIEW / SESSION / WAREHOUSE / TASK` plus the kinds that
/// share the same `<name> <action>[, <action>]*` shape (`SCHEMA`, `DATABASE`, `PIPE`,
/// `MATERIALIZED VIEW`, `DYNAMIC TABLE`). Everything else keeps the historical lenient token run.
fn at_alter_object_kind(p: &Parser) -> bool {
    p.at(TABLE_KW)
        || p.at(VIEW_KW)
        || p.at(WAREHOUSE_KW)
        || p.at(TASK_KW)
        || (p.dialect().supports_pipe_ddl() && p.nth_contextual(0, ContextualKeyword::Pipe))
        || p.nth_contextual(0, ContextualKeyword::Session)
        || p.nth_contextual(0, ContextualKeyword::Schema)
        || p.nth_contextual(0, ContextualKeyword::Database)
        || (p.nth_contextual(0, ContextualKeyword::Materialized) && p.nth_at(1, VIEW_KW))
        || (p.nth_contextual(0, ContextualKeyword::Dynamic) && p.nth_at(1, TABLE_KW))
}

/// `ALTER <kind> [IF EXISTS] <name> <action> [, <action>]*` for the recognized object kinds
/// (issue #30). Each action (`ADD COLUMN …`, `MODIFY COLUMN … SET …`, `RENAME TO …`, `SET k = v`,
/// `UNSET …`, `SUSPEND`/`RESUME`, `SWAP WITH …`) becomes an [`ALTER_ACTION`] node; a `SET` action's
/// `key = value` pairs are structured as [`OBJECT_PROPERTY`] children so `ALTER SESSION SET` /
/// `ALTER WAREHOUSE … SET` lay out one property per line. Unrecognized object kinds and any
/// unmodeled tail keep the historical lenient flat token run, so the statement always round-trips
/// losslessly and never errors the file.
pub(super) fn alter_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump(ALTER_KW);
    if at_alter_object_kind(p) {
        alter_object_kind_words(p);
        if_exists_clause(p);
        // The object name — absent for `ALTER SESSION`, whose next word is already the action
        // (`SET`/`UNSET`), so an action-lead word is never mistaken for a name.
        if p.at_name() && !at_alter_action_start(p, 0) {
            name_ref(p);
        }
        alter_actions(p);
    } else {
        // Unmodeled surface (ALTER USER / PIPE / STAGE / FUNCTION / ACCOUNT / …): flat and lossless.
        while !at_stmt_terminator(p) {
            p.bump_any();
        }
    }
    m.complete(p, ALTER_STMT);
}

/// The object-kind word(s) after `ALTER`: reserved kinds bump as keywords, the contextual kinds
/// (`SESSION`, `SCHEMA`, `DATABASE`, `PIPE`, and the first word of `MATERIALIZED VIEW`/
/// `DYNAMIC TABLE`) are tagged for up-casing.
fn alter_object_kind_words(p: &mut Parser) {
    if p.nth_contextual(0, ContextualKeyword::Materialized) {
        p.bump_as(CONTEXTUAL_KEYWORD); // MATERIALIZED
        p.bump(VIEW_KW);
    } else if p.nth_contextual(0, ContextualKeyword::Dynamic) {
        p.bump_as(CONTEXTUAL_KEYWORD); // DYNAMIC
        p.bump(TABLE_KW);
    } else if p.at_keyword() {
        p.bump_any(); // TABLE / VIEW / WAREHOUSE / TASK
    } else {
        p.bump_as(CONTEXTUAL_KEYWORD); // SESSION / SCHEMA / DATABASE / PIPE
    }
}

/// At the start of an ALTER action, `n` tokens ahead: a reserved lead (`DROP`, `ALTER`, `SET`),
/// a contextual lead word, or `CLUSTER BY`.
fn at_alter_action_start(p: &Parser, n: usize) -> bool {
    p.nth_at(n, DROP_KW)
        || p.nth_at(n, ALTER_KW)
        || p.nth_at(n, SET_KW)
        || p.nth_any_contextual(n, ALTER_ACTION_LEAD_CONTEXTUAL_WORDS)
        || (p.nth_contextual(n, ContextualKeyword::Cluster) && p.nth_at(n + 1, BY_KW))
}

/// The comma-separated action list of a structured ALTER. A top-level comma separates actions only
/// when the next token starts one; otherwise it belongs to the current action's token run
/// (`ADD SEARCH OPTIMIZATION ON EQUALITY(...), SUBSTRING(...)`, `SET a = 1, b = 2`). Any tail that
/// does not start with an action keyword stays a lossless flat run.
fn alter_actions(p: &mut Parser) {
    if at_alter_action_start(p, 0) {
        alter_action(p);
        while p.at(COMMA) && at_alter_action_start(p, 1) {
            p.bump(COMMA);
            alter_action(p);
        }
    }
    // Anything left over (an unmodeled or malformed tail) stays flat and lossless.
    while !at_stmt_terminator(p) {
        p.bump_any();
    }
}

/// One ALTER action: the lead keyword(s), then either a structured `SET` property list or a
/// lenient balanced token run up to the next top-level action comma / statement end.
fn alter_action(p: &mut Parser) {
    let m = p.start();
    if p.at(SET_KW) {
        p.bump(SET_KW);
        alter_set_tail(p);
    } else {
        if p.at_keyword() {
            p.bump_any(); // DROP / ALTER (reserved) — already up-cased
        } else {
            p.bump_as(CONTEXTUAL_KEYWORD); // ADD / MODIFY / RENAME / UNSET / SUSPEND / RESUME / SWAP / …
        }
        alter_action_token_run(p);
    }
    m.complete(p, ALTER_ACTION);
}

/// After a `SET` lead: `key = value [, key = value]*` pairs become [`OBJECT_PROPERTY`] children
/// (`ALTER SESSION SET TIMEZONE = 'UTC', WEEK_START = 1`, `ALTER TASK t SET SCHEDULE = '1 minute'`),
/// while the non-property forms (`SET TAG n = v`, `SET MASKING POLICY …`, `SET DEFAULT …`,
/// `SET NOT NULL`, `SET DATA TYPE …`) stay a lenient token run. Any residue after the pairs is
/// kept losslessly in the same run.
fn alter_set_tail(p: &mut Parser) {
    while at_alter_set_property(p, 0) {
        object_property(p);
        if p.at(COMMA) && at_alter_set_property(p, 1) && !at_alter_action_start(p, 1) {
            p.bump(COMMA);
        }
    }
    alter_action_token_run(p);
}

/// At a `word = …` pair `n` tokens ahead (the `SET` property shape).
fn at_alter_set_property(p: &Parser, n: usize) -> bool {
    (p.nth_at(n, IDENT) || p.nth_at(n, QUOTED_IDENT)) && p.nth_at(n + 1, EQ)
}

/// The lenient body of an ALTER action: a balanced token run that stops at the statement end or a
/// top-level comma that starts the next action, tagging the recognized DDL/ALTER words for casing.
fn alter_action_token_run(p: &mut Parser) {
    balanced_token_run_until(
        p,
        |p| at_stmt_terminator(p) || (p.at(COMMA) && at_alter_action_start(p, 1)),
        bump_alter_word,
    );
}

/// Consume one token of an ALTER action run: reserved keywords as themselves, recognized
/// DDL/ALTER contextual words tagged for up-casing, everything else verbatim.
fn bump_alter_word(p: &mut Parser) {
    if p.at_keyword() {
        p.bump_any();
    } else if is_ddl_contextual_word(p) || p.nth_any_contextual(0, ALTER_RUN_CONTEXTUAL_WORDS) {
        p.bump_as(CONTEXTUAL_KEYWORD);
    } else {
        p.bump_any();
    }
}

/// At a `COMMENT ON …` statement. `comment` is a contextual keyword recognized only before `ON`, so
/// the very common `comment` column/identifier is never mistaken for this statement.
pub(super) fn at_comment_stmt(p: &Parser) -> bool {
    p.nth_contextual(0, ContextualKeyword::Comment)
        && (p.nth_at(1, ON_KW)
            || (p.nth_at(1, IF_KW) && p.nth_at(2, EXISTS_KW) && p.nth_at(3, ON_KW)))
}

/// `COMMENT ON <object> IS '<text>'` (or `COMMENT IF EXISTS …`). Parsed leniently as a flat token
/// run after up-casing the contextual `COMMENT`, so it round-trips and formats inline.
pub(super) fn comment_stmt(p: &mut Parser) {
    let m = p.start();
    p.bump_as(CONTEXTUAL_KEYWORD); // COMMENT
    while !at_stmt_terminator(p) {
        p.bump_any();
    }
    m.complete(p, COMMENT_STMT);
}
