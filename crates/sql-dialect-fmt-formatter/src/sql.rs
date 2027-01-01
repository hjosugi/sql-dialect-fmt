//! Snowflake SQL formatting rules: lowering the lossless CST into the [`crate::doc`] IR.
//!
//! This is the first slice of Phase 3. It reflows the statement/clause skeleton of the `SELECT`
//! pipeline — statements separated and terminated, each clause on its own line, lists expanding
//! one-item-per-line when they do not fit and honoring a magic trailing comma — while normalizing
//! intra-expression whitespace and upper-casing keywords.
//!
//! ## Comments
//! Comments are attached to the significant tokens they belong to: a comment on the same line as
//! the preceding token trails it (line comments via [`crate::doc::line_suffix`]); a comment on its
//! own line leads the next token. Each comment is emitted exactly once. As a safety net, if any
//! comment cannot be attached to a token we actually render (e.g. it sits on a synthesized
//! punctuation token), the whole statement falls back to a **verbatim** copy, so the formatter
//! never drops or mangles a comment. Round-trip and idempotency tests guard these guarantees.

use sql_dialect_fmt_syntax::{Dialect, SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};
use SyntaxKind::*;

use crate::doc::{
    break_parent, comment_suffix, concat, empty, empty_line_if_starting_one, fresh_line, hard_line,
    indent, soft_space, source_code_slice, space, text, Doc,
};
use crate::{
    kept, reads_as_directive, CommaStyle, KeywordCase, LogicalOperatorNewline, SelectItemLayout,
};

mod comments;
mod ddl;
mod dml;
mod expr;
mod lenient;
mod options;
mod query;
mod routine_body;
mod scripting;
mod spacing;

use comments::{follows_code_on_line, Anchors, CommentInfo, Comments};
pub(crate) use routine_body::token_text_may_be_reformatted;
use spacing::{is_value_end, must_separate_to_preserve_tokens, needs_space};

fn rendered_source(text_value: String) -> Doc {
    if text_value.contains('\n') || text_value.contains('\r') {
        source_code_slice(text_value)
    } else {
        text(text_value)
    }
}

/// Formatting context.
#[derive(Clone, Copy)]
pub(crate) struct Ctx {
    /// Keyword casing policy.
    pub keyword_case: KeywordCase,
    /// Casing for built-in data-type words in type positions.
    pub data_type_case: KeywordCase,
    /// Casing for recognized function names.
    pub function_case: KeywordCase,
    /// Casing for unquoted identifiers.
    pub identifier_case: KeywordCase,
    /// Where logical operators sit when a boolean expression wraps.
    pub logical_operator_newline: LogicalOperatorNewline,
    /// Pack binary operators without surrounding spaces.
    pub dense_operators: bool,
    pub line_width: usize,
    pub indent_width: usize,
    pub select_item_layout: SelectItemLayout,
    pub comma_style: CommaStyle,
    /// Indent embedded routine bodies with tabs (matches the printer's `use_tabs`).
    pub use_tabs: bool,
    /// Place the statement-terminating `;` on its own line.
    pub newline_before_semicolon: bool,
    /// Force exactly this many blank lines between top-level statements (`None` preserves the
    /// author's grouping).
    pub lines_between_queries: Option<usize>,
    /// Bound on the flat width of a parenthesized expression (`None` uses `line_width`).
    pub expression_width: Option<usize>,
    /// Override for recognized placeholder spellings (`None` uses the dialect default).
    pub param_types: Option<sql_dialect_fmt_lexer::ParamTypes>,
    /// The SQL dialect being formatted. Used to parse the source with matching grammar/lexing
    /// rules; dialect-specific lowering will gate on this in later phases.
    pub dialect: Dialect,
}

