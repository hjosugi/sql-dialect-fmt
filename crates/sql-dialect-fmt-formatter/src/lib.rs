//! **sql-dialect-fmt-formatter** — the formatting half of the toolchain.
//!
//! Two layers:
//! * [`doc`] — a grammar-agnostic pretty-printing engine (a `Doc` IR + width-aware printer) in the
//!   Wadler → Prettier → biome/ruff lineage. Depends on nothing SQL-specific.
//! * `sql` — the Snowflake SQL rules that lower the parser's lossless CST into `Doc`s.
//!
//! [`format()`] ties them together: parse → lower → print. Like the parser, it never panics; input
//! it cannot model structurally is preserved verbatim, so formatting is always content-preserving.
//!
//! ```
//! use sql_dialect_fmt_formatter::{format, FormatOptions};
//! let out = format("select a,b from t", &FormatOptions::default());
//! assert_eq!(out, "SELECT\n  a,\n  b\nFROM t;\n");
//! ```
//!
//! ## Public API stability
//!
//! [`FormatOptions`] is the configuration entry point and is `#[non_exhaustive]`: build it from
//! [`FormatOptions::default`] and refine it with the `with_*` methods so adding future knobs stays
//! backwards compatible.

pub mod doc;
mod kept;
mod output;
mod params;
pub mod range;
mod sql;

#[doc(inline)]
pub use doc::{print, Doc, PrintOptions};
pub use kept::Kept;
pub use params::{substitute_params, substitute_params_with};
pub use range::{format_range, RangeEdit};
pub use sql_dialect_fmt_lexer::{ParamTypes, PlaceholderMatcher};

/// Custom placeholder matchers threaded through one format call (see [`PlaceholderMatcher`]).
pub type Placeholders<'a> = &'a [&'a dyn PlaceholderMatcher];
use std::ops::Range;

use sql_dialect_fmt_parser::ParseError;
pub use sql_dialect_fmt_syntax::Dialect;

use output::OutputGuard;
use sql::Ctx;

/// How SQL keywords should be cased in formatted output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeywordCase {
    /// Upper-case recognized keywords (`SELECT`, `FROM`).
    Upper,
    /// Lower-case recognized keywords (`select`, `from`).
    Lower,
    /// Preserve the source spelling of recognized keywords.
    Preserve,
}

/// Output line-ending policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LineEnding {
    /// Use the first line ending found in the input, falling back to LF when there is none.
    Auto,
    /// Always write LF (`\n`).
    Lf,
    /// Always write CRLF (`\r\n`).
    Crlf,
}

/// How top-level `SELECT` items are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SelectItemLayout {
    /// Keep a short list beside `SELECT`; wrap it only when it exceeds [`FormatOptions::line_width`].
    Auto,
    /// Put the list below `SELECT` with one item per line.
    Vertical,
}

/// Where commas are placed when a comma-separated list wraps across lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommaStyle {
    /// Attach the comma to the preceding item (`item,`).
    Trailing,
    /// Attach the comma to the following item (`, item`).
    Leading,
}

/// Where a logical operator (`AND`/`OR`) sits when a boolean expression wraps across lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LogicalOperatorNewline {
    /// The operator starts the continuation line (the default; matches Prettier-style SQL).
    Before,
    /// The operator ends the previous line.
    After,
}

