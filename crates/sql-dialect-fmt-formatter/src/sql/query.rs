//! Query-expression lowering: the `SELECT` pipeline and the query expressions that nest it —
//! subqueries, set operations, `WITH` queries, `MATCH_RECOGNIZE`, and flow pipelines.

use sql_dialect_fmt_syntax::{SyntaxElement, SyntaxKind, SyntaxNode};
use SyntaxKind::*;

use crate::doc::{
    concat, empty, group, group_expanded, hard_line, indent, line, soft_line, space, text, Doc,
};
use crate::{CommaStyle, SelectItemLayout};

use super::expr::{hard_item_sep, has_trailing_comma, item_sep, join_items, ListItem};
use super::scripting::first_code_token;
use super::{blank_line_before, Lowerer};

impl Lowerer {
    /// Lower a `SELECT_STMT`: a `SELECT <list>` header group followed by one clause per line.
    pub(super) fn lower_select(&mut self, select: &SyntaxNode) -> Doc {
        // DuckDB FROM-first (`FROM t SELECT …`): keep the source order — the output guard requires
        // the same meaningful-token order, so the SELECT list cannot be hoisted above FROM.
        if starts_with_from(select) {
            return self.lower_from_first_select(select);
        }
        // `SELECT` and any `DISTINCT`/`ALL` quantifier are the statement's leading tokens.
        let mut head = Vec::new();
        let mut list = None;
        let mut clauses = Vec::new();
        for child in select.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() {
                    continue;
                }
                head.push(self.token(token));
            } else if let Some(node) = child.into_node() {
                if node.kind() == SELECT_LIST {
                    list = Some(node);
                } else if is_select_clause(node.kind()) {
                    clauses.push(node);
                }
            }
        }

        let magic_comma = list.as_ref().is_some_and(has_trailing_comma);
        let list_doc = list
            .as_ref()
            .map(|list| self.lower_select_list(list, magic_comma))
            .unwrap_or_else(empty);

        let inner = concat(vec![concat(head), indent(concat(vec![line(), list_doc]))]);
        // A normal header is one group (flat when it fits, else one item per line); a magic comma
        // forces that group to break.
        let force_vertical = self.ctx.select_item_layout == SelectItemLayout::Vertical;
        let header = if magic_comma || force_vertical {
            group_expanded(inner)
        } else {
            group(inner)
        };

        let mut parts = vec![header];
        for clause in clauses {
            parts.push(hard_line());
            self.reset(); // a clause keyword starts its own line with no leading space
            parts.push(self.lower_clause(&clause));
        }
        concat(parts)
    }

    fn lower_select_list(&mut self, list: &SyntaxNode, trailing_comma: bool) -> Doc {
        let items = self.lower_items(list.children().filter(|n| n.kind() == SELECT_ITEM));
        let style = self.ctx.comma_style;
        let mut doc = join_items(items, style == CommaStyle::Leading, item_sep(style));
        if trailing_comma {
            // Re-emit the author's trailing comma (a token of the list, not of any item).
            doc = concat(vec![doc, text(",")]);
        }
        doc
    }

    /// Lower a single top-level `SELECT` clause. Most are inline; a few get structural layout.
    fn lower_clause(&mut self, clause: &SyntaxNode) -> Doc {
        match clause.kind() {
            FROM_CLAUSE => self.lower_from(clause),
            ORDER_BY_CLAUSE | GROUP_BY_CLAUSE | DISTRIBUTE_BY_CLAUSE | SORT_BY_CLAUSE
            | CLUSTER_BY_CLAUSE => self.lower_keyword_item_list(clause),
            _ => self.lower_node(clause),
        }
    }

    /// `FROM` with each `JOIN` on its own line (aligned under `FROM`). Layout only — the token
    /// stream is untouched.
    fn lower_from(&mut self, node: &SyntaxNode) -> Doc {
        if node
            .children_with_tokens()
            .any(|child| child.kind() == COMMA)
        {
            return self.lower_from_list(node);
        }
        let mut parts = Vec::new();
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() {
                    continue;
                }
                parts.push(self.token(token));
            } else if let Some(node) = child.as_node() {
                if matches!(node.kind(), JOIN | LATERAL_VIEW) {
                    parts.push(hard_line());
                    self.reset();
                }
                parts.push(self.lower_node(node));
            }
        }
        concat(parts)
    }

    /// `FROM a, b`: on one line while it fits, else one table to a line.
    fn lower_from_list(&mut self, node: &SyntaxNode) -> Doc {
        let mut head = Vec::new();
        let mut items = Vec::new();
        // What stands between two commas: a table, with its alias and joins.
        let mut item: Option<(Option<Doc>, bool, Vec<Doc>)> = None;
        for child in node.children_with_tokens() {
            if child.kind().is_trivia() {
                continue;
            }
            if head.is_empty() {
                if let Some(token) = child.as_token() {
                    head.push(self.token(token));
                    continue;
                }
            }
            if child.kind() == COMMA {
                if let Some((above, gap, parts)) = item.take() {
                    items.push(ListItem {
                        above,
                        gap,
                        doc: concat(parts),
                    });
                }
                continue;
            }
            if item.is_none() {
                self.reset();
                self.after_block_comment = false;
                let first = match &child {
                    SyntaxElement::Node(node) => first_code_token(node),
                    SyntaxElement::Token(token) => Some(token.clone()),
                };
                let gap = first.is_some_and(|token| blank_line_before(&token));
                let above = child
                    .as_node()
                    .and_then(|node| self.take_comments_above(node));
                item = Some((above, gap, Vec::new()));
            }
            let Some((_, _, parts)) = &mut item else {
                continue;
            };
            match child {
                SyntaxElement::Token(token) => parts.push(self.token(&token)),
                SyntaxElement::Node(node) => {
                    if matches!(node.kind(), JOIN | LATERAL_VIEW) {
                        parts.push(hard_line());
                        self.reset();
                    }
                    parts.push(self.lower_node(&node));
                }
            }
        }
        if let Some((above, gap, parts)) = item {
            items.push(ListItem {
                above,
                gap,
                doc: concat(parts),
            });
        }
        let body = join_items(
            items,
            self.ctx.comma_style == CommaStyle::Leading,
            item_sep(self.ctx.comma_style),
        );
        group(concat(vec![
            concat(head),
            indent(concat(vec![line(), body])),
        ]))
    }

    /// A `KEYWORD item, item` clause (`ORDER BY`, `GROUP BY`) whose items wrap one-per-line when
    /// they do not fit. The leading keywords are the tokens before the first item node; valueless
    /// forms like `GROUP BY ALL` (no item nodes) are emitted as-is.
    pub(super) fn lower_keyword_item_list(&mut self, node: &SyntaxNode) -> Doc {
        let mut head = Vec::new();
        let mut items = Vec::new();
        let mut seen_item = false;
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() {
                    continue;
                }
                if !seen_item {
                    head.push(self.token(token));
                }
                // Commas between items are dropped here; the join re-synthesizes them.
            } else if let Some(node) = child.as_node() {
                seen_item = true;
                items.push(self.lower_item(node));
            }
        }
        if items.is_empty() {
            return concat(head);
        }
        let body = indent(concat(vec![
            line(),
            join_items(
                items,
                self.ctx.comma_style == CommaStyle::Leading,
                item_sep(self.ctx.comma_style),
            ),
        ]));
        group(concat(vec![concat(head), body]))
    }

    /// `MATCH_RECOGNIZE ( ... )` with each body clause (PARTITION BY / ORDER BY / MEASURES /
    /// PER MATCH / AFTER MATCH SKIP / PATTERN / SUBSET / DEFINE) on its own indented line.
    pub(super) fn lower_match_recognize(&mut self, node: &SyntaxNode) -> Doc {
        let mut head = Vec::new();
        let mut clauses = Vec::new();
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                // The header is the `MATCH_RECOGNIZE` word; the parens are synthesized below.
                if token.kind().is_trivia() || matches!(token.kind(), L_PAREN | R_PAREN) {
                    continue;
                }
                head.push(self.token(token));
            } else if let Some(node) = child.as_node() {
                self.reset();
                clauses.push(concat(vec![hard_line(), self.lower_node(node)]));
            }
        }
        clauses.extend(self.lines_above_closer(node, R_PAREN));
        self.resume_after(R_PAREN);
        concat(vec![
            concat(head),
            space(),
            text("("),
            indent(concat(clauses)),
            hard_line(),
            text(")"),
        ])
    }

    /// `PATTERN ( <row pattern> )`: the keyword up-cased, the pattern body emitted verbatim so its
    /// regex-like quantifiers (`A+`, `B*`, `(C | D){1,3}`) are never re-spaced.
    pub(super) fn lower_pattern_clause(&mut self, node: &SyntaxNode) -> Doc {
        let mut parts = Vec::new();
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() {
                    continue;
                }
                parts.push(self.token(token)); // PATTERN
            } else if let Some(node) = child.as_node() {
                // `node.text()` can carry the leading inter-token space on a reparse; trim it so the
                // single explicit space stays idempotent.
                parts.push(concat(vec![space(), self.verbatim_node(node)]));
                self.resume_after(R_PAREN);
            }
        }
        concat(parts)
    }

    /// A flow-operator pipeline `<stmt> ->> <stmt> ->> ...`: each statement formatted normally, the
    /// `->>` operator leading each continuation line. No semicolons are inserted between steps.
    pub(super) fn lower_flow(&mut self, node: &SyntaxNode) -> Doc {
        let mut parts = Vec::new();
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind() == FLOW_PIPE {
                    parts.push(hard_line());
                    parts.push(text("->>"));
                    parts.push(space());
                }
            } else if let Some(node) = child.as_node() {
                self.reset();
                parts.push(self.lower_query(node));
            }
        }
        concat(parts)
    }

    /// Dispatch a query expression to its structural rule (a bare `SELECT`) or the generic walker.
    pub(super) fn lower_query(&mut self, node: &SyntaxNode) -> Doc {
        match node.kind() {
            SELECT_STMT => self.lower_select(node),
            _ => self.lower_node(node),
        }
    }

    /// DuckDB FROM-first query: emit children in source order, each clause on its own line and the
    /// `SELECT` list inline (see [`Self::lower_select`]).
    fn lower_from_first_select(&mut self, select: &SyntaxNode) -> Doc {
        let mut parts = Vec::new();
        let mut first = true;
        for child in select.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() {
                    continue;
                }
                if !first && token.kind() == SELECT_KW {
                    parts.push(hard_line());
                    self.reset();
                }
                parts.push(self.token(token));
                first = false;
            } else if let Some(node) = child.into_node() {
                if is_select_clause(node.kind()) {
                    if !first {
                        parts.push(hard_line());
                    }
                    self.reset();
                    parts.push(self.lower_clause(&node));
                } else {
                    parts.push(self.lower_node(&node));
                }
                first = false;
            }
        }
        concat(parts)
    }

    /// A parenthesized subquery `( query )`: inline when it fits, otherwise the body is indented on
    /// its own lines. A multi-clause inner `SELECT` carries hard lines, which force the break.
    pub(super) fn lower_subquery(&mut self, node: &SyntaxNode) -> Doc {
        let inner = node.children().next();
        // `LET x := (SELECT ...)` and friends stay on one line while short, like `IN (SELECT ...)`.
        let in_statement_tail = node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                SET_STMT | LET_STMT | ASSIGN_STMT | RETURN_STMT | SCRIPT_STMT | DECLARE_ITEM
            )
        });
        if in_statement_tail {
            if let Some(query) = inner.as_ref().filter(|n| self.reads_on_one_line(n)) {
                return self.lower_inline_query(query);
            }
        }
        self.lower_query_block(inner)
    }

    /// Whether a parenthesized query is short enough to sit inside its line.
    pub(super) fn reads_on_one_line(&self, query: &SyntaxNode) -> bool {
        // A comment between the `(` and what precedes it would end up inside, and one before the
        // `)` would end up outside.
        let commented_before = query.first_token().is_some_and(|first| {
            std::iter::successors(first.prev_token(), |token| token.prev_token())
                .take_while(|token| token.kind().is_trivia() || token.kind() == L_PAREN)
                .any(|token| token.kind().is_comment())
        });
        let commented_after = query.last_token().is_some_and(|last| {
            std::iter::successors(last.next_token(), |token| token.next_token())
                .take_while(|token| token.kind().is_trivia())
                .any(|token| token.kind().is_comment())
        });
        if commented_before || commented_after {
            return false;
        }
        let limit = self.ctx.line_width * 2 / 3;
        let mut width = 0;
        for token in query
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
        {
            if token.kind().is_comment() {
                return false;
            }
            if !token.kind().is_trivia() {
                width += token.text().chars().count() + 1;
                // Stop early: nested queries would otherwise be walked once per level.
                if width > limit {
                    return false;
                }
            }
        }
        true
    }

    /// `(query)` on the current line.
    pub(super) fn lower_inline_query(&mut self, query: &SyntaxNode) -> Doc {
        let open_sep = self.sep_before(L_PAREN);
        self.reset();
        let body = self.lower_node(query);
        self.resume_after(R_PAREN);
        concat(vec![open_sep, text("("), body, text(")")])
    }

    /// `(`, the query indented on its own lines, `)`.
    pub(super) fn lower_query_block(&mut self, inner: Option<SyntaxNode>) -> Doc {
        let open_sep = self.sep_before(L_PAREN);
        self.reset();
        let closer = inner
            .as_ref()
            .and_then(|query| query.last_token())
            .and_then(|last| {
                std::iter::successors(last.next_token(), |token| token.next_token())
                    .find(|token| !token.kind().is_trivia())
            })
            .filter(|token| token.kind() == R_PAREN);
        let body = inner.map(|n| self.lower_query(&n)).unwrap_or_else(empty);
        let tail = closer
            .map(|closer| self.closing_lines(&closer))
            .unwrap_or_default();
        self.resume_after(R_PAREN);
        let content = concat(vec![
            text("("),
            indent(concat(vec![soft_line(), body, concat(tail)])),
            soft_line(),
            text(")"),
        ]);
        concat(vec![open_sep, group(content)])
    }

    /// A set operation (`UNION [ALL] / EXCEPT / INTERSECT / MINUS`): each operand on its own line(s)
    /// with the operator keyword(s) between them. Chained operations flatten because the left
    /// operand is itself a `SET_OP`.
    pub(super) fn lower_set_op(&mut self, node: &SyntaxNode) -> Doc {
        let mut operands = Vec::new();
        let mut ops = Vec::new();
        let mut op_started = false;
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() {
                    continue;
                }
                // Reset only before the first operator keyword; the rest (`ALL`/`DISTINCT`) keep
                // their normal spacing so we get `UNION ALL`, not `UNIONALL`.
                if !op_started {
                    self.reset();
                    op_started = true;
                }
                ops.push(self.token(token));
            } else if let Some(node) = child.as_node() {
                self.reset();
                op_started = false;
                operands.push(self.lower_query(node));
            }
        }
        // Consume the operands by value (the `Vec` is discarded afterwards) so the operand subtrees
        // move into the result instead of being cloned.
        let mut operands = operands.into_iter();
        let mut parts = Vec::new();
        if let Some(lhs) = operands.next() {
            parts.push(lhs);
        }
        // Operator keywords (e.g. `UNION ALL`) share one line between the operands.
        parts.push(hard_line());
        parts.push(concat(ops));
        if let Some(rhs) = operands.next() {
            parts.push(hard_line());
            parts.push(rhs);
        }
        concat(parts)
    }

    /// A `WITH` query: the CTE clause, then the main query on its own line.
    pub(super) fn lower_with_query(&mut self, node: &SyntaxNode) -> Doc {
        let mut parts = Vec::new();
        for child in node.children() {
            if child.kind() == WITH_CLAUSE {
                self.reset();
                parts.push(self.lower_with_clause(&child));
            } else {
                parts.push(hard_line());
                self.reset();
                parts.push(self.lower_query(&child));
            }
        }
        concat(parts)
    }

    /// `WITH [RECURSIVE] cte AS (...), other AS (...)` — one CTE per line.
    fn lower_with_clause(&mut self, node: &SyntaxNode) -> Doc {
        let mut head = Vec::new(); // `WITH` and an optional `RECURSIVE`
        let mut ctes = Vec::new();
        let mut head_commented = false;
        for child in node.children_with_tokens() {
            if let Some(token) = child.as_token() {
                if token.kind().is_trivia() || token.kind() == COMMA {
                    continue;
                }
                if ctes.is_empty() {
                    head.push(self.token(token));
                    head_commented |= self.line_comment_pending;
                }
            } else if let Some(node) = child.as_node() {
                ctes.push(self.lower_item(node));
            }
        }
        concat(vec![
            concat(head),
            // A `--` comment after `WITH` ends its line.
            if head_commented { hard_line() } else { space() },
            join_items(ctes, false, hard_item_sep(self.ctx.comma_style)),
        ])
    }
}

/// Whether a SELECT statement is written FROM-first (its first significant element is the FROM
/// clause).
fn starts_with_from(select: &SyntaxNode) -> bool {
    select
        .children_with_tokens()
        .find(|element| !element.kind().is_trivia())
        .is_some_and(|element| element.kind() == FROM_CLAUSE)
}

fn is_select_clause(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        FROM_CLAUSE
            | PREWHERE_CLAUSE
            | WHERE_CLAUSE
            | DISTRIBUTE_BY_CLAUSE
            | SORT_BY_CLAUSE
            | CLUSTER_BY_CLAUSE
            | GROUP_BY_CLAUSE
            | HAVING_CLAUSE
            | QUALIFY_CLAUSE
            | ORDER_BY_CLAUSE
            | LIMIT_CLAUSE
            | OFFSET_CLAUSE
            | START_WITH_CLAUSE
            | CONNECT_BY_CLAUSE
            | FOR_CLAUSE
            | INTO_CLAUSE
            | SETTINGS_CLAUSE
            | FORMAT_CLAUSE
    )
}