/// Lower a `SOURCE_FILE` node into a document: each statement formatted, separated according to
/// the author's grouping (at most one blank line). A `;` the author wrote stays and the last
/// statement gains one, but none is invented between two statements — nor at all in a template
/// (a dbt model ending in `;` no longer runs).
///
/// A statement's own leading/interior comments attach *inside* its node and are placed by the
/// statement lowering. Trivia trailing the final statement — including a comment-only file — lands
/// as direct token children of the root; those comments are re-emitted here so nothing is dropped.
///
/// `terminate_last` is false when the source is only part of something (a routine body, a region,
/// a selection): its last statement then gets no `;` it did not have, unless it is a `BEGIN … END`
/// block.
pub(crate) fn lower_source(root: &SyntaxNode, ctx: Ctx, terminate_last: bool) -> Doc {
    let mut parts = Vec::new();
    let mut emitted = false;
    let mut comments = Trailing::default();
    let terminate_last = terminate_last && !is_template(root);
    // Comments ahead of the first statement that no statement holds (a comment-only file).
    comments.take_root(&mut parts, root.children_with_tokens());
    for stmt in root.children() {
        // Comments written after the previous statement on its line stay there.
        for token in stmt
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .take_while(|token| token.kind().is_trivia() && token.kind() != NEWLINE)
            .filter(|token| token.kind().is_comment() && follows_code_on_line(token))
        {
            comments.token(&mut parts, &token);
        }
        if emitted {
            match ctx.lines_between_queries {
                Some(blank_lines) => {
                    // `lines_between_queries = n` means `n` empty lines (n + 1 newlines).
                    for _ in 0..=blank_lines {
                        parts.push(hard_line());
                    }
                }
                None => {
                    parts.push(hard_line());
                    if statement_has_leading_blank_line(&stmt) {
                        parts.push(hard_line());
                    }
                }
            }
        }
        if !comments.carried.is_empty() {
            for comment in comments.carried.drain(..) {
                parts.push(comment);
                parts.push(hard_line());
            }
            if follows_blank_line_after_comment(&stmt) {
                parts.push(hard_line());
            }
        }
        let lowered = lower_stmt(&stmt, ctx);
        parts.push(lowered.body);
        // Comments on lines of their own before the source's `;` (a condition commented out at the
        // end of a statement) stay above it, not after it.
        let mut end_comments = lowered.end_comments;
        let mut held = Vec::new();
        let mut held_tokens = Vec::new();
        let mut line_end = Vec::new();
        if has_semicolon(&stmt) {
            end_comments.retain(|comment| {
                if !comment.same_line {
                    held.push(comment.doc());
                }
                comment.same_line
            });
            for token in following(&stmt)
                .map_while(|element| element.into_token())
                .take_while(|token| token.kind() != SEMICOLON)
                .filter(|token| token.kind().is_comment())
            {
                if follows_code_on_line(&token) {
                    line_end.push(token);
                } else {
                    held.push(comments::token_doc(&token));
                    held_tokens.push(token);
                }
            }
        }
        // A `GO` batch separator is a bare line, not a semicolon-terminated statement.
        if !matches!(stmt.kind(), GO_STMT | TEMPLATE_STMT) && terminates(&stmt, terminate_last) {
            // The `;` moves below the held comments, so what ended the statement's line ends it
            // before them.
            if !held.is_empty() {
                for comment in std::mem::take(&mut end_comments) {
                    parts.push(space());
                    parts.push(comment.doc());
                }
                for token in line_end {
                    parts.push(space());
                    parts.push(comments::token_doc(&token));
                    held_tokens.push(token);
                }
            }
            if ctx.newline_before_semicolon || !held.is_empty() {
                for comment in held {
                    parts.push(hard_line());
                    parts.push(comment);
                }
                parts.push(hard_line());
            }
            parts.push(text(";"));
        }
        emitted = true;
        // A comment that ended the statement's line still ends it, now after the `;`.
        comments.line_open = true;
        for comment in end_comments {
            comments.push(
                &mut parts,
                comment.doc(),
                comment.is_line,
                comment.same_line,
            );
        }
        // Comments between this statement and the next: before or after its `;`, or at the end.
        let rest = following(&stmt).filter(|element| {
            element
                .as_token()
                .is_none_or(|token| !held_tokens.contains(token))
        });
        comments.take_root(&mut parts, rest);
    }
    // A comment at the end of the file keeps the empty line that set it off.
    let closing_blank = closing_comment(root).is_some_and(|comment| blank_line_before(&comment));
    for (index, comment) in comments.carried.into_iter().enumerate() {
        if !parts.is_empty() {
            parts.push(hard_line());
            if index == 0 && closing_blank {
                parts.push(hard_line());
            }
        }
        parts.push(comment);
    }

    concat(parts)
}

/// Comments between statements: each ends the line of the code it followed, or waits to lead the
/// next statement on a line of its own.
#[derive(Default)]
struct Trailing {
    /// Whether the last statement's line can still take a comment.
    line_open: bool,
    carried: Vec<Doc>,
}

impl Trailing {
    fn push(&mut self, parts: &mut Vec<Doc>, comment: Doc, is_line: bool, follows_code: bool) {
        if self.line_open && follows_code {
            parts.push(space());
            parts.push(comment);
            self.line_open = !is_line;
        } else {
            self.carried.push(comment);
            self.line_open = false;
        }
    }

    /// Keep the empty line between two comments that each stand on a line of their own.
    fn keep_gap(&mut self, token: &SyntaxToken) {
        let newlines = std::iter::successors(token.prev_token(), SyntaxToken::prev_token)
            .take_while(|previous| matches!(previous.kind(), WHITESPACE | NEWLINE))
            .filter(|previous| previous.kind() == NEWLINE)
            .count();
        if newlines > 1 && !self.carried.is_empty() {
            self.carried.push(empty());
        }
    }

    fn token(&mut self, parts: &mut Vec<Doc>, token: &SyntaxToken) {
        self.keep_gap(token);
        self.push(
            parts,
            comments::token_doc(token),
            token.kind() == COMMENT,
            follows_code_on_line(token),
        );
    }

    /// Take the comments among `elements` up to the next statement.
    fn take_root(&mut self, parts: &mut Vec<Doc>, elements: impl Iterator<Item = SyntaxElement>) {
        for token in elements
            .map_while(|element| element.into_token())
            .filter(|token| token.kind().is_comment())
        {
            self.token(parts, &token);
        }
    }
}

/// The first comment on a line of its own after the last code of the source.
fn closing_comment(root: &SyntaxNode) -> Option<SyntaxToken> {
    let last = root
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia())
        .last()?;
    std::iter::successors(last.next_token(), SyntaxToken::next_token)
        .find(|token| token.kind().is_comment() && !follows_code_on_line(token))
}

fn following(node: &SyntaxNode) -> impl Iterator<Item = SyntaxElement> {
    std::iter::successors(node.next_sibling_or_token(), |element| {
        element.next_sibling_or_token()
    })
}

/// Whether the source ends `stmt` with a `;`.
fn has_semicolon(stmt: &SyntaxNode) -> bool {
    following(stmt)
        .find(|element| !element.kind().is_trivia())
        .is_some_and(|element| element.kind() == SEMICOLON)
}

/// Whether to write `;` after `stmt`: one follows it in the source (or a `GO` separator does), or
/// nothing follows and `terminate_last` asks for it. Inventing one before other code would cut a
/// statement in two.
fn terminates(stmt: &SyntaxNode, terminate_last: bool) -> bool {
    let mut next = stmt.next_sibling_or_token();
    while let Some(element) = next {
        if !element.kind().is_trivia() {
            return element.kind() == SEMICOLON || (element.kind() == GO_STMT && is_closed(stmt));
        }
        next = element.next_sibling_or_token();
    }
    (terminate_last || stmt.kind() == BLOCK_STMT) && is_closed(stmt)
}