/// Options controlling formatting. Opinionated and intentionally small.
///
/// This type is `#[non_exhaustive]`: future releases may add knobs without it being a breaking
/// change. Consequently, callers in other crates cannot build it with a struct literal. Start from
/// [`FormatOptions::default`] and adjust it through the `with_*` builder methods instead:
///
/// ```
/// use sql_dialect_fmt_formatter::FormatOptions;
/// let options = FormatOptions::default()
///     .with_line_width(80)
///     .with_indent_width(2)
///     .with_keyword_case(sql_dialect_fmt_formatter::KeywordCase::Preserve);
/// assert_eq!(options.line_width, 80);
/// assert_eq!(options.indent_width, 2);
/// assert_eq!(options.keyword_case, sql_dialect_fmt_formatter::KeywordCase::Preserve);
/// ```
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct FormatOptions {
    /// Target line width the printer keeps within where it can.
    pub line_width: usize,
    /// Spaces per indentation level.
    pub indent_width: usize,
    /// Upper-case SQL keywords.
    ///
    /// Kept for 1.x source compatibility. New code should use [`FormatOptions::keyword_case`] or
    /// [`FormatOptions::with_keyword_case`]. When this is set to `false` and `keyword_case` is still
    /// [`KeywordCase::Upper`], the formatter treats it as [`KeywordCase::Preserve`].
    pub uppercase_keywords: bool,
    /// Keyword casing policy.
    pub keyword_case: KeywordCase,
    /// Output line-ending policy.
    pub line_ending: LineEnding,
    /// Layout policy for top-level `SELECT` items.
    pub select_item_layout: SelectItemLayout,
    /// Placement of commas in wrapped comma-separated lists.
    pub comma_style: CommaStyle,
    /// Casing for recognized built-in data-type words (`NUMBER`, `VARCHAR`, …) in type positions.
    pub data_type_case: KeywordCase,
    /// Casing for recognized function names (`count`, `sum`, …).
    pub function_case: KeywordCase,
    /// Casing for unquoted identifiers that are not keywords, types, or function names.
    pub identifier_case: KeywordCase,
    /// Where `AND`/`OR` sit when a boolean expression wraps.
    pub logical_operator_newline: LogicalOperatorNewline,
    /// Pack binary operators without surrounding spaces (`price+(price*tax)`).
    pub dense_operators: bool,
    /// Indent with tab characters (one per level) instead of spaces.
    pub use_tabs: bool,
    /// Place the statement-terminating `;` on its own line.
    pub newline_before_semicolon: bool,
    /// Force exactly this many blank lines between top-level statements. `None` preserves the
    /// author's grouping (at most one blank line).
    pub lines_between_queries: Option<usize>,
    /// Maximum flat length a parenthesized expression may occupy before it must wrap. `None` uses
    /// [`FormatOptions::line_width`].
    pub expression_width: Option<usize>,
    /// Overrides which placeholder spellings the lexer recognizes. `None` uses the dialect's native
    /// forms (see [`ParamTypes`]).
    pub param_types: Option<ParamTypes>,
    /// The SQL dialect to parse and format. Defaults to [`Dialect::Snowflake`].
    pub dialect: Dialect,
}

impl Default for FormatOptions {
    fn default() -> Self {
        FormatOptions {
            line_width: 80,
            indent_width: 2,
            uppercase_keywords: true,
            keyword_case: KeywordCase::Upper,
            line_ending: LineEnding::Auto,
            select_item_layout: SelectItemLayout::Vertical,
            comma_style: CommaStyle::Trailing,
            data_type_case: KeywordCase::Preserve,
            function_case: KeywordCase::Preserve,
            identifier_case: KeywordCase::Preserve,
            logical_operator_newline: LogicalOperatorNewline::Before,
            dense_operators: false,
            use_tabs: false,
            newline_before_semicolon: false,
            lines_between_queries: None,
            expression_width: None,
            param_types: None,
            dialect: Dialect::Snowflake,
        }
    }
}

impl FormatOptions {
    /// Set the target line width (the column the printer tries to keep lines within), returning the
    /// updated options so calls can be chained.
    #[must_use]
    pub fn with_line_width(mut self, line_width: usize) -> Self {
        self.line_width = line_width;
        self
    }

    /// Set the number of spaces per indentation level, returning the updated options so calls can be
    /// chained.
    #[must_use]
    pub fn with_indent_width(mut self, indent_width: usize) -> Self {
        self.indent_width = indent_width;
        self
    }

