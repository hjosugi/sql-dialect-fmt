//! Expression and delimited-list lowering: parenthesized comma lists, collection literals,
//! `CASE`/`IN`/logical chains, and the shared bracketed-list builders.

use sql_dialect_fmt_syntax::{SyntaxKind, SyntaxNode, SyntaxToken};
use SyntaxKind::*;

use crate::doc::{
    break_parent, concat, empty, empty_line_at_next_break, group, group_expanded, group_with_width,
    hard_line, if_group_breaks, indent, join, line, soft_line, space, text, Doc,
};
use crate::{CommaStyle, LogicalOperatorNewline};

use super::Lowerer;

impl Lowerer {
    pub(super) fn lower_window_spec(&mut self, node: &SyntaxNode) -> Doc {
        let open_sep = self.sep_before(L_PAREN);
        let mut segments = Vec::new();
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() || matches!(token.kind(), L_PAREN | R_PAREN) {
                    continue;
                }
                self.reset();
                segments.push(self.token(token));
            } else if let Some(node) = child.as_node() {
                self.reset();
                segments.push(self.lower_node(node));
            }
        }
        let tail = self.lines_above_closer(node, R_PAREN);
        self.resume_after(R_PAREN);
        concat(vec![open_sep, paren_grouped_segments(segments, tail)])
    }

    pub(super) fn lower_logical_expr(&mut self, node: &SyntaxNode) -> Doc {
        let Some(op) = logical_chain_operator(node) else {
            return self.lower_children(node);
        };
        if !is_logical_chain(node, op) {
            return self.lower_children(node);
        }
        // The outermost chain of an indented condition needs no second indent.
        let indented = std::mem::take(&mut self.condition_indented);
        let mut operands = Vec::new();
        self.collect_logical_operands(node, op, &mut operands, &mut None);

        let mut operands = operands.into_iter();
        let (_, _, first) = operands.next().expect("a chain has two operands");
        let mut parts = vec![first];
        let mut tail = Vec::new();
        for (operator, gap, operand) in operands {
            let operator = operator.unwrap_or_else(empty);
            if gap {
                tail.push(break_parent());
            }
            match self.ctx.logical_operator_newline {
                LogicalOperatorNewline::Before => {
                    tail.extend([line(), operator, space(), operand]);
                }
                LogicalOperatorNewline::After => {
                    tail.extend([space(), operator, line(), operand]);
                }
            }
        }
        parts.push(if indented {
            concat(tail)
        } else {
            indent(concat(tail))
        });
        group(concat(parts))
    }

    /// The operands of an `AND`/`OR` chain in order, each with the operator written before it.
    /// The operators are the source's own tokens, so a comment beside one has a place to go.
    fn collect_logical_operands(
        &mut self,
        node: &SyntaxNode,
        op: SyntaxKind,
        out: &mut Vec<(Option<Doc>, bool, Doc)>,
        operator: &mut Option<(Doc, bool)>,
    ) {
        if is_logical_chain(node, op) {
            let children: Vec<_> = node.children().collect();
            self.collect_logical_operands(&children[0], op, out, operator);
            self.reset();
            let leads = self.ctx.logical_operator_newline == LogicalOperatorNewline::Before;
            *operator = node
                .children_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| token.kind() == op)
                .map(|token| {
                    let gap = leads && super::blank_line_before(&token);
                    (self.token(&token), gap)
                });
            self.reset();
            self.collect_logical_operands(&children[1], op, out, operator);
            return;
        }
        if !out.is_empty() {
            self.reset();
        }
        // A line starts with the operand where the operator ends the one before.
        let gap_before = self.ctx.logical_operator_newline == LogicalOperatorNewline::After
            && has_empty_line_before_item(node);
        let operand = self.lower_node(node);
        let (operator, gap) = match operator.take() {
            Some((operator, gap)) => (Some(operator), gap || gap_before),
            None => (None, false),
        };
        out.push((operator, gap, operand));
    }

    /// A type name. Ordinary types render exactly like [`Self::lower_children`]; Oracle anchored
    /// types (`emp%TYPE`) are tightened so `%` hugs the identifier, matching Oracle convention.
    pub(super) fn lower_type_name(&mut self, node: &SyntaxNode) -> Doc {
        let tokens: Vec<_> = node
            .children_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(|token| !token.kind().is_trivia())
            .collect();
        let mut parts = Vec::new();
        let mut index = 0;
        while index < tokens.len() {
            let token = &tokens[index];
            if token.kind() == PERCENT && index + 1 < tokens.len() {
                parts.push(text(format!("%{}", tokens[index + 1].text())));
                index += 2;
                continue;
            }
            parts.push(self.token(token));
            index += 1;
        }
        concat(parts)
    }

    /// A parenthesized expression `( expr )`. By default it stays inline (as before); when
    /// `expression_width` is set and the source exceeds it, the body is placed on its own lines,
    /// matching `sql-formatter`'s `expressionWidth`.
    pub(super) fn lower_paren_expr(&mut self, node: &SyntaxNode) -> Doc {
        let Some(width) = self.ctx.expression_width else {
            return self.lower_children(node);
        };
        let open_sep = self.sep_before(L_PAREN);
        let mut inner = Vec::new();
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() || matches!(token.kind(), L_PAREN | R_PAREN) {
                    continue;
                }
                inner.push(self.token(token));
            } else if let Some(inner_node) = child.into_node() {
                inner.push(self.lower_node(&inner_node));
            }
        }
        let tail = self.lines_above_closer(node, R_PAREN);
        self.resume_after(R_PAREN);
        let content = concat(vec![
            text("("),
            indent(concat(vec![soft_line(), concat(inner), concat(tail)])),
            soft_line(),
            text(")"),
        ]);
        concat(vec![open_sep, group_with_width(content, width)])
    }

    /// `( item, item )` with width-driven wrapping and magic-trailing-comma explosion. The items
    /// are the node's child *nodes*; parentheses and commas are its tokens. An aggregate quantifier
    /// (`DISTINCT`/`ALL`) is a leading token of the list and is emitted just inside the `(`.
    pub(super) fn lower_paren_list(&mut self, node: &SyntaxNode) -> Doc {
        // A column-name list (`INSERT INTO t (a, b)`, a derived-table alias `t (c1, c2)`, a `USING
        // (a, b)`) attaches to the preceding name/keyword and always takes a leading space — unlike
        // a call's `ARG_LIST`, which hugs its callee (`coalesce(a, b)`). Match `CREATE TABLE t (…)`.
        let open_sep = if node.kind() == COLUMN_LIST && self.prev.is_some() {
            space()
        } else {
            self.sep_before(L_PAREN)
        };
        let trailing = paren_list_has_trailing_comma(node);
        let quantifier = node
            .children_with_tokens()
            .filter_map(|el| el.into_token())
            .find(|t| matches!(t.kind(), DISTINCT_KW | ALL_KW));
        let prefix = if let Some(token) = quantifier {
            self.reset();
            concat(vec![self.token(&token), space()])
        } else {
            empty()
        };
        let items = self.lower_items(node.children());
        let tail = self.lines_above_closer(node, R_PAREN);
        self.resume_after(R_PAREN);
        concat(vec![
            open_sep,
            bracketed(
                prefix,
                items,
                trailing,
                self.ctx.expression_width,
                self.ctx.comma_style,
                tail,
            ),
        ])
    }

    pub(super) fn lower_delimited_list(
        &mut self,
        node: &SyntaxNode,
        open: SyntaxKind,
        close: SyntaxKind,
        open_text: &'static str,
        close_text: &'static str,
    ) -> Doc {
        let open_sep = self.sep_before(open);
        let trailing = delimited_list_has_trailing_comma(node, close);
        let items = self.lower_items(node.children());
        let tail = self.lines_above_closer(node, close);
        self.resume_after(close);
        concat(vec![
            open_sep,
            delimited(
                (open_text, close_text),
                empty(),
                items,
                trailing,
                self.ctx.expression_width,
                self.ctx.comma_style,
                tail,
            ),
        ])
    }

    pub(super) fn lower_object_field(&mut self, node: &SyntaxNode) -> Doc {
        let mut parts = Vec::new();
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() {
                    continue;
                }
                parts.push(self.token(token));
                if token.kind() == COLON {
                    parts.push(space());
                    self.reset();
                }
            } else if let Some(node) = child.as_node() {
                parts.push(self.lower_node(node));
            }
        }
        concat(parts)
    }

    pub(super) fn lower_bind_marker(&mut self, node: &SyntaxNode) -> Doc {
        let mut parts = Vec::new();
        let mut first_significant = true;
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() {
                    continue;
                }
                if first_significant && token.kind() == COLON {
                    let sep = self.sep_before(IDENT);
                    self.reset();
                    parts.push(sep);
                }
                parts.push(self.token(token));
                first_significant = false;
            } else if let Some(node) = child.as_node() {
                parts.push(self.lower_node(node));
                first_significant = false;
            }
        }
        self.resume_after(R_PAREN);
        concat(parts)
    }

    pub(super) fn lower_value_children(&mut self, node: &SyntaxNode) -> Doc {
        let doc = self.lower_children(node);
        self.resume_after(R_PAREN);
        doc
    }

    /// A `CASE` expression: flat when it fits, otherwise one arm per line with `END` dedented:
    ///
    /// ```text
    /// CASE
    ///     WHEN c THEN r
    ///     ELSE e
    /// END
    /// ```
    pub(super) fn lower_case(&mut self, node: &SyntaxNode) -> Doc {
        let mut head = Vec::new(); // `CASE` and an optional simple-CASE operand
        let mut arms = Vec::new(); // each `WHEN .. THEN ..` and the `ELSE ..`
        let mut end = empty();
        let mut else_kw: Option<Doc> = None;
        let mut seen_arm = false;

        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                match token.kind() {
                    k if k.is_trivia() => {}
                    CASE_KW => head.push(self.token(token)),
                    ELSE_KW => {
                        self.reset();
                        else_kw = Some(self.token(token));
                    }
                    END_KW => {
                        self.reset();
                        end = self.token(token);
                    }
                    _ => head.push(self.token(token)),
                }
            } else if let Some(node) = child.as_node() {
                if node.kind() == CASE_WHEN {
                    seen_arm = true;
                    self.reset();
                    arms.push(self.lower_node(node));
                } else if let Some(kw) = else_kw.take() {
                    self.reset();
                    arms.push(concat(vec![kw, space(), self.lower_node(node)]));
                } else if !seen_arm {
                    // A simple CASE operand: `CASE x WHEN ...`.
                    self.reset();
                    head.push(space());
                    head.push(self.lower_node(node));
                }
            }
        }

        let mut body = Vec::new();
        for arm in arms {
            body.push(line());
            body.push(arm);
        }
        self.prev = Some(END_KW);
        self.prev_unary = false;
        group(concat(vec![
            concat(head),
            indent(concat(body)),
            line(),
            end,
        ]))
    }

    /// `x [NOT] IN ( ... )`. Unlike a call's `ARG_LIST`, the parentheses here are tokens of the
    /// `IN_EXPR` itself and the comma list is a nested `EXPR_LIST`, so we stitch them back into the
    /// same structural bracket (a value subquery is rendered inline).
    pub(super) fn lower_in_expr(&mut self, node: &SyntaxNode) -> Doc {
        let elems: Vec<_> = node
            .children_with_tokens()
            .filter(|el| !el.kind().is_trivia())
            .collect();
        let mut parts = Vec::new();
        let mut i = 0;
        while i < elems.len() {
            if elems[i].kind() == L_PAREN {
                if let Some(inner) = elems.get(i + 1).and_then(|e| e.as_node()) {
                    let open_sep = self.sep_before(L_PAREN);
                    if inner.kind() == EXPR_LIST {
                        let trailing = has_trailing_comma(inner);
                        let items = self.lower_items(inner.children());
                        let tail = self.lines_above_closer(node, R_PAREN);
                        self.resume_after(R_PAREN);
                        parts.push(concat(vec![
                            open_sep,
                            bracketed(
                                empty(),
                                items,
                                trailing,
                                self.ctx.expression_width,
                                self.ctx.comma_style,
                                tail,
                            ),
                        ]));
                    } else if self.reads_on_one_line(inner) {
                        self.reset();
                        let body = self.lower_node(inner);
                        self.resume_after(R_PAREN);
                        parts.push(concat(vec![open_sep, text("("), body, text(")")]));
                    } else {
                        // `open_sep` was taken above; the block computes the same one.
                        parts.push(self.lower_query_block(Some(inner.clone())));
                    }
                    i += 2; // `(` and the inner node
                    if elems.get(i).map(|e| e.kind()) == Some(R_PAREN) {
                        i += 1; // the matching `)`
                    }
                    continue;
                }
            }
            if let Some(token) = elems[i].as_token() {
                parts.push(self.token(token));
            } else if let Some(node) = elems[i].as_node() {
                parts.push(self.lower_node(node));
            }
            i += 1;
        }
        concat(parts)
    }

    /// Lower each child node as a list item from a fresh spacing state (the surrounding brackets and
    /// the join own all inter-item spacing).
    pub(super) fn lower_items(&mut self, nodes: impl Iterator<Item = SyntaxNode>) -> Vec<ListItem> {
        nodes.map(|node| self.lower_item(&node)).collect()
    }

    pub(super) fn lower_item(&mut self, node: &SyntaxNode) -> ListItem {
        self.reset();
        // The list's own separator or bracket stands between an earlier comment and this item.
        self.after_block_comment = false;
        // Read before the comments above the item are taken from it.
        let gap = has_empty_line_before_item(node);
        let above = self.take_comments_above(node);
        ListItem {
            above,
            gap,
            doc: self.lower_node(node),
        }
    }

    /// In leading-comma style, the comments on their own lines above an item go above its comma
    /// too, not between the two.
    pub(super) fn take_comments_above(&mut self, node: &SyntaxNode) -> Option<Doc> {
        if self.ctx.comma_style != CommaStyle::Leading {
            return None;
        }
        let first = node
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .find(|token| !token.kind().is_trivia())?;
        // One written after the comma in front is above the item too: that comma is moved.
        let after_comma = std::iter::successors(first.prev_token(), SyntaxToken::prev_token)
            .find(|token| !token.kind().is_trivia())
            .is_some_and(|token| token.kind() == COMMA);
        let comments = self.comments.take_leading(&first);
        if comments
            .iter()
            .any(|comment| !comment.ends_line || (comment.same_line && !after_comma))
        {
            self.comments.put_leading(&first, comments);
            return None;
        }
        let mut lines = Vec::new();
        let mut blank = false;
        for comment in comments {
            if !lines.is_empty() {
                lines.push(hard_line());
                if blank {
                    lines.push(hard_line());
                }
            }
            blank = comment.blank_after;
            lines.push(comment.doc());
        }
        if blank {
            lines.push(hard_line());
        }
        (!lines.is_empty()).then(|| concat(lines))
    }
}