/// Whether a `;` written after `stmt` would end it: its brackets are balanced and it does not
/// already hold one as its last token.
fn is_closed(stmt: &SyntaxNode) -> bool {
    let mut depth = 0i32;
    let mut last = None;
    for token in stmt
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia())
    {
        match token.kind() {
            L_PAREN | L_BRACKET | L_BRACE => depth += 1,
            R_PAREN | R_BRACKET | R_BRACE => depth -= 1,
            _ => {}
        }
        last = Some(token.kind());
    }
    depth == 0 && last != Some(SEMICOLON)
}

/// Whether the source is a Jinja / dbt template, whose rendered text is not ours to terminate.
fn is_template(root: &SyntaxNode) -> bool {
    root.descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .any(|token| is_template_token(token.kind(), token.text()))
}

/// A `{% … %}` or `{{ … }}` tag.
pub(crate) fn is_template_token(kind: SyntaxKind, text: &str) -> bool {
    kind == TEMPLATE_TAG || (kind == PLACEHOLDER && text.starts_with("{{"))
}

/// Whether the author left a blank line between the comments above `stmt` and its first word: a
/// file header or section title stays set off from what it introduces.
fn follows_blank_line_after_comment(stmt: &SyntaxNode) -> bool {
    let first = stmt
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| !token.kind().is_trivia());
    let mut newlines = 0;
    let mut previous = first.and_then(|token| token.prev_token());
    while let Some(token) = previous {
        match token.kind() {
            WHITESPACE => {}
            NEWLINE => newlines += 1,
            kind => return kind.is_comment() && newlines > 1,
        }
        previous = token.prev_token();
    }
    false
}

/// Whether the empty line in front of `token` is one to keep inside a statement: between items and
/// clauses, not where a statement, a bracket, or a list begins.
fn keeps_empty_line_before(token: &SyntaxToken, comma_style: CommaStyle) -> bool {
    if matches!(
        token.kind(),
        R_PAREN | R_BRACKET | R_BRACE | COMMA | SEMICOLON | DOT
    ) {
        return false;
    }
    let previous = std::iter::successors(token.prev_token(), SyntaxToken::prev_token)
        .find(|previous| !previous.kind().is_trivia());
    let opens = previous.is_none_or(|previous| {
        // A leading comma starts the line, so the empty line goes in front of it instead.
        (previous.kind() == COMMA && comma_style == CommaStyle::Leading)
            || matches!(
                previous.kind(),
                SEMICOLON
                    | L_PAREN
                    | L_BRACKET
                    | L_BRACE
                    | SELECT_KW
                    | DISTINCT_KW
                    | BY_KW
                    | WHERE_KW
                    | ON_KW
                    | HAVING_KW
                    | QUALIFY_KW
                    | SET_KW
                    | VALUES_KW
                    | CASE_KW
                    | THEN_KW
                    | ELSE_KW
                    | BEGIN_KW
                    | DECLARE_KW
                    | LOOP_KW
                    | REPEAT_KW
                    | DO_KW
                    | TEMPLATE_TAG
            )
            // The same as after the `;` the layout writes there.
            || ends_statement_in_block(&previous)
    });
    !opens && blank_line_before(token)
}

/// Whether `token` is the last of a statement in a block, where a `;` belongs after it.
fn ends_statement_in_block(token: &SyntaxToken) -> bool {
    token
        .parent_ancestors()
        .take_while(|node| {
            std::iter::successors(node.last_token(), SyntaxToken::prev_token)
                .find(|last| !last.kind().is_trivia())
                .as_ref()
                == Some(token)
        })
        .any(|node| {
            node.parent()
                .is_some_and(|parent| matches!(parent.kind(), STMT_LIST | DECLARE_SECTION))
        })
}

/// The comments on lines of their own above the bracket `closer`, to be written one level in from
/// it.
fn comments_inside(closer: &SyntaxToken, comments: &[CommentInfo]) -> Vec<Doc> {
    let mut parts = vec![fresh_line()];
    if blank_line_before(closer) {
        parts.push(empty_line_if_starting_one());
    }
    let mut blank = false;
    for (index, comment) in comments.iter().enumerate() {
        if index > 0 {
            parts.push(hard_line());
            if blank {
                parts.push(hard_line());
            }
        }
        blank = comment.blank_after;
        parts.push(comment.doc());
    }
    parts
}

/// Whether an empty line sets `token`, or the comments on their own lines in front of it, off
/// from the code before.
fn blank_line_before(token: &SyntaxToken) -> bool {
    let mut trivia: Vec<_> = std::iter::successors(token.prev_token(), SyntaxToken::prev_token)
        .take_while(|token| token.kind().is_trivia())
        .collect();
    trivia.reverse();
    let mut newlines = 0;
    for token in trivia {
        match token.kind() {
            NEWLINE => newlines += 1,
            kind if kind.is_comment() && newlines > 0 => break,
            _ => {}
        }
        if newlines > 1 {
            return true;
        }
    }
    false
}

fn statement_has_leading_blank_line(stmt: &SyntaxNode) -> bool {
    let mut saw_newline = false;
    let mut line_has_content = false;
    for token in stmt
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
    {
        match token.kind() {
            WHITESPACE => {}
            NEWLINE => {
                if saw_newline && !line_has_content {
                    return true;
                }
                saw_newline = true;
                line_has_content = false;
            }
            // An empty line after a comment on its own line belongs to that comment.
            kind if kind.is_comment() => {
                if saw_newline {
                    return false;
                }
                line_has_content = true;
            }
            _ => break,
        }
    }
    false
}