    /// Choose whether SQL keywords are upper-cased, returning the updated options so calls can be
    /// chained.
    #[must_use]
    pub fn with_uppercase_keywords(mut self, uppercase_keywords: bool) -> Self {
        self.uppercase_keywords = uppercase_keywords;
        self.keyword_case = if uppercase_keywords {
            KeywordCase::Upper
        } else {
            KeywordCase::Preserve
        };
        self
    }

    /// Choose keyword casing, returning the updated options so calls can be chained.
    #[must_use]
    pub fn with_keyword_case(mut self, keyword_case: KeywordCase) -> Self {
        self.keyword_case = keyword_case;
        self.uppercase_keywords = matches!(keyword_case, KeywordCase::Upper);
        self
    }

    /// Choose output line endings, returning the updated options so calls can be chained.
    #[must_use]
    pub fn with_line_ending(mut self, line_ending: LineEnding) -> Self {
        self.line_ending = line_ending;
        self
    }

    /// Choose whether top-level `SELECT` items use width-aware or always-vertical layout.
    #[must_use]
    pub fn with_select_item_layout(mut self, select_item_layout: SelectItemLayout) -> Self {
        self.select_item_layout = select_item_layout;
        self
    }

    /// Choose whether wrapped lists use trailing or leading commas.
    #[must_use]
    pub fn with_comma_style(mut self, comma_style: CommaStyle) -> Self {
        self.comma_style = comma_style;
        self
    }

    /// Choose the casing for built-in data-type words in type positions.
    #[must_use]
    pub fn with_data_type_case(mut self, data_type_case: KeywordCase) -> Self {
        self.data_type_case = data_type_case;
        self
    }

    /// Choose the casing for function names.
    #[must_use]
    pub fn with_function_case(mut self, function_case: KeywordCase) -> Self {
        self.function_case = function_case;
        self
    }

    /// Choose the casing for unquoted identifiers.
    #[must_use]
    pub fn with_identifier_case(mut self, identifier_case: KeywordCase) -> Self {
        self.identifier_case = identifier_case;
        self
    }

    /// Choose where logical operators sit when a boolean expression wraps.
    #[must_use]
    pub fn with_logical_operator_newline(
        mut self,
        logical_operator_newline: LogicalOperatorNewline,
    ) -> Self {
        self.logical_operator_newline = logical_operator_newline;
        self
    }

    /// Choose whether binary operators are packed without surrounding spaces.
    #[must_use]
    pub fn with_dense_operators(mut self, dense_operators: bool) -> Self {
        self.dense_operators = dense_operators;
        self
    }

    /// Choose whether the statement-terminating `;` goes on its own line.
    #[must_use]
    pub fn with_newline_before_semicolon(mut self, newline_before_semicolon: bool) -> Self {
        self.newline_before_semicolon = newline_before_semicolon;
        self
    }

    /// Force a fixed number of blank lines between top-level statements.
    #[must_use]
    pub fn with_lines_between_queries(mut self, lines_between_queries: Option<usize>) -> Self {
        self.lines_between_queries = lines_between_queries;
        self
    }

    /// Bound the flat width of parenthesized expressions before they wrap.
    #[must_use]
    pub fn with_expression_width(mut self, expression_width: Option<usize>) -> Self {
        self.expression_width = expression_width;
        self
    }

    /// Override which placeholder spellings the lexer recognizes.
    #[must_use]
    pub fn with_param_types(mut self, param_types: Option<ParamTypes>) -> Self {
        self.param_types = param_types;
        self
    }

    /// Choose whether indentation uses tab characters.
    #[must_use]
    pub fn with_use_tabs(mut self, use_tabs: bool) -> Self {
        self.use_tabs = use_tabs;
        self
    }

    /// Set the SQL dialect to parse and format, returning the updated options so calls can be
    /// chained.
    #[must_use]
    pub fn with_dialect(mut self, dialect: Dialect) -> Self {
        self.dialect = dialect;
        self
    }