/// Whether an empty line stands between `node` and the item before it.
fn has_empty_line_before_item(node: &SyntaxNode) -> bool {
    let Some(first) = node
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| !token.kind().is_trivia())
    else {
        return false;
    };
    let comma = std::iter::successors(first.prev_token(), SyntaxToken::prev_token)
        .find(|token| !token.kind().is_trivia())
        .filter(|token| token.kind() == COMMA);
    super::blank_line_before(&first) || comma.is_some_and(|comma| super::blank_line_before(&comma))
}

fn paren_grouped_segments(segments: Vec<Doc>, tail: Vec<Doc>) -> Doc {
    if segments.is_empty() && tail.is_empty() {
        return text("()");
    }
    group(concat(vec![
        text("("),
        indent(concat(vec![
            soft_line(),
            join(line(), segments),
            concat(tail),
        ])),
        soft_line(),
        text(")"),
    ]))
}

fn is_logical_chain(node: &SyntaxNode, op: SyntaxKind) -> bool {
    node.kind() == BIN_EXPR
        && logical_chain_operator(node) == Some(op)
        && node.children().count() == 2
}

fn logical_chain_operator(node: &SyntaxNode) -> Option<SyntaxKind> {
    node.children_with_tokens()
        .filter_map(|el| el.into_token())
        .filter(|token| !token.kind().is_trivia())
        .map(|token| token.kind())
        .find(|kind| matches!(kind, AND_KW | OR_KW))
}