/// Lower one statement. Builds its comment attachment, lowers structurally, and — if any comment
/// could not be placed onto an emitted token — falls back to the statement text with surrounding
/// whitespace trimmed so statement separators remain idempotent.
fn lower_stmt(stmt: &SyntaxNode, ctx: Ctx) -> LoweredStmt {
    if has_directive_beside_code(stmt) {
        return keep_as_written(stmt, kept::DIRECTIVE_BESIDE_CODE);
    }
    // Comments stay with the token they were written beside. The layout writes some brackets
    // itself, so a comment beside one of those has no place that way: then anchor comments to
    // words and values only, and lay the statement out again.
    for anchors in [Anchors::Tokens, Anchors::Words] {
        let mut comments = Comments::build(stmt, anchors);
        let end_comments = comments.take_statement_end_comments(stmt);
        let mut low = Lowerer::new(ctx, comments);
        // Hoist the statement's own leading comments above its first group, so a banner comment
        // does not force the first construct (e.g. the SELECT list) to explode.
        let prefix = low.statement_leading(stmt);
        let mark = kept::mark();
        let body = match stmt.kind() {
            SELECT_STMT => low.lower_select(stmt),
            _ => low.lower_node(stmt),
        };
        if low.comments.all_placed() {
            return LoweredStmt {
                body: concat(vec![prefix, body]),
                end_comments,
            };
        }
        kept::forget_since(mark);
    }
    keep_as_written(stmt, kept::COMMENT_HAS_NO_PLACE)
}

/// Whether a comment in the middle of `stmt` is a formatter directive that does not count, being
/// after code on its line.
fn has_directive_beside_code(stmt: &SyntaxNode) -> bool {
    let (mut code_on_line, mut waiting) = (false, false);
    for token in stmt
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
    {
        match token.kind() {
            NEWLINE => code_on_line = false,
            WHITESPACE => {}
            kind if kind.is_comment() => {
                waiting |= code_on_line && reads_as_directive(token.text());
            }
            // Code follows it, so the layout decides where it goes.
            _ if waiting => return true,
            _ => code_on_line = true,
        }
    }
    false
}

fn keep_as_written(stmt: &SyntaxNode, reason: &'static str) -> LoweredStmt {
    let code = stmt
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia())
        .map(|token| token.text_range());
    if let Some(range) = code.reduce(|all, next| all.cover(next)) {
        kept::report(usize::from(range.start())..usize::from(range.end()), reason);
    }
    // Verbatim up to the last code token: the comments inside that slice must not be emitted a
    // second time.
    LoweredStmt {
        body: trimmed_text(stmt),
        end_comments: comments::after_code(stmt),
    }
}

struct LoweredStmt {
    body: Doc,
    end_comments: Vec<CommentInfo>,
}

// ---- the lowerer ----

/// A cursor that walks a subtree in document order, tracking the previous significant token (for
/// spacing) and consuming attached comments as it emits each token.
struct Lowerer {
    ctx: Ctx,
    comments: Comments,
    prev: Option<SyntaxKind>,
    prev_unary: bool,
    line_comment_pending: bool,
    after_block_comment: bool,
    /// The condition being lowered already starts on its own indented line.
    condition_indented: bool,
}

impl Lowerer {
    fn new(ctx: Ctx, comments: Comments) -> Self {
        Lowerer {
            ctx,
            comments,
            prev: None,
            prev_unary: false,
            line_comment_pending: false,
            after_block_comment: false,
            condition_indented: false,
        }
    }

    /// A statement of a block, with the `;` written after it.
    fn lower_terminated(&mut self, stmt: &SyntaxNode) -> Doc {
        if !terminates(stmt, true) {
            return self.lower_node(stmt);
        }
        // What ended the statement's line ends it after the `;`, without breaking up the statement.
        let line_end = self.comments.take_line_end(stmt);
        let body = self.lower_node(stmt);
        concat(vec![body, self.terminator(stmt, line_end)])
    }

    /// The `;` written after `stmt`, with the comments that stood around the source's.
    fn terminator(&mut self, stmt: &SyntaxNode, line_end: Vec<CommentInfo>) -> Doc {
        let semicolon = following(stmt)
            .filter_map(|element| element.into_token())
            .find(|token| !token.kind().is_trivia())
            .filter(|token| token.kind() == SEMICOLON);
        let mut before = Vec::new();
        let mut behind = Vec::new();
        if let Some(semicolon) = &semicolon {
            before = self.comments.take_before_semicolon(semicolon);
            behind = self.comments.take_trailing(semicolon);
        }
        let mut parts = Vec::new();
        let own_line = before
            .iter()
            .any(|comment| !comment.same_line || comment.is_line);
        // With comments on lines of their own above the `;`, what ended the statement's line stays
        // on it, ahead of them.
        let mut after = line_end;
        if own_line {
            parts.extend(self.render_trailing(std::mem::take(&mut after)));
        }
        after.extend(behind);
        for comment in before {
            parts.push(if comment.same_line && !comment.is_line {
                space()
            } else {
                hard_line()
            });
            parts.push(comment.doc());
        }
        if own_line {
            parts.push(hard_line());
        }
        parts.push(text(";"));

        // One `--` comment can end the line. What does not fit leads whatever comes next, which
        // places it as it places any comment on a line of its own.
        let fits = after
            .iter()
            .position(|comment| comment.is_line)
            .map_or(after.len(), |index| index + 1);
        let mut rest = after.split_off(fits);
        let next = semicolon.as_ref().and_then(|semicolon| {
            std::iter::successors(semicolon.next_token(), SyntaxToken::next_token)
                .find(|token| !token.kind().is_trivia())
        });
        if let Some(next) = next.filter(|_| !rest.is_empty()) {
            for comment in &mut rest {
                comment.same_line = false;
                comment.ends_line = true;
            }
            rest.extend(self.comments.take_leading(&next));
            self.comments.put_leading(&next, rest);
        } else {
            after.append(&mut rest);
        }
        parts.extend(self.render_trailing(after));
        self.after_block_comment = false;
        concat(parts)
    }