    fn print_options(&self) -> PrintOptions {
        PrintOptions {
            line_width: self.line_width,
            indent_width: self.indent_width,
            use_tabs: self.use_tabs,
        }
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            keyword_case: self.effective_keyword_case(),
            data_type_case: self.data_type_case,
            function_case: self.function_case,
            identifier_case: self.identifier_case,
            logical_operator_newline: self.logical_operator_newline,
            dense_operators: self.dense_operators,
            line_width: self.line_width,
            indent_width: self.indent_width,
            select_item_layout: self.select_item_layout,
            comma_style: self.comma_style,
            use_tabs: self.use_tabs,
            newline_before_semicolon: self.newline_before_semicolon,
            lines_between_queries: self.lines_between_queries,
            expression_width: self.expression_width,
            param_types: self.param_types,
            dialect: self.dialect,
        }
    }

    fn effective_keyword_case(&self) -> KeywordCase {
        if !self.uppercase_keywords && self.keyword_case == KeywordCase::Upper {
            KeywordCase::Preserve
        } else {
            self.keyword_case
        }
    }
}

/// Output plus parse diagnostics from a single formatter pass.
#[derive(Clone, Debug)]
pub struct FormatResult {
    /// The formatted SQL, or the original source when lexing/parsing fails or a protected token
    /// shape requires verbatim preservation.
    pub formatted: String,
    /// Parser diagnostics collected from the same parse used for formatting.
    pub parse_errors: Vec<ParseError>,
}

/// Format Snowflake SQL source text. Never panics; never drops content.
///
/// Phase 3 scope: we only reflow input the lexer and parser fully accept. If lexing or parsing
/// reports any error (i.e. the grammar does not yet model some construct, or a token is
/// unterminated), the source is returned **unchanged** — trivially lossless and idempotent — rather
/// than risking a mangled reflow of a fragmented tree.
pub fn format(source: &str, options: &FormatOptions) -> String {
    format_with_placeholders(source, options, &[])
}

/// Like [`format()`], but with custom placeholder matchers ([`PlaceholderMatcher`]).
pub fn format_with_placeholders(
    source: &str,
    options: &FormatOptions,
    placeholders: Placeholders<'_>,
) -> String {
    format_with_diagnostics_and_placeholders(source, options, placeholders).formatted
}

/// Format SQL, then replace recognized parameter placeholders with `params` in order of
/// appearance (the `params` option). See [`substitute_params`].
pub fn format_with_params(source: &str, options: &FormatOptions, params: &[String]) -> String {
    format_with_params_and_placeholders(source, options, &[], params)
}

/// Like [`format_with_params()`], but with custom placeholder matchers.
pub fn format_with_params_and_placeholders(
    source: &str,
    options: &FormatOptions,
    placeholders: Placeholders<'_>,
    params: &[String],
) -> String {
    substitute_params_with(
        &format_with_placeholders(source, options, placeholders),
        options.dialect,
        options.param_types,
        placeholders,
        params,
    )
}

/// Format SQL and return parse diagnostics from the same lex/parse pass.
pub fn format_with_diagnostics(source: &str, options: &FormatOptions) -> FormatResult {
    format_with_diagnostics_and_placeholders(source, options, &[])
}

/// Like [`format_with_diagnostics()`], but with custom placeholder matchers.
pub fn format_with_diagnostics_and_placeholders(
    source: &str,
    options: &FormatOptions,
    placeholders: Placeholders<'_>,
) -> FormatResult {
    if let Some(mut result) = format_directive_regions(source, options, placeholders) {
        // Region formatting assembles several independently safe documents with verbatim spans.
        // Validate their final concatenation too, because a boundary between regions can still
        // place two punctuation tokens beside each other.
        if !output::preserves_meaningful_token_kinds(
            source,
            &result.formatted,
            options.dialect,
            options.param_types,
            placeholders,
        ) {
            result.formatted = source.to_string();
        }
        return result;
    }
    format_plain_with_diagnostics(source, options, 0, placeholders, true)
}

