//! Formatting must never change what SQL means: no statement is cut in two, no `;` is invented
//! where it would matter, and comments stay with the code they were written on.

use sql_dialect_fmt_formatter::{
    format, format_range, format_reporting, format_with_diagnostics, FormatOptions, KeywordCase,
};
use sql_dialect_fmt_syntax::Dialect;

fn fmt(source: &str) -> String {
    format(source, &FormatOptions::default())
}

/// Formats once, checks a second pass changes nothing, and returns the result.
fn stable(source: &str) -> String {
    let once = fmt(source);
    assert_eq!(fmt(&once), once, "not idempotent for {source:?}");
    once
}

/// The source cannot be split safely: it stays as written and says why.
fn assert_left_alone(source: &str, dialect: Dialect) {
    let result = format_with_diagnostics(source, &FormatOptions::default().with_dialect(dialect));
    assert_eq!(result.formatted, source);
    assert!(
        !result.parse_errors.is_empty(),
        "no diagnostic for {source:?}"
    );
}

#[test]
fn a_mistyped_clause_is_not_cut_off_its_statement() {
    for dialect in [Dialect::Snowflake, Dialect::Databricks] {
        for source in [
            "update mart.orders set status = 'void' wehre order_id in (101, 102);",
            "delete from t wher id = 1;",
            "begin update t set a = 1 wehre id = 1; end;",
        ] {
            assert_left_alone(source, dialect);
        }
    }
}

#[test]
fn like_escape_and_collate_belong_to_their_condition() {
    assert_eq!(
        stable("delete from u where email not like 'test!_%' escape '!';"),
        "DELETE FROM u\nWHERE email NOT LIKE 'test!_%' ESCAPE '!';\n"
    );
    assert_eq!(
        stable("select * from t where name = 'bob' collate 'en-ci' order by name collate 'en';"),
        "SELECT\n  *\nFROM t\nWHERE name = 'bob' COLLATE 'en-ci'\nORDER BY name COLLATE 'en';\n"
    );
}

#[test]
fn no_semicolon_is_invented_between_statements() {
    assert_eq!(stable("select 1\nselect 2"), "SELECT\n  1\nSELECT\n  2;\n");
    assert_eq!(
        stable("delete from t\n-- fmt: off\nwhere id = 1\n-- fmt: on\n"),
        "DELETE FROM t\n-- fmt: off\nwhere id = 1\n-- fmt: on\n"
    );
}

#[test]
fn a_sql_function_body_stays_an_expression() {
    let out = stable("create function f(x int) returns int as $$ x + 1 $$;");
    assert!(out.contains("$$\nx + 1\n$$;"), "{out}");
}

#[test]
fn a_dbt_model_is_left_unterminated() {
    assert_eq!(
        stable("{{ config(materialized='table') }}\nselect a from {{ ref('orders') }}\n"),
        "{{ config(materialized='table') }}\nSELECT\n  a\nFROM {{ ref('orders') }}\n"
    );
}

#[test]
fn an_unclosed_bracket_gets_no_semicolon_inside_it() {
    let source = "create stage s\n  directory = (\n";
    assert!(!stable(source).contains("(;"));
}

#[test]
fn comments_stay_where_they_were_written() {
    for (source, expected) in [
        (
            "select a from t; -- keep\nselect b from u -- last\n",
            "SELECT\n  a\nFROM t; -- keep\nSELECT\n  b\nFROM u; -- last\n",
        ),
        (
            "select 1 -- one\n;\nselect 2;\n",
            "SELECT\n  1; -- one\nSELECT\n  2;\n",
        ),
        (
            "select a -- one\n, -- two\nb from u;",
            "SELECT\n  a, -- one\n  -- two\n  b\nFROM u;\n",
        ),
        (
            "select case when a then 'b' else\n /* c */ 'small' end as x from t;",
            "SELECT\n  CASE WHEN a THEN 'b' ELSE /* c */ 'small' END AS x\nFROM t;\n",
        ),
    ] {
        assert_eq!(stable(source), expected);
    }
}

#[test]
fn a_comment_is_neither_merged_nor_repeated() {
    for source in [
        "create table t (\n  id int, -- pk\n  -- old int\n);\n",
        "    ; -- first\n-- second\nselect 1;\n",
        "copy into raw.t from -- c\n @s3_stage pattern = 'x';\n",
        "select 1;\nUPDATE t SET a = 1 WHERE id = 5 -- fmt: off\n\ncommit -- note\n",
    ] {
        let out = stable(source);
        for comment in source.lines().filter_map(|line| line.split_once("--")) {
            let comment = format!("--{}", comment.1);
            assert_eq!(
                out.matches(comment.trim_end()).count(),
                1,
                "{comment:?} in {out:?}"
            );
        }
        assert!(
            out.lines().all(|line| line.matches("--").count() <= 1),
            "{out:?}"
        );
    }
}