    /// The comments written on their own lines before a keyword that closes a body: they belong to
    /// the body, so they are indented with it.
    fn closing_comments(&mut self, closer: &SyntaxToken) -> Doc {
        indent(concat(self.closing_lines(closer)))
    }

    /// The [`Self::closing_lines`] above the bracket of kind `close` that ends `node`.
    fn lines_above_closer(&mut self, node: &SyntaxNode, close: SyntaxKind) -> Vec<Doc> {
        node.children_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(|token| token.kind() == close)
            .last()
            .map(|closer| self.closing_lines(&closer))
            .unwrap_or_default()
    }

    /// [`Self::closing_comments`] for a caller that is at the body's indentation already.
    fn closing_lines(&mut self, closer: &SyntaxToken) -> Vec<Doc> {
        let comments = self.comments.take_leading(closer);
        // One written after code, or in front of a keyword on its line, stays there. In front of
        // a bracket it moves up with the rest: the layout writes that bracket itself.
        let bracket = matches!(closer.kind(), R_PAREN | R_BRACKET | R_BRACE);
        if comments.first().is_some_and(|comment| comment.same_line)
            || (!bracket && comments.last().is_some_and(|comment| !comment.ends_line))
        {
            self.comments.put_leading(closer, comments);
            return Vec::new();
        }
        let mut parts = Vec::new();
        // Comments that shared a line still do, and empty lines between them stay.
        let mut ended = true;
        // No empty line right after an opening bracket, as in `f(` with only a comment inside.
        let after_opener = std::iter::successors(closer.prev_token(), SyntaxToken::prev_token)
            .find(|token| !token.kind().is_trivia())
            .is_some_and(|token| matches!(token.kind(), L_PAREN | L_BRACKET | L_BRACE));
        let mut blank = !after_opener && blank_line_before(closer);
        for comment in comments {
            if ended {
                parts.push(hard_line());
                if blank {
                    parts.push(hard_line());
                }
            } else {
                parts.push(space());
            }
            ended = comment.ends_line;
            blank = comment.blank_after;
            parts.push(comment.doc());
        }
        parts
    }

    /// The separator (a space or nothing) that belongs before a token of kind `cur`.
    fn sep_before(&self, cur: SyntaxKind) -> Doc {
        if self.ctx.dense_operators {
            if let Some(prev) = self.prev {
                if !self.prev_unary
                    && !must_separate_to_preserve_tokens(prev, cur)
                    && ((is_dense_operator(prev)
                        && (is_value_end(cur) || matches!(cur, L_PAREN | L_BRACKET)))
                        || (is_dense_operator(cur) && is_value_end(prev)))
                {
                    return empty();
                }
            }
        }
        match self.prev {
            Some(prev) if must_separate_to_preserve_tokens(prev, cur) => space(),
            Some(prev) if !self.prev_unary && needs_space(prev, cur) => space(),
            _ => empty(),
        }
    }

    fn advance(&mut self, kind: SyntaxKind) {
        self.prev_unary =
            matches!(kind, PLUS | MINUS) && self.prev.is_none_or(|p| !is_value_end(p));
        self.prev = Some(kind);
    }

    /// Reset spacing state so the next token starts a fresh run (used at item/clause boundaries
    /// where the surrounding structure owns the spacing).
    fn reset(&mut self) {
        self.prev = None;
        self.prev_unary = false;
        self.line_comment_pending = false;
    }

    fn take_line_comment_break(&mut self) -> Doc {
        if !self.line_comment_pending {
            return empty();
        }
        self.prev = None;
        self.prev_unary = false;
        self.line_comment_pending = false;
        // Not a hard line: the layout may already have broken here.
        fresh_line()
    }

    /// Resume spacing as if the previous significant token were `kind` (used after structurally
    /// emitting a `)` so the following token spaces correctly).
    fn resume_after(&mut self, kind: SyntaxKind) {
        self.prev = Some(kind);
        self.prev_unary = false;
    }

    /// Remove and render the leading comments of the statement's first significant token, each on
    /// its own line. Returned content is placed *before* the statement body (outside its groups) so
    /// it does not force the first construct to break.
    fn statement_leading(&mut self, stmt: &SyntaxNode) -> Doc {
        let first = stmt
            .descendants_with_tokens()
            .filter_map(|el| el.into_token())
            .find(|t| !t.kind().is_trivia());
        let Some(token) = first else {
            return empty();
        };
        let mut parts = Vec::new();
        for comment in self.comments.take_leading(&token) {
            parts.push(comment.doc());
            parts.push(hard_line());
            if comment.blank_after {
                parts.push(hard_line());
            }
        }
        concat(parts)
    }

    /// Emit a significant token together with any comments attached to it.
    fn token(&mut self, token: &SyntaxToken) -> Doc {
        self.token_cased(token, false)
    }

    /// Like [`Self::token`], but `force_keyword` up-cases the token like a keyword even though it is
    /// a plain identifier in the tree — used for recognized option-key words (see
    /// [`Self::lower_option_node`]). It only ever changes ASCII case, never the spelling.
    fn token_cased(&mut self, token: &SyntaxToken, force_keyword: bool) -> Doc {
        self.token_rendered(token, keyword_text_forced(token, self.ctx, force_keyword))
    }