/// Like [`format_with_diagnostics_and_placeholders()`], also listing the statements and routine
/// bodies that were left as written although they parse.
pub fn format_reporting(
    source: &str,
    options: &FormatOptions,
    placeholders: Placeholders<'_>,
) -> (FormatResult, Vec<Kept>) {
    kept::collect(|| format_with_diagnostics_and_placeholders(source, options, placeholders))
}

/// Format `source[range]` on its own, as part of `source`: nothing is terminated that the whole
/// document would leave open.
fn format_fragment(source: &str, range: Range<usize>, options: &FormatOptions) -> Option<String> {
    if let Some(regions) = directive_regions(source) {
        if regions
            .iter()
            .any(|region| !region.enabled && region.start < range.end && range.start < region.end)
        {
            return None;
        }
    }
    let terminate_last = terminable_from(source, options, &[]) <= range.end;
    let mut options = *options;
    if options.line_ending == LineEnding::Auto && source.contains("\r\n") {
        options.line_ending = LineEnding::Crlf;
    }
    let block = source.get(range)?;
    Some(format_plain_with_diagnostics(block, &options, 0, &[], terminate_last).formatted)
}

/// From which offset on a `;` may be written although the source has none there: where only
/// comments follow. Never, in a Jinja / dbt template.
fn terminable_from(source: &str, options: &FormatOptions, placeholders: Placeholders<'_>) -> usize {
    let lexed = sql_dialect_fmt_lexer::tokenize_with_options(
        source,
        sql_dialect_fmt_lexer::LexOptions::default()
            .with_dialect(options.dialect)
            .with_param_types(options.param_types)
            .with_custom_placeholders(placeholders),
    );
    let mut offset = 0;
    let mut after_code = 0;
    for token in &lexed.tokens {
        if sql::is_template_token(token.kind, token.text) {
            return usize::MAX;
        }
        offset += token.text.len();
        if !token.kind.is_trivia() {
            after_code = offset;
        }
    }
    after_code
}

fn format_plain_with_diagnostics(
    source: &str,
    options: &FormatOptions,
    base_offset: usize,
    placeholders: Placeholders<'_>,
    terminate_last: bool,
) -> FormatResult {
    let ctx = options.ctx();
    let lexed = sql_dialect_fmt_lexer::tokenize_with_options(
        source,
        sql_dialect_fmt_lexer::LexOptions::default()
            .with_dialect(ctx.dialect)
            .with_param_types(ctx.param_types)
            .with_custom_placeholders(placeholders),
    );
    let has_lex_errors = !lexed.errors.is_empty();
    let mut output_guard = OutputGuard::from_lexed(&lexed);
    let has_multiline_trailing_space = lexed.tokens.iter().any(|token| {
        !token.kind.is_trivia() && multiline_token_has_line_trailing_space(token.text)
    });
    let parse = sql_dialect_fmt_parser::parse_lexed(source, ctx.dialect, lexed);
    let mut parse_errors = parse.errors().to_vec();
    if base_offset > 0 {
        adjust_parse_errors(&mut parse_errors, base_offset);
    }
    if has_lex_errors || !parse_errors.is_empty() {
        return FormatResult {
            formatted: source.to_string(),
            parse_errors,
        };
    }
    let root = parse.syntax();
    output_guard.record_text_rewrite_permissions(&root, sql::token_text_may_be_reformatted);
    let mark = kept::mark();
    let doc = sql::lower_source(&root, ctx, terminate_last);
    let printed = if has_multiline_trailing_space {
        print_keeping_values(
            &doc,
            &options.print_options(),
            ctx.dialect,
            ctx.param_types,
            placeholders,
        )
    } else {
        print(&doc, &options.print_options())
    };
    let formatted = output::finalize_candidate(
        &printed,
        source,
        options.line_ending,
        ctx.dialect,
        ctx.param_types,
        placeholders,
    );
    if !output_guard.accepts(&formatted, ctx.dialect, ctx.param_types, placeholders) {
        kept::forget_since(mark);
        kept::report(0..source.len(), kept::REJECTED);
        kept::shift_since(mark, base_offset);
        return FormatResult {
            formatted: source.to_string(),
            parse_errors,
        };
    }
    kept::shift_since(mark, base_offset);
    FormatResult {
        formatted,
        parse_errors,
    }
}