fn apply_range(source: &str, needle: &str, options: &FormatOptions) -> String {
    let at = source.find(needle).expect("needle in source");
    let mut applied = source.to_string();
    if let Some(edit) = format_range(source, at..at + needle.len(), options) {
        applied.replace_range(edit.range, &edit.new_text);
    }
    applied
}

#[test]
fn formatting_a_selection_reflows_its_whole_statement() {
    let options = FormatOptions::default();
    let source = "select o.id\nfrom o\nwhere o.id in (\n  select id from refunds\n);\n";
    let out = apply_range(source, "select id from refunds", &options);
    assert_eq!(out.matches(';').count(), 1, "{out}");
    // Selecting a condition must not leave a second `;` behind.
    let source = "select a from t where active = 1;";
    let out = apply_range(source, "active = 1", &options);
    assert_eq!(out, "SELECT\n  a\nFROM t\nWHERE active = 1;");
}

#[test]
fn formatting_a_selection_keeps_what_follows_it() {
    let options = FormatOptions::default();
    let source = "select 1 -- note\n; delete from t;\n";
    let out = apply_range(source, "select 1", &options);
    assert!(
        out.lines().any(|line| line.trim() == "delete from t;"),
        "{out}"
    );
    let dbt = "select a from {{ ref('x') }}";
    assert!(!apply_range(dbt, "select a", &options).contains(';'));
    let off = "-- fmt: off\nselect    a from t;\n-- fmt: on\n";
    assert_eq!(apply_range(off, "select", &options), off);
}

#[test]
fn snowflake_scripting_into_and_bind_variables_are_formatted() {
    let source = "begin select a, count(*) into :x, y from t where id = :id; total := :x; \
                  fetch c into :a, :b; return :total; end;";
    let out = fmt(source);
    assert_eq!(
        out,
        "BEGIN\n  SELECT a, count(*) INTO :x, y FROM t WHERE id = :id;\n  total := :x;\n  \
         FETCH c INTO :a, :b;\n  RETURN :total;\nEND;\n"
    );
}

#[test]
fn a_header_comment_stays_set_off_and_snowsql_lines_stay_as_written() {
    let source = "-- header\n\nuse database db;\n";
    assert_eq!(stable(source), "-- header\n\nUSE DATABASE db;\n");
    let script = "!set variable_substitution=true\n!define db=analytics\n\n\
                  use database &db;\nselect a from &{db}.raw_&env.orders;\n!quit\n";
    assert_eq!(
        stable(script),
        "!set variable_substitution=true\n!define db=analytics\n\n\
         USE DATABASE &db;\nSELECT\n  a\nFROM &{db}.raw_&env.orders;\n!quit\n"
    );
}

#[test]
fn incomplete_input_neither_panics_nor_loses_a_leading_comment() {
    for dialect in [Dialect::Snowflake, Dialect::PlSql, Dialect::TiDb] {
        let options = FormatOptions::default().with_dialect(dialect);
        let join = "select a from t join u using\n";
        assert_eq!(format(join, &options), join);
        let indented = "         /* b */         m.region = region\n          -- note\n        OR m.region = '*'\n";
        let out = format(indented, &options);
        assert!(out.contains("/* b */"), "{dialect:?}: {out:?}");
    }
}

#[test]
fn a_long_query_in_parentheses_is_laid_out_wherever_it_sits() {
    let options = FormatOptions::default();
    let query =
        "select max(order_total) as biggest_order_total from orders where ordered_at >= start_date";
    let laid_out = "(\n  SELECT\n    max(order_total) AS biggest_order_total\n  FROM orders\n  WHERE ordered_at >= start_date\n)";
    for (before, after) in [
        (
            "select a from t where a in ",
            "SELECT\n  a\nFROM t\nWHERE a IN ",
        ),
        ("set x = ", "SET x = "),
    ] {
        assert_eq!(
            format(&format!("{before}({query});\n"), &options),
            format!("{after}{laid_out};\n")
        );
    }
    let block = format(
        &format!("begin\n  let x := ({query});\n  return table ({query});\nend;\n"),
        &options,
    );
    assert!(block.contains("LET x := (\n    SELECT\n"), "{block}");
    assert!(block.contains("RETURN TABLE(\n    SELECT\n"), "{block}");
    // Short ones stay on their line.
    for short in [
        "SET x = (SELECT 1);\n",
        "BEGIN\n  LET y := (SELECT max(id) FROM u);\nEND;\n",
    ] {
        assert_eq!(format(short, &options), short);
    }
    // One the parser cannot follow is left to the statement, as before.
    let odd = "BEGIN\n  LET y := (SELECT 1 !! 2);\nEND;\n";
    assert_eq!(format(odd, &options), odd);
}

