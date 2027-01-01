//! Comment attachment for SQL formatting.
//!
//! The formatter emits many punctuation tokens synthetically, so comments are attached to nearby
//! significant source tokens and consumed as those tokens are rendered. Any comment left unconsumed
//! makes the enclosing statement fall back to verbatim output.

use std::collections::HashMap;

use sql_dialect_fmt_syntax::{SyntaxKind::*, SyntaxNode, SyntaxToken};

use crate::doc::{block_comment, text, Doc};

/// A single comment, ready to render.
pub(super) struct CommentInfo {
    pub(super) text: String,
    /// A `--`/`//` line comment (must end its line) vs a `/* */` block comment (can sit inline).
    pub(super) is_line: bool,
    /// Whether code precedes the comment on its source line.
    pub(super) same_line: bool,
    /// Whether the line ends right after the comment.
    pub(super) ends_line: bool,
    /// Whether the author left a blank line after it, above the statement's first word.
    pub(super) blank_after: bool,
    /// For a block comment over several lines that starts its line: what is in front of it.
    pub(super) indentation: Option<Box<str>>,
}

impl CommentInfo {
    pub(super) fn doc(&self) -> Doc {
        comment_doc(self.text.clone(), self.indentation.clone())
    }
}

/// A comment token as it is to be written.
pub(super) fn token_doc(token: &SyntaxToken) -> Doc {
    comment_doc(token.text().trim_end().to_string(), indentation(token))
}

fn comment_doc(comment: String, indentation: Option<Box<str>>) -> Doc {
    match indentation {
        Some(indentation) => block_comment(comment, indentation),
        None => text(comment),
    }
}

fn indentation(comment: &SyntaxToken) -> Option<Box<str>> {
    if comment.kind() == COMMENT || !comment.text().contains('\n') {
        return None;
    }
    match comment.prev_token() {
        None => Some("".into()),
        Some(before) if before.kind() == NEWLINE => Some("".into()),
        Some(before) if before.kind() == WHITESPACE => before
            .prev_token()
            .is_none_or(|token| token.kind() == NEWLINE)
            .then(|| before.text().into()),
        Some(_) => None,
    }
}

/// Comments of one statement, keyed by the start offset of the significant token they attach to.
/// Entries are removed as they are emitted, so a non-empty map afterwards means something was
/// left unplaced.
#[derive(Default)]
pub(super) struct Comments {
    leading: HashMap<u32, Vec<CommentInfo>>,
    trailing: HashMap<u32, Vec<CommentInfo>>,
    /// Comments on lines of their own between a token and the `;` that follows it.
    before_semicolon: HashMap<u32, Vec<CommentInfo>>,
}

/// Which tokens a comment may be attached to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Anchors {
    /// Every token the layout normally writes as it is.
    Tokens,
    /// Words and values only, for statements whose brackets the layout rewrites.
    Words,
}