/// [`print`], leaving the spaces at line ends inside quoted values: they are part of the value.
pub(crate) fn print_keeping_values(
    doc: &Doc,
    print_options: &PrintOptions,
    dialect: Dialect,
    param_types: Option<ParamTypes>,
    placeholders: Placeholders<'_>,
) -> String {
    let raw = doc::print_untrimmed(doc, print_options);
    let lexed = sql_dialect_fmt_lexer::tokenize_with_options(
        &raw,
        sql_dialect_fmt_lexer::LexOptions::default()
            .with_dialect(dialect)
            .with_param_types(param_types)
            .with_custom_placeholders(placeholders),
    );
    let mut keep = Vec::new();
    let mut offset = 0;
    for token in &lexed.tokens {
        if !token.kind.is_trivia() {
            keep.extend(
                token
                    .text
                    .match_indices('\n')
                    .map(|(index, _)| offset + index),
            );
        }
        offset += token.text.len();
    }
    doc::finalize(raw, &keep)
}

fn format_directive_regions(
    source: &str,
    options: &FormatOptions,
    placeholders: Placeholders<'_>,
) -> Option<FormatResult> {
    let regions = directive_regions(source)?;
    let mark = kept::mark();
    let result = format_regions(source, options, placeholders, &regions);
    if result.parse_errors.is_empty() {
        return Some(result);
    }
    // A `fmt: off` inside a statement can leave pieces that do not parse on their own. Keep that
    // whole statement instead, and format the others.
    let widened = widen_to_statements(source, options, placeholders, &regions);
    if widened.is_empty() {
        return Some(result);
    }
    kept::forget_since(mark);
    for range in &widened.statements {
        kept::report(range.0..range.1, kept::OFF_INSIDE_STATEMENT);
    }
    Some(format_regions(
        source,
        options,
        placeholders,
        &widened.regions,
    ))
}

fn format_regions(
    source: &str,
    options: &FormatOptions,
    placeholders: Placeholders<'_>,
    regions: &[FormatRegion],
) -> FormatResult {
    let mut formatted = String::new();
    let mut parse_errors = Vec::new();
    let terminable = terminable_from(source, options, placeholders);
    for region in regions {
        let text = &source[region.start..region.end];
        if region.enabled {
            let result = format_plain_with_diagnostics(
                text,
                options,
                region.start,
                placeholders,
                terminable <= region.end,
            );
            // Each region is formatted on its own, which drops the blank lines at its edges; the
            // ones that set a protected block off are the author's.
            let head = &text[..text.len() - text.trim_start().len()];
            let tail = &text[text.trim_end().len()..];
            let (after_block, before_block) = (region.start > 0, region.end < source.len());
            if result.formatted == text {
                formatted.push_str(text);
            } else if text.trim().is_empty() {
                if after_block && before_block && !text.is_empty() {
                    formatted.push('\n');
                }
            } else {
                // A widened protected block can end in the middle of a line.
                if after_block && !formatted.ends_with('\n') {
                    formatted.push('\n');
                }
                if after_block && head.contains('\n') {
                    formatted.push('\n');
                }
                formatted.push_str(&result.formatted);
                if before_block && tail.matches('\n').count() > 1 {
                    formatted.push('\n');
                }
            }
            parse_errors.extend(result.parse_errors);
        } else {
            formatted.push_str(text);
        }
    }
    let index = sql_dialect_fmt_text::LineIndex::new(source);
    for error in &mut parse_errors {
        error.line_column = Some(index.line_column(error.offset));
    }
    let formatted = output::apply_line_ending(&formatted, source, options.line_ending);
    FormatResult {
        formatted,
        parse_errors,
    }
}