    /// Emit a token's spacing/comments while replacing its rendered text. Used for embedded SQL
    /// routine bodies: the CST token is still a single `DOLLAR_STRING`, but its body may be
    /// reformatted if it is declared as SQL.
    fn token_rendered(&mut self, token: &SyntaxToken, rendered: Doc) -> Doc {
        let leading = self.comments.take_leading(token);
        let trailing = self.comments.take_trailing(token);

        let mut parts = Vec::new();
        parts.push(self.take_line_comment_break());
        let has_leading = !leading.is_empty();
        // Comments on lines of their own above a closing bracket are inside it, one level in.
        let above_closer = matches!(token.kind(), R_PAREN | R_BRACKET | R_BRACE)
            && leading.first().is_some_and(|comment| !comment.same_line);
        // Comments that started a line keep one, and never get ahead of a comment still waiting
        // for this line's end.
        if above_closer {
            parts.push(break_parent());
            parts.push(indent(concat(comments_inside(token, &leading))));
            parts.push(hard_line());
            self.prev = None;
            self.prev_unary = false;
        } else if leading.first().is_some_and(|comment| !comment.same_line)
            && leading.iter().any(|comment| comment.ends_line)
        {
            parts.push(break_parent());
            parts.push(fresh_line());
            self.prev = None;
            self.prev_unary = false;
        }
        // Punctuation hugs a comment in front of it, as it does one trailing the token before.
        let punctuation = matches!(
            token.kind(),
            COMMA | SEMICOLON | R_PAREN | R_BRACKET | R_BRACE | DOT
        );
        if keeps_empty_line_before(token, self.ctx.comma_style) {
            parts.push(empty_line_if_starting_one());
        }
        let leading = if above_closer { Vec::new() } else { leading };
        let mut comments = leading.into_iter().peekable();
        while let Some(comment) = comments.next() {
            parts.push(soft_space());
            parts.push(comment.doc());
            // A block comment written in front of the token stays there.
            parts.push(if comment.ends_line {
                hard_line()
            } else if punctuation && comments.peek().is_none() {
                empty()
            } else {
                space()
            });
            if comment.blank_after {
                parts.push(hard_line());
            }
        }
        // After a leading comment the token begins a fresh line, so it takes no leading space.
        // Code after a block comment is spaced off it, or a second pass would read the comment as
        // that token's own.
        let after_block_comment = std::mem::take(&mut self.after_block_comment);
        let sep = if has_leading {
            empty()
        } else if after_block_comment && !punctuation {
            soft_space()
        } else {
            self.sep_before(token.kind())
        };
        self.advance(token.kind());
        parts.push(sep);
        parts.push(rendered);
        parts.extend(self.render_trailing(trailing));
        concat(parts)
    }