impl Comments {
    /// Walk the statement's tokens in order, assigning each comment to a significant token:
    /// trailing the previous token when on the same line, otherwise leading the next one.
    pub(super) fn build(stmt: &SyntaxNode, anchors: Anchors) -> Self {
        let mut comments = Comments::default();
        let mut last_significant: Option<u32> = None;
        let mut anchor_kind = None;
        let mut newline_since = true; // statement start behaves like "on its own line"
                                      // The kind of the last code token, commas included.
        let mut previous = None;
        let mut pending_leading: Vec<CommentInfo> = Vec::new();
        let mut newlines_after_comment = 0;
        // The `;` just written inside a block, while its line is still open.
        let mut semicolon = None;

        for token in stmt
            .descendants_with_tokens()
            .filter_map(|el| el.into_token())
        {
            let kind = token.kind();
            if kind == NEWLINE {
                semicolon = None;
                if let Some(comment) = pending_leading.last_mut() {
                    comment.ends_line = true;
                    newlines_after_comment += 1;
                    // A header or section title stays set off from what it introduces.
                    comment.blank_after = newlines_after_comment > 1;
                }
                newline_since = true;
                continue;
            }
            if kind == WHITESPACE {
                continue;
            }
            if kind.is_comment() {
                newlines_after_comment = 0;
                let mut info = CommentInfo {
                    text: token.text().trim_end().to_string(),
                    is_line: kind == COMMENT,
                    same_line: !newline_since,
                    ends_line: kind == COMMENT,
                    blank_after: false,
                    indentation: indentation(&token),
                };
                // Written after the previous statement on its line: emitted there, not here.
                if last_significant.is_none() && follows_code_on_line(&token) {
                    continue;
                }
                // A comment just inside a bracket, `a, /* b */ c` or `f(x) /* b */ as y` belongs
                // to what follows. A
                // stray comma after the bracket changes nothing: the comment would end up next to
                // the bracket, and move again on the next run.
                let opens = |kind| matches!(kind, Some(L_PAREN | L_BRACKET | L_BRACE));
                let inside = opens(previous) || (previous == Some(COMMA) && opens(anchor_kind));
                let closed = anchors == Anchors::Words
                    && matches!(previous, Some(R_PAREN | R_BRACKET | R_BRACE));
                let labels = (closed || matches!(previous, Some(COMMA | SEMICOLON)))
                    && kind != COMMENT
                    && precedes_code_on_line(&token);
                if inside || labels {
                    // A `--` comment moves to a line of its own.
                    info.same_line &= kind != COMMENT;
                    pending_leading.push(info);
                    newline_since = false;
                    continue;
                }
                // Written between a statement in a block and its `;`: the layout may not have a
                // token there to hang it on, so it goes with the `;`.
                if !newline_since && pending_leading.is_empty() {
                    if let Some(next) = next_semicolon(&token) {
                        let comments = if info.is_line {
                            &mut comments.trailing
                        } else {
                            &mut comments.before_semicolon
                        };
                        comments.entry(offset(&next)).or_default().push(info);
                        newline_since = false;
                        continue;
                    }
                }
                // A comment that ended the line of a `;` ends the line of the `;` written for it.
                if let Some(semicolon) = semicolon {
                    comments.trailing.entry(semicolon).or_default().push(info);
                    newline_since = false;
                    continue;
                }
                match last_significant {
                    // Only one `--` comment can end a line, and none may overtake one still waiting. A second one (written after the comma
                    // on the following line) leads the next token instead of being glued on.
                    Some(anchor)
                        if !newline_since
                            && pending_leading.is_empty()
                            && !comments
                                .trailing
                                .get(&anchor)
                                .is_some_and(|list| list.iter().any(|c| c.is_line)) =>
                    {
                        comments.trailing.entry(anchor).or_default().push(info);
                    }
                    _ => pending_leading.push(info),
                }
                newline_since = false;
                continue;
            }
            // A comma is transparent: we synthesize list separators ourselves and never emit the
            // real comma token, so a comment written after one (`col, -- note`) belongs to the item
            // before it. Keep the anchor and pending leads pointed at the surrounding real tokens.
            if kind == COMMA {
                previous = Some(COMMA);
                newline_since = false;
                continue;
            }
            // Inside a block the `;` is synthesized too, so comments written after one are kept
            // for it, and comments on their own lines before it are written above it.
            if ends_statement(&token) && last_significant.is_some() {
                if !pending_leading.is_empty() {
                    comments
                        .before_semicolon
                        .entry(offset(&token))
                        .or_default()
                        .append(&mut pending_leading);
                }
                semicolon = Some(offset(&token));
                previous = Some(SEMICOLON);
                newline_since = false;
                continue;
            }
            // Closing delimiters are often re-synthesized by structural list formatters. A comment
            // immediately before one would otherwise attach to a token that is never emitted and
            // force verbatim fallback for the whole statement. Keep that trailing-list comment on
            // the previous real token instead. Comments on lines of their own stay with the
            // bracket at first, for the layouts that write them above it.
            if matches!(kind, R_PAREN | R_BRACKET | R_BRACE) && !pending_leading.is_empty() {
                if let Some(anchor) = last_significant {
                    // Those that end the line of the code before stay on it, unless a `--`
                    // comment already ends that line: a second one would take the next.
                    let ended = comments
                        .trailing
                        .get(&anchor)
                        .is_some_and(|list| list.iter().any(|c| c.is_line));
                    let beside = match anchors {
                        Anchors::Words => pending_leading.len(),
                        Anchors::Tokens => pending_leading
                            .iter()
                            .take_while(|comment| comment.same_line && !(ended && comment.is_line))
                            .count(),
                    };
                    if beside > 0 {
                        comments
                            .trailing
                            .entry(anchor)
                            .or_default()
                            .extend(pending_leading.drain(..beside));
                    }
                }
            }

            // Brackets are transparent too when the layout rewrites them.
            if anchors == Anchors::Words
                && matches!(
                    kind,
                    L_PAREN | R_PAREN | L_BRACKET | R_BRACKET | L_BRACE | R_BRACE
                )
                && last_significant.is_some()
            {
                previous = Some(kind);
                newline_since = false;
                continue;
            }

            semicolon = None;
            // A significant token: it owns any pending leading comments and becomes the new anchor.
            let start = offset(&token);
            if !pending_leading.is_empty() {
                comments
                    .leading
                    .entry(start)
                    .or_default()
                    .append(&mut pending_leading);
            }
            last_significant = Some(start);
            anchor_kind = Some(kind);
            newline_since = false;
            previous = Some(kind);
        }

        // Comments with no following token become trailing of the last significant token.
        if !pending_leading.is_empty() {
            if let Some(anchor) = last_significant {
                comments
                    .trailing
                    .entry(anchor)
                    .or_default()
                    .append(&mut pending_leading);
            }
        }
        comments
    }