#[test]
fn doubled_carriage_returns_settle_in_one_run() {
    let options = FormatOptions::default();
    let once = format("/* a\r\r\r\nb */\r\nselect 1;\r\n", &options);
    assert_eq!(once, "/* a\r\nb */\r\nSELECT\r\n  1;\r\n");
    assert_eq!(format(&once, &options), once);
    let literal = "select 'c\r\r\nd' from   t;\r\n";
    assert_eq!(format(literal, &options), literal);
}

#[test]
fn a_comment_by_a_stray_comma_does_not_keep_moving() {
    let options = FormatOptions::default();
    let once = format("show[,--\n<", &options);
    assert_eq!(format(&once, &options), once, "{once:?}");
}

#[test]
fn a_selected_block_gets_no_semicolon_the_whole_file_would_not_add() {
    let options = FormatOptions::default();
    let source = "begin\n  return 1;\nend\ncreate table t (a int);\n";
    let edit = sql_dialect_fmt_formatter::format_range(source, 0..5, &options).unwrap();
    assert_eq!(edit.new_text, "BEGIN\n  RETURN 1;\nEND");
    assert!(!format(source, &options).contains("END;"));
}

#[test]
fn blank_lines_around_a_protected_block_survive() {
    let options = FormatOptions::default();
    let spaced = "select 1;\n\n-- fmt: off\nselect   2;\n-- fmt: on\n\nselect 3;\n";
    let expected = "SELECT\n  1;\n\n-- fmt: off\nselect   2;\n-- fmt: on\n\nSELECT\n  3;\n";
    assert_eq!(format(spaced, &options), expected);
    assert_eq!(format(expected, &options), expected);
    let tight = "select 1;\n-- fmt: off\nselect   2;\n-- fmt: on\nselect 3;\n";
    assert_eq!(
        format(tight, &options),
        "SELECT\n  1;\n-- fmt: off\nselect   2;\n-- fmt: on\nSELECT\n  3;\n"
    );
    let between = "-- fmt: off\na;\n-- fmt: on\n\n-- fmt: off\nb;\n-- fmt: on\n\n";
    assert_eq!(
        format(between, &options),
        "-- fmt: off\na;\n-- fmt: on\n\n-- fmt: off\nb;\n-- fmt: on\n"
    );
}

#[test]
fn a_comment_inside_a_statement_does_not_stop_it_being_formatted() {
    for (source, expected) in [
        (
            "select a from t where x = 1\n -- and y = 2\n and z = 3;",
            "SELECT\n  a\nFROM t\nWHERE x = 1\n  -- and y = 2\n  AND z = 3;\n",
        ),
        (
            "delete from t where a = 1\n-- and b = 2\n;",
            "DELETE FROM t\nWHERE a = 1\n-- and b = 2\n;\n",
        ),
        (
            "begin\n  return 1; -- done\nend;",
            "BEGIN\n  RETURN 1; -- done\nEND;\n",
        ),
        (
            "begin\n  select 1;\n\n  -- note\n  select 2;\n\n  -- last\nend;\n\n-- the end\n",
            "BEGIN\n  SELECT 1;\n\n  -- note\n  SELECT 2;\n\n  -- last\nEND;\n\n-- the end\n",
        ),
    ] {
        let out = fmt(source);
        assert_eq!(out, expected, "{source:?}");
        assert_eq!(fmt(&out), out);
    }
}

#[test]
fn preserved_keyword_case_keeps_and_or() {
    let options = FormatOptions::default().with_keyword_case(KeywordCase::Preserve);
    assert_eq!(
        format("select a from t where x = 1 AND y = 2 or z = 3;", &options),
        "select\n  a\nfrom t\nwhere x = 1 AND y = 2 or z = 3;\n"
    );
}

#[test]
fn what_is_left_as_written_is_reported_at_its_place() {
    let kept = |source: &str| {
        format_reporting(source, &FormatOptions::default(), &[])
            .1
            .into_iter()
            .map(|kept| (source[kept.range].to_string(), kept.reason))
            .collect::<Vec<_>>()
    };
    assert_eq!(kept("select 1; -- fine\n"), []);
    // A function body that is an expression is not expected to parse as statements.
    assert_eq!(
        kept("create function f(a float) returns float as $$ a * 2 $$;"),
        []
    );
    let broken = "select 1;\ncreate procedure p() returns int language sql as $$\nbegin\n  select max(a from t;\nend;\n$$;\n";
    let reported = kept(broken);
    assert_eq!(reported.len(), 1, "{reported:?}");
    assert!(
        reported[0].1.starts_with("routine body left as written: "),
        "{reported:?}"
    );
    let at = format_reporting(broken, &FormatOptions::default(), &[]).1[0]
        .range
        .start;
    assert!(at >= broken.find("select max").unwrap() && at < broken.find("end;").unwrap());
}