    /// `EXPLAIN` on its own line, then the statement it explains.
    fn lower_explain(&mut self, node: &SyntaxNode) -> Doc {
        let mut parts = Vec::new();
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if !token.kind().is_trivia() {
                    parts.push(self.token(token));
                }
            } else if let Some(statement) = child.as_node() {
                parts.push(hard_line());
                self.reset();
                parts.push(self.lower_node(statement));
            }
        }
        concat(parts)
    }

    /// `node` as written, from its first significant token. Comments before that token are placed
    /// like any other token's, so they are not repeated by the slice.
    fn verbatim_node(&mut self, node: &SyntaxNode) -> Doc {
        let Some(first) = node
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .find(|token| !token.kind().is_trivia())
        else {
            return empty();
        };
        let mut parts = Vec::new();
        for comment in self.comments.take_leading(&first) {
            if !comment.same_line {
                parts.push(break_parent());
                parts.push(fresh_line());
            }
            parts.push(soft_space());
            parts.push(comment.doc());
            parts.push(if comment.ends_line {
                hard_line()
            } else {
                space()
            });
            if comment.blank_after {
                parts.push(hard_line());
            }
        }
        // The slice carries the comments inside it; one after its last token is still to write.
        let tokens: Vec<SyntaxToken> = node
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(|token| !token.kind().is_trivia())
            .collect();
        let last = tokens.last().unwrap_or(&first);
        for token in &tokens[1..] {
            self.comments.take_leading(token);
        }
        for token in &tokens[..tokens.len() - 1] {
            self.comments.take_trailing(token);
        }
        let from = node.text_range().start();
        let mut source = node.text().to_string();
        source.truncate(usize::from(last.text_range().end() - from));
        parts.push(text(
            source.split_off(usize::from(first.text_range().start() - from)),
        ));
        parts.extend(self.trailing_comments(last));
        concat(parts)
    }

    /// The comments trailing `token`, for a layout that writes the token without [`Self::token`].
    fn trailing_comments(&mut self, token: &SyntaxToken) -> Vec<Doc> {
        let comments = self.comments.take_trailing(token);
        self.render_trailing(comments)
    }

    fn render_trailing(&mut self, comments: Vec<CommentInfo>) -> Vec<Doc> {
        let mut parts = Vec::new();
        for comment in comments {
            if comment.is_line {
                // A line comment must end its line: defer it, and force the line to break.
                parts.push(comment_suffix(concat(vec![soft_space(), comment.doc()])));
                parts.push(break_parent());
                self.line_comment_pending = true;
            } else {
                parts.push(space());
                parts.push(comment.doc());
                self.after_block_comment = true;
            }
        }
        parts
    }

    /// A keyword the formatter synthesizes (not present as its own token in the tree), cased per the
    /// options. Used where layout re-emits a keyword on its own line — e.g. the `AS` before an object
    /// DDL body. Spacing state is left untouched; callers control the surrounding lines.
    fn synth_kw(&self, word: &str) -> Doc {
        match self.ctx.keyword_case {
            KeywordCase::Upper => text(word.to_ascii_uppercase()),
            KeywordCase::Lower => text(word.to_ascii_lowercase()),
            KeywordCase::Preserve => text(word.to_ascii_lowercase()),
        }
    }

    /// Render a node, normalizing spacing and upper-casing keywords. Most constructs are emitted on
    /// a single (groupable) line by walking their tokens; parenthesized comma lists and `IN (...)`
    /// are lowered structurally so they can wrap and honor a magic trailing comma.
    fn lower_node(&mut self, node: &SyntaxNode) -> Doc {
        let pending_break = self.take_line_comment_break();
        let body = match node.kind() {
            // Parenthesized comma lists, lowered structurally (wrap + magic trailing comma).
            ARG_LIST | VALUES_ROW | COLUMN_LIST | LAMBDA_PARAMS => self.lower_paren_list(node),
            PAREN_EXPR => self.lower_paren_expr(node),
            TYPE_NAME => self.lower_type_name(node),
            ARRAY_LITERAL => self.lower_delimited_list(node, L_BRACKET, R_BRACKET, "[", "]"),
            OBJECT_LITERAL => self.lower_delimited_list(node, L_BRACE, R_BRACE, "{", "}"),
            OBJECT_FIELD => self.lower_object_field(node),
            BIND_MARKER => self.lower_bind_marker(node),
            INTERVAL_LITERAL => self.lower_value_children(node),
            BIN_EXPR => self.lower_logical_expr(node),
            IN_EXPR => self.lower_in_expr(node),
            CASE_EXPR => self.lower_case(node),
            WINDOW_SPEC => self.lower_window_spec(node),
            PARTITION_BY_CLAUSE => self.lower_keyword_item_list(node),
            SUBQUERY => self.lower_subquery(node),
            WITH_QUERY => self.lower_with_query(node),
            SET_OP => self.lower_set_op(node),
            INSERT_STMT | REPLACE_STMT => self.lower_insert(node),
            UPDATE_STMT => self.lower_update(node),
            DELETE_STMT => self.lower_delete(node),
            MERGE_STMT => self.lower_merge(node),
            // Databricks / Delta maintenance + cache statements.
            OPTIMIZE_STMT => self.lower_optimize(node),
            CACHE_STMT => self.lower_cache(node),
            // `VACUUM`, `UNCACHE`, `REFRESH`, and `DESCRIBE HISTORY` are single-line statements.
            VACUUM_STMT
            | UNCACHE_STMT
            | REFRESH_STMT
            | DESCRIBE_HISTORY_STMT
            | RESTORE_STMT
            | ANALYZE_STMT
            | MSCK_REPAIR_STMT => self.lower_children(node),
            CREATE_STMT => self.lower_create(node),
            EXECUTE_STMT => self.lower_execute(node),
            EXPLAIN_STMT => self.lower_explain(node),
            ANONYMOUS_PROCEDURE_STMT => {
                let start = node
                    .descendants_with_tokens()
                    .filter_map(|element| element.into_token())
                    .find(|token| !token.kind().is_trivia())
                    .map_or(node.text_range().start(), |token| {
                        token.text_range().start()
                    });
                kept::report(
                    usize::from(start)..usize::from(node.text_range().end()),
                    kept::ANONYMOUS_PROCEDURE,
                );
                self.verbatim_node(node)
            }
            ALTER_STMT => self.lower_alter(node),
            ALTER_ACTION => self.lower_alter_action(node),
            USE_STMT | SHOW_STMT | DESCRIBE_STMT | TRUNCATE_STMT | TRANSACTION_STMT
            | UNDROP_STMT | COMMENT_STMT => self.lower_lenient_stmt(node),
            GRANT_STMT | REVOKE_STMT => self.lower_grant(node),
            COPY_STMT => self.lower_copy(node),
            STAGE_FILE_STMT => self.lower_children(node),
            COPY_OPTION | OBJECT_PROPERTY => self.lower_option_node(node),
            SEMANTIC_VIEW_CLAUSE => self.lower_semantic_view_clause(node),
            COPY_LOCATION => self.lower_copy_location(node),
            STAGE_REF => self.lower_stage_ref(node),
            TIME_TRAVEL => self.lower_time_travel(node),
            SAMPLE_CLAUSE => self.lower_sample_clause(node),
            COLUMN_DEF_LIST => concat(vec![space(), self.lower_column_def_list(node)]),
            ROUTINE_RETURNS_CLAUSE => self.lower_routine_returns_clause(node),
            MATCH_RECOGNIZE => self.lower_match_recognize(node),
            PATTERN_CLAUSE => self.lower_pattern_clause(node),
            FLOW_STMT => self.lower_flow(node),
            // Snowflake Scripting (Phase 8).
            BLOCK_STMT => self.lower_block(node),
            IF_STMT => self.lower_if(node),
            CASE_STMT => self.lower_case_stmt(node),
            LOOP_STMT => self.lower_loop(node),
            DECLARE_SECTION => self.lower_declare_section(node),
            EXCEPTION_SECTION => self.lower_exception_section(node),
            DECLARE_ITEM | LET_STMT | ASSIGN_STMT | RETURN_STMT | SCRIPT_STMT => {
                self.lower_lenient_stmt(node)
            }
            // `SET col = ...` and `VALUES (...), (...)` are keyword + comma-list clauses.
            SET_CLAUSE | VALUES_CLAUSE => self.lower_keyword_item_list(node),
            _ => self.lower_children(node),
        };
        let mut parts = vec![pending_break, body];
        // A layout may write a node's closing bracket itself; what was written after it is
        // placed here then.
        // Walked from the end: every node is asked, so this must not scan its whole subtree.
        let closer = std::iter::successors(node.last_token(), SyntaxToken::prev_token)
            .find(|token| !token.kind().is_trivia())
            .filter(|token| matches!(token.kind(), R_PAREN | R_BRACKET | R_BRACE));
        if let Some(closer) = closer {
            parts.extend(self.trailing_comments(&closer));
        }
        concat(parts)
    }

    /// The generic fallback: emit a node's significant tokens with spacing, recursing into child
    /// nodes. Used for any construct without a more specific rule.
    fn lower_children(&mut self, node: &SyntaxNode) -> Doc {
        let mut parts = Vec::new();
        // Where a condition starts whose keyword had a `--` comment: it goes under the keyword.
        let mut condition = None;
        let mut keyword = None; // This node's own token written last.
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() {
                    continue;
                }
                keyword = Some(token.kind());
                parts.push(self.token(token));
            } else if let Some(node) = child.as_node() {
                let commented = self.line_comment_pending
                    || node
                        .descendants_with_tokens()
                        .filter_map(|element| element.into_token())
                        .find(|token| !token.kind().is_trivia())
                        .is_some_and(|token| self.comments.leads_own_line(&token));
                if condition.is_none()
                    && commented
                    && matches!(
                        keyword,
                        Some(WHERE_KW | HAVING_KW | QUALIFY_KW | PREWHERE_KW | ON_KW)
                    )
                {
                    condition = Some(parts.len());
                    self.condition_indented = true;
                }
                keyword = None;
                parts.push(self.lower_node(node));
                self.condition_indented = false;
            }
        }
        if let Some(start) = condition {
            let rest = parts.split_off(start);
            parts.push(indent(concat(rest)));
        }
        concat(parts)
    }
}