/// Build `( items )`: flat when it fits, one-per-line when it does not, and force-exploded (with
/// the preserved trailing comma) when `trailing` is set. An exploded list propagates the break to
/// its ancestors, so a multiline collection never sits inline. When `width` is set, the list stays
/// flat iff its own width is at most `width` (`expression_width`).
pub(super) fn bracketed(
    prefix: Doc,
    items: Vec<ListItem>,
    trailing: bool,
    width: Option<usize>,
    comma_style: CommaStyle,
    tail: Vec<Doc>,
) -> Doc {
    delimited(
        ("(", ")"),
        prefix,
        items,
        trailing,
        width,
        comma_style,
        tail,
    )
}

fn delimited(
    (open, close): (&'static str, &'static str),
    prefix: Doc,
    items: Vec<ListItem>,
    trailing: bool,
    width: Option<usize>,
    comma_style: CommaStyle,
    tail: Vec<Doc>,
) -> Doc {
    if items.is_empty() {
        let mut parts = vec![text(open), prefix];
        if !tail.is_empty() {
            parts.extend([indent(concat(tail)), hard_line()]);
        }
        parts.push(text(close));
        return concat(parts);
    }
    let align = comma_style == CommaStyle::Leading;
    let joined = join_items(items, align, item_sep(comma_style));
    let body = if trailing {
        concat(vec![soft_line(), joined, text(",")])
    } else {
        concat(vec![soft_line(), joined])
    };

    // `prefix` (e.g. an aggregate `DISTINCT`) hugs the open paren, before the (soft) first break.
    let content = concat(vec![
        text(open),
        prefix,
        // `tail`: comments on their own lines above the closing bracket.
        indent(concat(vec![body, concat(tail)])),
        soft_line(),
        text(close),
    ]);
    if trailing {
        group_expanded(content)
    } else if let Some(width) = width {
        group_with_width(content, width)
    } else {
        group(content)
    }
}