#[derive(Clone, Copy)]
struct FormatRegion {
    start: usize,
    end: usize,
    enabled: bool,
}

fn directive_regions(source: &str) -> Option<Vec<FormatRegion>> {
    let mut regions = Vec::new();
    let mut disabled = false;
    let mut region_start = 0usize;
    let mut line_start = 0usize;
    let mut saw_directive = false;

    for line in source.split_inclusive('\n') {
        let line_end = line_start + line.len();
        match format_directive(line) {
            Some(FormatDirective::Off) if !disabled => {
                saw_directive = true;
                if region_start < line_start {
                    regions.push(FormatRegion {
                        start: region_start,
                        end: line_start,
                        enabled: true,
                    });
                }
                disabled = true;
                region_start = line_start;
            }
            Some(FormatDirective::On) if disabled => {
                saw_directive = true;
                regions.push(FormatRegion {
                    start: region_start,
                    end: line_end,
                    enabled: false,
                });
                disabled = false;
                region_start = line_end;
            }
            _ => {}
        }
        line_start = line_end;
    }

    if line_start < source.len() {
        let line = &source[line_start..];
        match format_directive(line) {
            Some(FormatDirective::Off) if !disabled => {
                saw_directive = true;
                if region_start < line_start {
                    regions.push(FormatRegion {
                        start: region_start,
                        end: line_start,
                        enabled: true,
                    });
                }
                disabled = true;
                region_start = line_start;
            }
            Some(FormatDirective::On) if disabled => {
                saw_directive = true;
                regions.push(FormatRegion {
                    start: region_start,
                    end: source.len(),
                    enabled: false,
                });
                disabled = false;
                region_start = source.len();
            }
            _ => {}
        }
    }

    if region_start < source.len() {
        regions.push(FormatRegion {
            start: region_start,
            end: source.len(),
            enabled: !disabled,
        });
    }
    saw_directive.then_some(regions)
}

/// Protected regions moved out to whole statements.
struct Widened {
    regions: Vec<FormatRegion>,
    /// The statements that are kept for that.
    statements: Vec<(usize, usize)>,
}

impl Widened {
    /// Whether no edge fell inside a statement, or the file does not parse.
    fn is_empty(&self) -> bool {
        self.statements.is_empty()
    }
}