    pub(super) fn all_placed(&self) -> bool {
        self.leading.is_empty() && self.trailing.is_empty() && self.before_semicolon.is_empty()
    }

    pub(super) fn take_before_semicolon(&mut self, token: &SyntaxToken) -> Vec<CommentInfo> {
        self.before_semicolon
            .remove(&offset(token))
            .unwrap_or_default()
    }

    /// Whether a comment waits to be written on its own line above `token`.
    pub(super) fn leads_own_line(&self, token: &SyntaxToken) -> bool {
        self.leading.get(&offset(token)).is_some_and(|comments| {
            comments
                .first()
                .is_some_and(|comment| !comment.same_line && comment.ends_line)
        })
    }

    pub(super) fn put_leading(&mut self, token: &SyntaxToken, comments: Vec<CommentInfo>) {
        if !comments.is_empty() {
            self.leading.insert(offset(token), comments);
        }
    }

    pub(super) fn take_leading(&mut self, token: &SyntaxToken) -> Vec<CommentInfo> {
        self.leading.remove(&offset(token)).unwrap_or_default()
    }

    pub(super) fn take_trailing(&mut self, token: &SyntaxToken) -> Vec<CommentInfo> {
        self.trailing.remove(&offset(token)).unwrap_or_default()
    }

    /// The `--` comments that ended the line of the last code of `stmt`.
    pub(super) fn take_line_end(&mut self, stmt: &SyntaxNode) -> Vec<CommentInfo> {
        let Some(last) = std::iter::successors(stmt.last_token(), SyntaxToken::prev_token)
            .find(|token| !token.kind().is_trivia())
        else {
            return Vec::new();
        };
        let (line, block): (Vec<CommentInfo>, Vec<CommentInfo>) = self
            .take_trailing(&last)
            .into_iter()
            .partition(|comment| comment.is_line);
        if !block.is_empty() {
            self.trailing.insert(offset(&last), block);
        }
        line
    }

    /// Pull comments attached to the final significant token out of the statement body. The source
    /// has no semicolon token there, but the formatter synthesizes one.
    pub(super) fn take_statement_end_comments(&mut self, stmt: &SyntaxNode) -> Vec<CommentInfo> {
        let last = stmt
            .descendants_with_tokens()
            .filter_map(|el| el.into_token())
            .filter(|t| !t.kind().is_trivia())
            .last()
            // Before a trailing `,` a comment is inside the statement, not at its end.
            .filter(|t| t.kind() != COMMA);
        last.and_then(|token| self.trailing.remove(&offset(&token)))
            .unwrap_or_default()
    }
}

/// The `;` that `comment` stands right in front of.
fn next_semicolon(comment: &SyntaxToken) -> Option<SyntaxToken> {
    let line = comment.kind() == COMMENT;
    std::iter::successors(comment.next_token(), SyntaxToken::next_token)
        .find(|token| {
            !(matches!(token.kind(), WHITESPACE | NEWLINE)
                || (!line && token.kind() == BLOCK_COMMENT))
        })
        .filter(ends_statement)
}

/// Whether `token` is the `;` of a statement in a block or a `DECLARE`, which the layout writes
/// itself. Any other `;` is written like any token.
fn ends_statement(token: &SyntaxToken) -> bool {
    token.kind() == SEMICOLON
        && token
            .parent()
            .is_some_and(|parent| matches!(parent.kind(), STMT_LIST | DECLARE_SECTION))
}

/// Whether code follows `comment` on its source line.
fn precedes_code_on_line(comment: &SyntaxToken) -> bool {
    std::iter::successors(comment.next_token(), SyntaxToken::next_token)
        // `a, /* b */ /* c */ d`: both label `d`.
        .find(|token| !matches!(token.kind(), WHITESPACE | BLOCK_COMMENT))
        .is_some_and(|token| !token.kind().is_trivia())
}

/// The comments of `stmt` that follow its last code token.
pub(super) fn after_code(stmt: &SyntaxNode) -> Vec<CommentInfo> {
    let mut after = Vec::new();
    for token in stmt
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
    {
        let kind = token.kind();
        if kind.is_comment() {
            after.push(CommentInfo {
                text: token.text().trim_end().to_string(),
                is_line: kind == COMMENT,
                same_line: follows_code_on_line(&token),
                ends_line: true,
                blank_after: false,
                indentation: indentation(&token),
            });
        } else if !kind.is_trivia() {
            after.clear();
        }
    }
    after
}

/// Whether code precedes `comment` on its source line.
pub(super) fn follows_code_on_line(comment: &SyntaxToken) -> bool {
    let mut previous = comment.prev_token();
    while let Some(token) = previous {
        match token.kind() {
            NEWLINE => return false,
            kind if !kind.is_trivia() => return true,
            _ => previous = token.prev_token(),
        }
    }
    false
}

fn offset(token: &SyntaxToken) -> u32 {
    token.text_range().start().into()
}