#[test]
fn a_comment_after_a_semicolon_inside_a_block_stays_after_it() {
    assert_eq!(
        stable("begin\n  insert into t values (a); -- c\nend;\n"),
        "BEGIN\n  INSERT INTO t\n  VALUES (a); -- c\nEND;\n"
    );
    assert_eq!(
        stable("begin\n  return 1; /* c */\nend;\n"),
        "BEGIN\n  RETURN 1; /* c */\nEND;\n"
    );
    // The line already ends in a comment: the next one takes a line inside the body.
    assert_eq!(
        stable("begin\n  return 1 -- a\n; -- c\nend;\n"),
        "BEGIN\n  RETURN 1; -- a\n  -- c\nEND;\n"
    );
}

#[test]
fn a_comment_before_a_semicolon_inside_a_block_stays_outside_brackets() {
    assert_eq!(
        stable("begin\n  insert into t values (a) /* c */ ;\nend;\n"),
        "BEGIN\n  INSERT INTO t\n  VALUES (a) /* c */;\nEND;\n"
    );
    assert_eq!(
        stable("begin\n  insert into t values (a) -- c\n;\nend;\n"),
        "BEGIN\n  INSERT INTO t\n  VALUES (a); -- c\nEND;\n"
    );
    stable("begin\n  return 1\n  /* a */ /* b */ ;\nend;\n");
    stable("begin\n  return 1 /* x */ -- a\n; /* y */ -- b\nend;\n");
}

#[test]
fn a_comment_by_a_stage_path_or_a_subquery_bracket_stays_there() {
    assert_eq!(
        stable("copy into t (a) from (select $1 from @s/path -- c\n);\n"),
        "COPY INTO t (a)\nFROM (\n  SELECT\n    $1\n  FROM @s/path -- c\n);\n"
    );
    assert!(stable("set x = (select max(id) from t -- c\n);\n").contains("FROM t -- c\n"));
}

#[test]
fn a_second_comment_with_no_room_by_the_semicolon_is_stable() {
    assert_eq!(
        stable("begin\n  return 0 -- a\n; /* b */\nexception\n  when other then raise;\nend;\n"),
        "BEGIN\n  RETURN 0; -- a\n/* b */\nEXCEPTION\n  WHEN OTHER THEN\n    RAISE;\nEND;\n"
    );
}

#[test]
fn a_comment_after_a_bracketed_list_item_stays_with_it() {
    assert_eq!(
        stable("insert into t values (1, 'a'), -- first\n (2, 'b');\n"),
        "INSERT INTO t\nVALUES\n  (1, 'a'), -- first\n  (2, 'b');\n"
    );
    assert_eq!(
        stable("select coalesce(a, 1), -- one\n b from t;\n"),
        "SELECT\n  coalesce(a, 1), -- one\n  b\nFROM t;\n"
    );
}

#[test]
fn comments_that_started_a_line_are_not_glued_to_the_line_before() {
    let out = stable("call p(a,\n /* b */ -- c\n d);\n");
    assert!(
        out.contains("\n/* b */ -- c\n") || out.contains("\n  /* b */ -- c\n"),
        "{out}"
    );
}

#[test]
fn a_comment_at_the_end_of_a_block_statement_does_not_break_it_up() {
    assert_eq!(
        stable("begin\n  insert into t values (a) -- c\nend;\n"),
        "BEGIN\n  INSERT INTO t\n  VALUES (a); -- c\nEND;\n"
    );
}

#[test]
fn two_line_comments_are_never_joined_into_one() {
    let out = stable("select 1 from t where d = current_date () -- a\n-- b\n;\n");
    assert!(!out.contains("-- a -- b"), "{out}");
    assert!(out.contains("-- a\n") && out.contains("-- b\n"), "{out}");
}

#[test]
fn comments_around_a_block_semicolon_keep_their_order() {
    assert_eq!(
        stable("begin\n  return 1 -- a\n\n-- b\n; -- c\nend;\n"),
        "BEGIN\n  RETURN 1 -- a\n  -- b\n  ; -- c\nEND;\n"
    );
}

#[test]
fn an_empty_line_between_two_comments_is_not_added_above_them() {
    assert_eq!(
        stable("select 1;\n-- a\n\n-- b\nselect 2;\n"),
        "SELECT\n  1;\n-- a\n\n-- b\nSELECT\n  2;\n"
    );
    stable("S;\n--\n\n--\n;S");
}

#[test]
fn two_line_comments_beside_a_comma_and_a_closing_bracket_stay_apart() {
    for source in ["show --a\n, --b\n]\n", "show --a\n, --b\n)\n"] {
        let once = format(source, &FormatOptions::default());
        assert_eq!(format(&once, &FormatOptions::default()), once, "{source:?}");
        assert!(once.contains(", --b"), "{once:?}");
    }
}