/// Whether `node`'s last significant child token is a comma (a tolerated trailing comma).
pub(super) fn has_trailing_comma(node: &SyntaxNode) -> bool {
    node.children_with_tokens()
        .filter(|el| !el.kind().is_trivia())
        .last()
        .is_some_and(|el| el.kind() == COMMA)
}

/// Width-sensitive separator between comma-list items.
pub(super) fn item_sep(comma_style: CommaStyle) -> Doc {
    match comma_style {
        CommaStyle::Trailing => concat(vec![text(","), line()]),
        CommaStyle::Leading => if_group_breaks(
            concat(vec![line(), text(", ")]),
            concat(vec![text(","), space()]),
        ),
    }
}

/// A list item, with the comments to write above it and its comma.
pub(super) struct ListItem {
    pub(super) above: Option<Doc>,
    /// The source had an empty line between this item and the one before.
    pub(super) gap: bool,
    pub(super) doc: Doc,
}

impl ListItem {
    /// The item behind `separator`, its comments above both.
    pub(super) fn after(self, separator: Option<Doc>) -> Vec<Doc> {
        let mut parts = Vec::new();
        if self.gap && separator.is_some() {
            parts.extend([break_parent(), empty_line_at_next_break()]);
        }
        match (self.above, separator) {
            (Some(above), Some(_)) => {
                parts.extend([hard_line(), above, hard_line(), text(", "), self.doc]);
            }
            (Some(above), None) => parts.extend([above, hard_line(), self.doc]),
            (None, separator) => parts.extend(separator.into_iter().chain([self.doc])),
        }
        parts
    }
}