/// Token text, upper-cased if it is a keyword and keyword-casing is enabled.
///
/// `force_keyword` treats the token as a keyword for casing even though it is a plain identifier in
/// the tree — used for recognized COPY/object-DDL option-key words (see [`Lowerer::lower_option_node`]
/// and [`options::is_option_key`]). It only ever toggles ASCII case, never re-spells the word.
fn keyword_text_forced(token: &SyntaxToken, ctx: Ctx, force_keyword: bool) -> Doc {
    // Soft (contextual) keywords are tagged `CONTEXTUAL_KEYWORD` rather than living in the keyword
    // range, but they upper-case just like real keywords.
    let is_keyword =
        force_keyword || token.kind().is_keyword() || token.kind() == CONTEXTUAL_KEYWORD;
    if is_keyword {
        return cased(token.text(), ctx.keyword_case);
    }
    if token.kind() == IDENT {
        // A built-in type word in a type position (`::NUMBER`, `CAST(x AS VARCHAR)`) is cased by
        // `data_type_case`, independently of keywords.
        if token
            .parent()
            .is_some_and(|parent| parent.kind() == TYPE_NAME)
        {
            return cased(token.text(), ctx.data_type_case);
        }
        if is_function_name(token) {
            return cased(token.text(), ctx.function_case);
        }
        return cased(token.text(), ctx.identifier_case);
    }
    text(token.text().to_string())
}

/// Case `value` per a [`KeywordCase`] policy (the type is shared by keyword, type, function, and
/// identifier casing).
fn cased(value: &str, case: KeywordCase) -> Doc {
    match case {
        KeywordCase::Upper => text(value.to_ascii_uppercase()),
        KeywordCase::Lower => text(value.to_ascii_lowercase()),
        KeywordCase::Preserve => text(value.to_string()),
    }
}

/// Whether `token` is the callee of a call expression: its next significant token is `(` and an
/// ancestor is a `CALL_EXPR` (so a table name in `CREATE TABLE t (…)` is not mistaken for one).
fn is_function_name(token: &SyntaxToken) -> bool {
    if token.kind() != IDENT {
        return false;
    }
    let mut next = token.next_token();
    while let Some(candidate) = &next {
        if candidate.kind().is_trivia() {
            next = candidate.next_token();
        } else {
            break;
        }
    }
    if next.as_ref().map(SyntaxToken::kind) != Some(L_PAREN) {
        return false;
    }
    let mut ancestor = token.parent();
    while let Some(node) = ancestor {
        match node.kind() {
            CALL_EXPR => return true,
            ARG_LIST => return false,
            _ => ancestor = node.parent(),
        }
    }
    false
}

/// Binary operators whose surrounding spaces `dense_operators` removes. Logical operators
/// (`AND`/`OR`) are keywords and so are never in this set.
fn is_dense_operator(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        PLUS | MINUS
            | STAR
            | SLASH
            | PERCENT
            | EQ
            | NEQ
            | LT
            | LTE
            | GT
            | GTE
            | CONCAT
            | AMP
            | CARET
            | TILDE
            | PIPE
            | ARROW
    )
}

/// A node's source text with surrounding whitespace removed, materialized in a single allocation.
/// `node.text()` is a rope view, so it must be collected into a `String`; trimming in place then
/// avoids the second `String` the `…to_string().trim().to_string()` idiom would allocate.
fn trimmed_text(node: &SyntaxNode) -> Doc {
    // A leading comment that trails the previous statement's line is written there already.
    let taken: usize = node
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        // Stop at the first comment that stays with this statement.
        .take_while(|token| {
            token.kind().is_trivia()
                && token.kind() != NEWLINE
                && (!token.kind().is_comment() || follows_code_on_line(token))
        })
        .map(|token| token.text().len())
        .sum();
    let mut s = node.text().to_string();
    if let Some(last) = node
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia())
        .last()
    {
        s.truncate(usize::from(
            last.text_range().end() - node.text_range().start(),
        ));
    }
    let mut s = s.split_off(taken.min(s.len()));
    s.truncate(s.trim_end().len());
    let start = s.len() - s.trim_start().len();
    if start > 0 {
        s.drain(..start);
    }
    text(s)
}