/// Move the edges of protected regions that fall inside a statement out to where the statement
/// begins and ends.
fn widen_to_statements(
    source: &str,
    options: &FormatOptions,
    placeholders: Placeholders<'_>,
    regions: &[FormatRegion],
) -> Widened {
    let mut result = Widened {
        regions: Vec::new(),
        statements: Vec::new(),
    };
    let lexed = sql_dialect_fmt_lexer::tokenize_with_options(
        source,
        sql_dialect_fmt_lexer::LexOptions::default()
            .with_dialect(options.dialect)
            .with_param_types(options.param_types)
            .with_custom_placeholders(placeholders),
    );
    if !lexed.errors.is_empty() {
        return result;
    }
    let parse = sql_dialect_fmt_parser::parse_lexed(source, options.dialect, lexed);
    if !parse.errors().is_empty() {
        return result;
    }
    // Each statement, from its first word to its last one or its `;`.
    let statements: Vec<(usize, usize)> = parse
        .syntax()
        .children()
        .filter_map(|statement| {
            let mut words = statement
                .descendants_with_tokens()
                .filter_map(|element| element.into_token())
                .filter(|token| !token.kind().is_trivia());
            let first = words.next()?;
            let last = words.last().unwrap_or_else(|| first.clone());
            let semicolon = std::iter::successors(last.next_token(), |token| token.next_token())
                .find(|token| !token.kind().is_trivia())
                .filter(|token| token.kind() == sql_dialect_fmt_syntax::SyntaxKind::SEMICOLON);
            Some((
                usize::from(first.text_range().start()),
                usize::from(semicolon.unwrap_or(last).text_range().end()),
            ))
        })
        .collect();
    let cut = |edge: usize| {
        statements
            .iter()
            .position(|&(from, to)| from < edge && edge < to)
    };

    let mut protected: Vec<(usize, usize)> = Vec::new();
    for region in regions.iter().filter(|region| !region.enabled) {
        let (mut start, mut end) = (region.start, region.end);
        if let Some(index) = cut(start) {
            // From the start of the line, unless another statement is on it.
            let from = statements[index].0;
            let line = source[..from].rfind('\n').map_or(0, |newline| newline + 1);
            let taken = index
                .checked_sub(1)
                .map_or(0, |before| statements[before].1);
            start = if taken > line { from } else { line };
            result.statements.push(statements[index]);
        }
        if let Some(index) = cut(end) {
            let to = statements[index].1;
            let line = source[to..]
                .find('\n')
                .map_or(source.len(), |newline| to + newline + 1);
            let taken = statements
                .get(index + 1)
                .map_or(source.len(), |&(from, _)| from);
            end = if taken < line { to } else { line };
            result.statements.push(statements[index]);
        }
        match protected.last_mut() {
            Some(previous) if start <= previous.1 => previous.1 = previous.1.max(end),
            _ => protected.push((start, end)),
        }
    }
    result.statements.dedup();
    let mut done = 0;
    for (start, end) in protected {
        if done < start {
            result.regions.push(FormatRegion {
                start: done,
                end: start,
                enabled: true,
            });
        }
        result.regions.push(FormatRegion {
            start,
            end,
            enabled: false,
        });
        done = end;
    }
    if done < source.len() {
        result.regions.push(FormatRegion {
            start: done,
            end: source.len(),
            enabled: true,
        });
    }
    result
}

#[derive(Clone, Copy)]
enum FormatDirective {
    Off,
    On,
}

fn format_directive(line: &str) -> Option<FormatDirective> {
    let trimmed = line.trim_start();
    let body = trimmed.strip_prefix("--")?.trim_start();
    for prefix in ["sql-dialect-fmt:", "snowfmt:", "fmt:"] {
        if let Some(rest) = body.strip_prefix(prefix) {
            let word = rest.split_whitespace().next()?;
            if word.eq_ignore_ascii_case("off") {
                return Some(FormatDirective::Off);
            }
            if word.eq_ignore_ascii_case("on") {
                return Some(FormatDirective::On);
            }
        }
    }
    None
}

/// Whether `comment` would switch formatting off or on if it were on a line of its own.
pub(crate) fn reads_as_directive(comment: &str) -> bool {
    format_directive(comment).is_some()
}

/// The first of `errors` in each statement of `source`: what follows it there is mostly the parser
/// finding its way again, on lines with nothing wrong. `errors` are in the order of `offset`.
pub fn first_error_per_statement<T>(
    source: &str,
    dialect: Dialect,
    errors: impl IntoIterator<Item = T>,
    offset: impl Fn(&T) -> usize,
) -> Vec<T> {
    let mut at = 0;
    let mut ends = Vec::new();
    for token in sql_dialect_fmt_lexer::tokenize_for_dialect(source, dialect).tokens {
        if token.kind == sql_dialect_fmt_syntax::SyntaxKind::SEMICOLON {
            ends.push(at);
        }
        at += token.text.len();
    }
    let mut last = None;
    errors
        .into_iter()
        .filter(|error| {
            let statement = ends.partition_point(|&end| end < offset(error));
            last.replace(statement) != Some(statement)
        })
        .collect()
}

fn adjust_parse_errors(errors: &mut [ParseError], base_offset: usize) {
    for error in errors {
        error.offset += base_offset;
    }
}

pub(crate) fn multiline_token_has_line_trailing_space(text: &str) -> bool {
    text.lines()
        .any(|line| line.ends_with(' ') || line.ends_with('\t'))
}