/// The items with `separator` between them. With `align`, for leading commas, the first item is
/// indented by the width of `, ` once the list breaks, so that the items line up.
pub(super) fn join_items(items: Vec<ListItem>, align: bool, separator: Doc) -> Doc {
    let align = align && items.len() > 1;
    let mut parts = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        // Items set apart by an empty line stay so, which takes one line each.
        if item.gap && index > 0 {
            parts.extend([break_parent(), empty_line_at_next_break()]);
        }
        match item.above {
            Some(above) if index > 0 => {
                parts.extend([hard_line(), above, hard_line(), text(", ")]);
            }
            Some(above) => parts.extend([above, hard_line()]),
            None if index > 0 => parts.push(separator.clone()),
            None => {}
        }
        if index == 0 && align {
            parts.push(if_group_breaks(text("  "), empty()));
        }
        // An aligned item starts further right than the list: so do the lines inside it.
        parts.push(if align { indent(item.doc) } else { item.doc });
    }
    concat(parts)
}

/// Separator for lists that are always one-item-per-line.
pub(super) fn hard_item_sep(comma_style: CommaStyle) -> Doc {
    match comma_style {
        CommaStyle::Trailing => concat(vec![text(","), hard_line()]),
        CommaStyle::Leading => concat(vec![hard_line(), text(", ")]),
    }
}

/// Does a parenthesized list end with `, )` — a tolerated trailing comma? (The last two significant
/// tokens are `COMMA R_PAREN`.)
pub(super) fn paren_list_has_trailing_comma(node: &SyntaxNode) -> bool {
    delimited_list_has_trailing_comma(node, R_PAREN)
}

fn delimited_list_has_trailing_comma(node: &SyntaxNode, close: SyntaxKind) -> bool {
    let mut prev = None;
    let mut last = None;
    for el in node.children_with_tokens() {
        if !el.kind().is_trivia() {
            prev = last;
            last = Some(el.kind());
        }
    }
    last == Some(close) && prev == Some(COMMA)
}
