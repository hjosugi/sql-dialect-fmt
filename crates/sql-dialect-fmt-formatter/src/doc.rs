//! A small, self-contained pretty-printing engine in the Wadler → Prettier → rome/biome → ruff
//! lineage. The grammar-agnostic core is a `Doc` intermediate representation plus a width-aware
//! [`print()`]er; SQL-specific rules live in the formatter's SQL lowering module and only ever
//! build `Doc`s.
//!
//! The model has three moving parts:
//! * **Builders** ([`text()`], [`concat()`], [`group()`], [`indent()`], [`line()`],
//!   [`soft_line()`], [`hard_line()`], [`space()`], [`join()`]) construct the IR.
//! * **Groups** are the unit of layout choice: a group is printed *flat* (its soft lines become
//!   spaces or nothing) when it fits within the remaining width, otherwise it *breaks* (its soft
//!   lines become newlines + indentation).
//! * A **hard line** forces every group that contains it to break — the classic `breakParent`
//!   propagation — so caller-mandated line breaks are never silently collapsed.
//!
//! See `docs/research/prior-art.md` for the design rationale and references.

use std::borrow::Cow;

use unicode_width::UnicodeWidthStr;

/// The pretty-printer intermediate representation.
///
/// Construct values through the builder functions rather than the variants directly; the shape is
/// public only so tests and future SQL rules can pattern-match if needed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Doc {
    /// Verbatim text. Must not contain newlines — use the line builders for those so width
    /// tracking and indentation stay correct. The display width is folded in at construction time
    /// (via [`text`]) so the fit/break measurement never re-scans the string.
    Text(Cow<'static, str>, usize),
    /// A verbatim slice of source that may contain newlines, reproduced byte-for-byte (modulo
    /// generated trailing spaces and tabs at physical line ends). This is the vehicle for verbatim fallback
    /// regions without smuggling embedded `\n`s through [`Doc::Text`], which would corrupt column
    /// tracking. Each contained newline re-bases the column to the current indentation.
    ///
    /// The cached width is the display width of the slice's last line. Build through
    /// [`source_code_slice`], which folds the width in.
    SourceCodeSlice(Cow<'static, str>, usize),
    /// A `/* */` comment over several lines that had a line to itself. The lines after the first
    /// move with it: those indented like the `/*` was (`indentation`) take the new indentation.
    BlockComment {
        text: Cow<'static, str>,
        indentation: Box<str>,
    },
    /// A line break whose rendering depends on the enclosing group's mode (see [`LineKind`]).
    Line(LineKind),
    /// A sequence of documents laid out one after another.
    Concat(Vec<Doc>),
    /// Try candidate layouts in order and print the first one that fits on the current line; if no
    /// candidate fits, print the last one. This is the small Doc-IR escape hatch used by Prettier /
    /// Biome for constructs with genuinely different layouts rather than just flat-vs-break lines.
    BestFitting(Vec<Doc>),
    /// A layout-choice boundary. Printed flat if it fits, otherwise broken. When `expand` is set
    /// the group always breaks (Prettier's `shouldBreak`) — used for "explode this collection"
    /// decisions like a magic trailing comma. Unlike a hard line, `expand` does **not** propagate
    /// to enclosing groups, so an inner collection can explode while its parent stays flat.
    ///
    /// `must_break` is `expand || has_forced_break(content)`, computed once when the group is built
    /// (see [`group`]). Because groups are constructed bottom-up, each group carries its own
    /// answer and ancestors read it in O(1) instead of re-walking the whole subtree on every
    /// fit/break decision.
    Group {
        content: Box<Doc>,
        expand: bool,
        must_break: bool,
        /// When set, the group stays flat iff its own flat width is at most this many columns
        /// (independent of the current line column). This backs `expression_width`.
        width: Option<usize>,
    },
    /// Picks one of two layouts by the enclosing group's mode: `broken` when that group breaks,
    /// `flat` when it stays flat (Prettier's `ifBreak`). Built through [`if_group_breaks`].
    ///
    /// The broken arm is not consulted when detecting forced breaks, so an `if_group_breaks` whose broken
    /// arm contains a hard line does not force its own group to break.
    IfBreak { broken: Box<Doc>, flat: Box<Doc> },
    /// Increases the indentation level applied to line breaks inside it.
    Indent(Box<Doc>),
    /// Content deferred to just before the next newline (or the document's end). The vehicle for
    /// trailing line comments, which must not have code emitted after them on the same line.
    LineSuffix(Box<Doc>),
    /// A zero-width marker that forces every enclosing group to break, without itself emitting a
    /// newline. Pairs with line suffixes so a trailing `--` comment actually ends its line.
    BreakParent,
    /// A line suffix holding a `--` comment: after it only punctuation may still be written on the
    /// line; any other text starts the next one, so it can never end up behind the comment.
    CommentSuffix(Box<Doc>),
    /// An empty line the source had. Never doubled, and never at the top of the output or of a
    /// bracketed block.
    EmptyLine {
        /// `false`: only where a line is being started; elsewhere it is dropped. `true`: at the
        /// next line break, for the caller that knows one follows.
        at_next_break: bool,
    },
    /// A space unless one (or a line start) is already there.
    SoftSpace,
    /// End the line here if it already holds something (text or a waiting line suffix), so what
    /// follows starts a line of its own. Nothing at the start of a line.
    FreshLine,
}

/// How a [`Doc::Line`] renders, as a function of the enclosing group's mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// Flat: a single space. Broken: a newline + indentation. (Prettier's `line`.)
    Space,
    /// Flat: nothing. Broken: a newline + indentation. (Prettier's `softline`.)
    Soft,
    /// Always a newline + indentation, and forces every enclosing group to break. (`hardline`.)
    Hard,
}

// ---- builders ----

/// Verbatim text (a borrowed `&'static str` or an owned `String`). The display width is measured
/// once here and cached on the node, so the printer's fit/break measurement never re-scans it.
pub fn text(s: impl Into<Cow<'static, str>>) -> Doc {
    let s = s.into();
    let width = text_width(&s);
    Doc::Text(s, width)
}

/// A verbatim slice of source that may span multiple lines. Use this — not [`text`] — for fallback
/// regions that can contain embedded newlines: it re-bases the column at each newline so the slice
/// stays aligned under indentation, and caches its last line's display width for fit decisions.
pub fn source_code_slice(s: impl Into<Cow<'static, str>>) -> Doc {
    let s = s.into();
    let width = last_line_width(&s);
    Doc::SourceCodeSlice(s, width)
}

/// A block comment over several lines (see [`Doc::BlockComment`]).
pub(crate) fn block_comment(text: String, indentation: Box<str>) -> Doc {
    Doc::BlockComment {
        text: Cow::Owned(text),
        indentation,
    }
}

/// Lay out the parts one after another.
pub fn concat(parts: Vec<Doc>) -> Doc {
    Doc::Concat(parts)
}

/// A layout-choice group: flat when it fits on the line, broken otherwise.
pub fn group(inner: Doc) -> Doc {
    let must_break = has_forced_break(&inner);
    Doc::Group {
        content: Box::new(inner),
        expand: false,
        must_break,
        width: None,
    }
}

/// Like [`group`], but the group stays flat iff its **own** flat width is at most `width` columns,
/// regardless of the current column. Backs `expression_width`.
pub fn group_with_width(inner: Doc, width: usize) -> Doc {
    let must_break = has_forced_break(&inner);
    Doc::Group {
        content: Box::new(inner),
        expand: false,
        must_break,
        width: Some(width),
    }
}

/// A group forced to break (its soft lines always become newlines), without forcing enclosing
/// groups to break. The building block for magic-trailing-comma "keep this exploded".
pub fn group_expanded(inner: Doc) -> Doc {
    Doc::Group {
        content: Box::new(inner),
        expand: true,
        must_break: true,
        width: None,
    }
}

/// Indent every line break that occurs inside `inner` by one more level.
pub fn indent(inner: Doc) -> Doc {
    Doc::Indent(Box::new(inner))
}

/// A hard-line-delimited, indented block: `inner` is placed on its own indented line(s), framed by a
/// hard line before and after (Prettier/biome's `block_indent`).
#[doc(hidden)]
pub fn block_indent(inner: Doc) -> Doc {
    concat(vec![indent(concat(vec![hard_line(), inner])), hard_line()])
}

/// Choose `broken` when the enclosing group breaks and `flat` when it stays flat (Prettier's
/// `ifBreak`). Neither arm emits a newline by itself; this only selects which content appears.
#[doc(hidden)]
pub fn if_group_breaks(broken: Doc, flat: Doc) -> Doc {
    Doc::IfBreak {
        broken: Box::new(broken),
        flat: Box::new(flat),
    }
}

/// A space when flat, a newline when broken.
pub fn line() -> Doc {
    Doc::Line(LineKind::Space)
}

/// Nothing when flat, a newline when broken.
pub fn soft_line() -> Doc {
    Doc::Line(LineKind::Soft)
}

/// Always a newline; forces enclosing groups to break.
pub fn hard_line() -> Doc {
    Doc::Line(LineKind::Hard)
}

/// An empty line, if what follows starts a line (see [`Doc::EmptyLine`]).
pub(crate) fn empty_line_if_starting_one() -> Doc {
    Doc::EmptyLine {
        at_next_break: false,
    }
}

/// An empty line after the coming line break (see [`Doc::EmptyLine`]).
pub(crate) fn empty_line_at_next_break() -> Doc {
    Doc::EmptyLine {
        at_next_break: true,
    }
}

/// A literal, non-collapsible space.
pub fn space() -> Doc {
    Doc::Text(Cow::Borrowed(" "), 1)
}

/// The empty document (renders to nothing).
pub fn empty() -> Doc {
    Doc::Concat(Vec::new())
}

/// Defer `inner` to just before the next newline (used for trailing line comments).
pub fn line_suffix(inner: Doc) -> Doc {
    Doc::LineSuffix(Box::new(inner))
}

/// A `--` comment to end the current line with (see [`Doc::CommentSuffix`]).
pub(crate) fn comment_suffix(inner: Doc) -> Doc {
    Doc::CommentSuffix(Box::new(inner))
}

/// A space where there is none yet (see [`Doc::SoftSpace`]).
pub(crate) fn soft_space() -> Doc {
    Doc::SoftSpace
}

/// Start a new line unless already at the start of one (see [`Doc::FreshLine`]).
pub(crate) fn fresh_line() -> Doc {
    Doc::FreshLine
}

/// Force enclosing groups to break without emitting a newline here.
pub fn break_parent() -> Doc {
    Doc::BreakParent
}

/// Interleave `sep` between `items` (no separator before the first or after the last).
pub fn join(sep: Doc, items: Vec<Doc>) -> Doc {
    let mut parts = Vec::with_capacity(items.len().saturating_mul(2));
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            parts.push(sep.clone());
        }
        parts.push(item);
    }
    Doc::Concat(parts)
}

/// Try the candidate documents in order, printing the first that fits in the remaining width and
/// falling back to the last candidate when none fit. Empty candidates render as empty.
#[doc(hidden)]
pub fn best_fitting(candidates: Vec<Doc>) -> Doc {
    Doc::BestFitting(candidates)
}

// ---- write-style composition layer ----

/// A growable sink of [`Doc`] elements, the target of the [`doc_write!`] macro and of [`Format`]
/// implementors.
#[doc(hidden)]
#[derive(Default)]
pub struct DocBuffer {
    parts: Vec<Doc>,
}

impl DocBuffer {
    /// A new, empty buffer.
    pub fn new() -> Self {
        DocBuffer { parts: Vec::new() }
    }

    /// Append one already-built [`Doc`] element in order.
    pub fn write_element(&mut self, doc: Doc) {
        self.parts.push(doc);
    }

    /// Append a value by letting it format itself into this buffer.
    pub fn write_fmt_value<T: Format + ?Sized>(&mut self, value: &T) {
        value.fmt(self);
    }

    /// Append a value formatted by an external [`FormatRule`].
    pub fn write_with_rule<T: ?Sized, R: FormatRule<T>>(&mut self, rule: &R, item: &T) {
        rule.fmt(item, self);
    }

    /// Consume the buffer, returning the assembled document.
    pub fn finish(mut self) -> Doc {
        if self.parts.len() == 1 {
            self.parts.pop().expect("len checked == 1")
        } else {
            Doc::Concat(self.parts)
        }
    }
}

/// A value that knows how to render itself into a [`DocBuffer`].
#[doc(hidden)]
pub trait Format {
    /// Push this value's document representation onto `buffer`, in source order.
    fn fmt(&self, buffer: &mut DocBuffer);
}

/// Formatting logic for a `T` kept outside `T`, matching the biome/ruff rule pattern.
#[doc(hidden)]
pub trait FormatRule<T: ?Sized> {
    /// Push `item`'s document representation onto `buffer`.
    fn fmt(&self, item: &T, buffer: &mut DocBuffer);
}

impl Format for Doc {
    fn fmt(&self, buffer: &mut DocBuffer) {
        buffer.write_element(self.clone());
    }
}

impl<T: Format + ?Sized> Format for &T {
    fn fmt(&self, buffer: &mut DocBuffer) {
        (**self).fmt(buffer);
    }
}

/// Run a single [`Format`] value to completion, returning its assembled [`Doc`].
#[doc(hidden)]
pub fn format_value<T: Format + ?Sized>(value: &T) -> Doc {
    let mut buffer = DocBuffer::new();
    buffer.write_fmt_value(value);
    buffer.finish()
}

/// Push a comma-bracketed list of [`Format`] elements into a [`DocBuffer`], in order.
#[doc(hidden)]
#[macro_export]
macro_rules! doc_write {
    ($buffer:expr, [ $( $element:expr ),* $(,)? ]) => {{
        $( $buffer.write_fmt_value(&$element); )*
    }};
}

#[doc(inline)]
pub use crate::doc_write;

// ---- printing ----

/// Knobs for the printer. Opinionated by design: a target width, an indent step, and whether that
/// step is written with tabs.
#[derive(Clone, Copy, Debug)]
pub struct PrintOptions {
    /// The column the printer tries to keep lines within.
    pub line_width: usize,
    /// Number of columns added per indentation level (one tab's width when [`Self::use_tabs`]).
    pub indent_width: usize,
    /// Indent with `\t` characters (one per level) instead of `indent_width` spaces.
    pub use_tabs: bool,
}

impl Default for PrintOptions {
    fn default() -> Self {
        PrintOptions {
            line_width: 80,
            indent_width: 2,
            use_tabs: false,
        }
    }
}

/// Push `indent` columns of indentation, as tabs (one per `indent_width` columns) when `use_tabs`.
fn push_indent(out: &mut String, indent: usize, opts: &PrintOptions) {
    if opts.use_tabs && opts.indent_width > 0 {
        let levels = indent / opts.indent_width;
        for _ in 0..levels {
            out.push('\t');
        }
        // A partial level (from source-slice continuation) stays as spaces.
        for _ in 0..(indent % opts.indent_width) {
            out.push(' ');
        }
    } else {
        for _ in 0..indent {
            out.push(' ');
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Flat,
    Break,
}

static NEWLINE: Doc = Doc::Line(LineKind::Hard);

#[derive(Clone, Copy)]
struct Cmd<'a> {
    indent: usize,
    mode: Mode,
    doc: &'a Doc,
}

/// Display width of a string in terminal columns. CJK text, combining marks, and emoji sequences
/// are measured by their rendered column width rather than by scalar count. This only feeds the
/// fit/break decision, so refining it never changes which tokens are emitted.
///
/// Pure ASCII — the overwhelmingly common case in SQL — has width equal to its byte length, so we
/// short-circuit on it and only decode/classify code points when a non-ASCII byte is present.
fn text_width(s: &str) -> usize {
    if s.is_ascii() {
        return s.len();
    }
    UnicodeWidthStr::width(s)
}

/// Display width of the last line of a possibly multi-line slice: everything after the final
/// newline, or the whole string when it has none.
fn last_line_width(s: &str) -> usize {
    match s.rfind('\n') {
        Some(nl) => text_width(&s[nl + 1..]),
        None => text_width(s),
    }
}

/// Does `doc` contain a hard line anywhere within (propagating through nested groups, exactly like
/// Prettier's `breakParent`)? Such a document can never be printed flat.
///
/// Nested groups are consulted via their cached `must_break` flag rather than re-walked. Because
/// the builders compute this bottom-up (a group's flag is set when it is constructed, by which time
/// its children already carry theirs), the whole tree is classified in O(nodes) overall.
fn has_forced_break(doc: &Doc) -> bool {
    match doc {
        Doc::Line(LineKind::Hard) | Doc::BreakParent => true,
        Doc::SoftSpace | Doc::FreshLine | Doc::EmptyLine { .. } => false,
        Doc::Line(_) | Doc::Text(..) | Doc::SourceCodeSlice(..) | Doc::BlockComment { .. } => false,
        // A line suffix's own content is deferred and must not force the current line to break.
        Doc::LineSuffix(_) | Doc::CommentSuffix(_) => false,
        // `if_group_breaks` resolves against its group's mode. Letting its broken arm force that
        // group to break would be circular; the flat arm is what can force flat layout impossible.
        Doc::IfBreak { flat, .. } => has_forced_break(flat),
        Doc::Concat(parts) => parts.iter().any(has_forced_break),
        Doc::BestFitting(candidates) => {
            !candidates.is_empty() && candidates.iter().all(has_forced_break)
        }
        Doc::Indent(inner) => has_forced_break(inner),
        // An exploded group propagates to ancestors: a multiline collection can't sit inline, so
        // every group containing it must break too (cf. Black's magic trailing comma). The answer
        // was precomputed when the group was built.
        Doc::Group { must_break, .. } => *must_break,
    }
}

/// Would `next`, followed by the not-yet-processed `rest` of the print stack, fit on the current
/// line within `remaining` columns? Everything is measured as if flat until the first newline that
/// is actually taken (a hard line, or a soft line in an already-broken group).
/// The width `doc` occupies when rendered flat (all soft lines collapsed). Cached per-node widths
/// make this a cheap tree sum; it backs a width-bounded group's flat/break decision.
pub(crate) fn flat_width(doc: &Doc) -> usize {
    match doc {
        Doc::Text(_, width) | Doc::SourceCodeSlice(_, width) => *width,
        Doc::BlockComment { text, .. } => text_width(text),
        Doc::Concat(parts) => parts.iter().map(flat_width).sum(),
        Doc::Indent(inner) | Doc::Group { content: inner, .. } => flat_width(inner),
        Doc::LineSuffix(_)
        | Doc::CommentSuffix(_)
        | Doc::BreakParent
        | Doc::FreshLine
        | Doc::EmptyLine { .. } => 0,
        Doc::SoftSpace => 1,
        Doc::Line(LineKind::Space) => 1,
        Doc::Line(_) => 0,
        Doc::IfBreak { flat, .. } => flat_width(flat),
        Doc::BestFitting(candidates) => candidates.first().map_or(0, flat_width),
    }
}

fn fits(mut remaining: isize, rest: &[Cmd], next: Cmd, opts: &PrintOptions) -> bool {
    if remaining < 0 {
        return false;
    }
    let mut stack: Vec<Cmd> = vec![next];
    let mut rest_idx = rest.len();
    loop {
        let cmd = match stack.pop() {
            Some(cmd) => cmd,
            None => {
                if rest_idx == 0 {
                    return true;
                }
                rest_idx -= 1;
                rest[rest_idx]
            }
        };
        match cmd.doc {
            Doc::Text(_, width) => {
                remaining -= *width as isize;
                if remaining < 0 {
                    return false;
                }
            }
            Doc::BlockComment { text, .. } => {
                remaining -= text_width(text) as isize;
                if remaining < 0 {
                    return false;
                }
            }
            Doc::SourceCodeSlice(s, _) => {
                let mut pieces = s.split('\n');
                let first = pieces.next().unwrap_or_default();
                remaining -= text_width(first) as isize;
                if remaining < 0 {
                    return false;
                }
                for piece in pieces {
                    remaining =
                        opts.line_width as isize - cmd.indent as isize - text_width(piece) as isize;
                    if remaining < 0 {
                        return false;
                    }
                }
            }
            Doc::IfBreak { broken, flat } => {
                let chosen = if cmd.mode == Mode::Break {
                    broken
                } else {
                    flat
                };
                stack.push(Cmd { doc: chosen, ..cmd });
            }
            Doc::Concat(parts) => {
                for part in parts.iter().rev() {
                    stack.push(Cmd { doc: part, ..cmd });
                }
            }
            Doc::BestFitting(candidates) => {
                if let Some(candidate) = candidates.first() {
                    stack.push(Cmd {
                        doc: candidate,
                        ..cmd
                    });
                }
            }
            Doc::Indent(inner) => stack.push(Cmd {
                indent: cmd.indent + opts.indent_width,
                doc: inner,
                mode: cmd.mode,
            }),
            Doc::Group {
                content,
                must_break,
                ..
            } => {
                // A later group may still break on its own, so what follows is measured only up
                // to its first line break.
                let mode = if *must_break { Mode::Break } else { cmd.mode };
                stack.push(Cmd {
                    indent: cmd.indent,
                    mode,
                    doc: content,
                });
            }
            // A line suffix is deferred to the next newline; it does not consume current width.
            // A break parent is a zero-width marker. Neither affects whether the line fits.
            Doc::LineSuffix(_)
            | Doc::CommentSuffix(_)
            | Doc::BreakParent
            | Doc::FreshLine
            | Doc::EmptyLine { .. } => {}
            Doc::SoftSpace => {
                remaining -= 1;
                if remaining < 0 {
                    return false;
                }
            }
            Doc::Line(kind) => match cmd.mode {
                // A newline is taken here, so everything up to it fit.
                Mode::Break => return true,
                Mode::Flat => match kind {
                    LineKind::Hard => return true,
                    LineKind::Soft => {}
                    LineKind::Space => {
                        remaining -= 1;
                        if remaining < 0 {
                            return false;
                        }
                    }
                },
            },
        }
    }
}

/// Render `doc` to a string. Generated trailing spaces and tabs are trimmed from every line and
/// the result ends with exactly one newline (or is empty), so the output is stable under
/// re-formatting. Other Unicode whitespace and control characters can be meaningful inside an
/// opaque source token and are therefore preserved.
pub fn print(doc: &Doc, opts: &PrintOptions) -> String {
    finalize(print_untrimmed(doc, opts), &[])
}

/// [`print`] before the line ends are trimmed: see [`finalize`].
pub(crate) fn print_untrimmed(doc: &Doc, opts: &PrintOptions) -> String {
    let mut out = String::new();
    let mut col = 0usize;
    let mut cmds: Vec<Cmd> = vec![Cmd {
        indent: 0,
        mode: Mode::Break,
        doc,
    }];
    // Content deferred by `LineSuffix`, flushed in order just before the next newline (or at EOF).
    let mut line_suffixes: Vec<Cmd> = Vec::new();
    let mut comment_waiting = false;
    let mut empty_line_pending = false;

    loop {
        let cmd = match cmds.pop() {
            Some(cmd) => cmd,
            None if !line_suffixes.is_empty() => {
                // Flush remaining suffixes at the document's end (no trailing newline followed).
                comment_waiting = false;
                while let Some(suffix) = line_suffixes.pop() {
                    cmds.push(suffix);
                }
                continue;
            }
            None => break,
        };
        if let Doc::Text(s, _) | Doc::SourceCodeSlice(s, _) = cmd.doc {
            if comment_waiting && !s.trim().is_empty() && !s.starts_with([',', ';', ')', ']', '}'])
            {
                cmds.push(cmd);
                cmds.push(Cmd {
                    doc: &NEWLINE,
                    mode: Mode::Break,
                    ..cmd
                });
                continue;
            }
        }
        match cmd.doc {
            Doc::Text(s, width) => {
                out.push_str(s);
                col += *width;
            }
            Doc::BlockComment { text, indentation } => {
                let line_start = out.rfind('\n').map_or(0, |index| index + 1);
                let moved = Some(out[line_start..].to_string()).filter(|new| new.trim().is_empty());
                for (index, piece) in text.split('\n').enumerate() {
                    if index == 0 {
                        out.push_str(piece);
                        continue;
                    }
                    out.push('\n');
                    match (&moved, piece.strip_prefix(&**indentation)) {
                        (Some(new), Some(rest)) => {
                            out.push_str(new);
                            out.push_str(rest);
                        }
                        _ => out.push_str(piece),
                    }
                }
                let line_start = out.rfind('\n').map_or(0, |index| index + 1);
                col = text_width(&out[line_start..]);
            }
            Doc::SourceCodeSlice(s, width) => {
                let mut first = true;
                for piece in s.split('\n') {
                    if !first {
                        out.push('\n');
                        push_indent(&mut out, cmd.indent, opts);
                    }
                    out.push_str(piece);
                    first = false;
                }
                col = if s.contains('\n') {
                    cmd.indent + *width
                } else {
                    col + *width
                };
            }
            Doc::IfBreak { broken, flat } => {
                let chosen = if cmd.mode == Mode::Break {
                    broken
                } else {
                    flat
                };
                cmds.push(Cmd { doc: chosen, ..cmd });
            }
            Doc::Concat(parts) => {
                for part in parts.iter().rev() {
                    cmds.push(Cmd { doc: part, ..cmd });
                }
            }
            Doc::BestFitting(candidates) => {
                if candidates.is_empty() {
                    continue;
                }
                let mut chosen = candidates.last().expect("non-empty candidates");
                for candidate in candidates {
                    if fits(
                        opts.line_width as isize - col as isize,
                        &cmds,
                        Cmd {
                            indent: cmd.indent,
                            mode: cmd.mode,
                            doc: candidate,
                        },
                        opts,
                    ) {
                        chosen = candidate;
                        break;
                    }
                }
                cmds.push(Cmd { doc: chosen, ..cmd });
            }
            Doc::EmptyLine { at_next_break } => {
                if *at_next_break {
                    empty_line_pending = true;
                } else {
                    let line_start = out.rfind('\n').map_or(0, |index| index + 1);
                    if line_suffixes.is_empty()
                        && out[line_start..].trim().is_empty()
                        && takes_an_empty_line(&out[..line_start])
                    {
                        out.insert(line_start, '\n');
                    }
                }
            }
            Doc::LineSuffix(inner) => line_suffixes.push(Cmd { doc: inner, ..cmd }),
            Doc::BreakParent => {}
            Doc::CommentSuffix(inner) => {
                // One `--` comment ends a line: the next one goes on a line of its own.
                if comment_waiting {
                    cmds.push(cmd);
                    cmds.push(Cmd {
                        doc: &NEWLINE,
                        mode: Mode::Break,
                        ..cmd
                    });
                    continue;
                }
                line_suffixes.push(Cmd { doc: inner, ..cmd });
                comment_waiting = true;
            }
            Doc::SoftSpace => {
                if !out.is_empty() && !out.ends_with([' ', '\t', '\n']) {
                    out.push(' ');
                    col += 1;
                }
            }
            Doc::FreshLine => {
                let written = out
                    .rsplit('\n')
                    .next()
                    .is_some_and(|line| !line.trim().is_empty());
                if written || !line_suffixes.is_empty() {
                    while out.ends_with(' ') {
                        out.pop();
                    }
                    cmds.push(Cmd {
                        doc: &NEWLINE,
                        mode: Mode::Break,
                        ..cmd
                    });
                } else if let Some(newline) = out.rfind('\n') {
                    // Already on a new line: indent it as this doc is, not as what ended the
                    // line before was.
                    out.truncate(newline + 1);
                    push_indent(&mut out, cmd.indent, opts);
                    col = cmd.indent;
                }
            }
            Doc::Indent(inner) => cmds.push(Cmd {
                indent: cmd.indent + opts.indent_width,
                doc: inner,
                mode: cmd.mode,
            }),
            Doc::Group {
                content,
                must_break,
                width,
                ..
            } => {
                let breaks = *must_break
                    || width.is_some_and(|width| flat_width(content) > width)
                    || (width.is_none()
                        && !fits(
                            opts.line_width as isize - col as isize,
                            &cmds,
                            Cmd {
                                indent: cmd.indent,
                                mode: Mode::Flat,
                                doc: content,
                            },
                            opts,
                        ));
                let mode = if breaks { Mode::Break } else { Mode::Flat };
                cmds.push(Cmd {
                    indent: cmd.indent,
                    mode,
                    doc: content,
                });
            }
            Doc::Line(kind) => {
                let newline = match cmd.mode {
                    Mode::Break => true,
                    Mode::Flat => match kind {
                        LineKind::Hard => true,
                        LineKind::Space => {
                            out.push(' ');
                            col += 1;
                            false
                        }
                        LineKind::Soft => false,
                    },
                };
                if newline {
                    // Before breaking, emit any deferred line suffixes on this line, then
                    // reprocess the newline with an empty buffer.
                    if !line_suffixes.is_empty() {
                        cmds.push(cmd);
                        comment_waiting = false;
                        while let Some(suffix) = line_suffixes.pop() {
                            cmds.push(suffix);
                        }
                        continue;
                    }
                    out.push('\n');
                    if std::mem::take(&mut empty_line_pending) && takes_an_empty_line(&out) {
                        out.push('\n');
                    }
                    push_indent(&mut out, cmd.indent, opts);
                    col = cmd.indent;
                    comment_waiting = false;
                }
            }
        }
    }

    out
}

/// Whether an empty line may follow `written`, which ends with a newline: after a line with
/// something on it that does not open a bracket.
fn takes_an_empty_line(written: &str) -> bool {
    written
        .strip_suffix('\n')
        .map(|lines| lines.rsplit('\n').next().unwrap_or(lines).trim_end())
        .is_some_and(|line| !line.is_empty() && !line.ends_with(['(', '[', '{']))
}

/// Trim trailing spaces and tabs from each line, drop leading/trailing blank lines, and ensure a
/// single trailing newline. Restricting the trim set is essential for byte-preserving source
/// slices: `str::trim_end` would also delete vertical tabs, form feeds, and other characters that
/// may occur inside a quoted SQL token.
///
/// Single streaming pass: each line is right-trimmed; leading blank lines are skipped, and
/// interior blank lines are buffered as `pending_blanks` so any run of them that turns out to be
/// trailing is dropped rather than emitted. Equivalent to the former collect-join-trim, without
/// the temporary `Vec<&str>` or the intermediate joined `String`.
///
/// `keep` lists, in order, the offsets of the `\n`s that are inside a quoted value: the spaces before
/// those are part of the value.
pub(crate) fn finalize(raw: String, keep: &[usize]) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut started = false;
    let mut pending_blanks = 0usize;
    let mut offset = 0;
    for segment in raw.split_inclusive('\n') {
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        let newline = offset + line.len();
        offset += segment.len();
        // `\r` too: a doubled one would otherwise shrink on every run.
        let line = if keep.binary_search(&newline).is_ok() {
            line.strip_suffix('\r').unwrap_or(line)
        } else {
            line.trim_end_matches([' ', '\t', '\r'])
        };
        if line.is_empty() {
            if started {
                pending_blanks += 1;
            }
            // leading blank lines are dropped entirely
            continue;
        }
        if started {
            // one separator for the previous content line, plus any buffered interior blanks
            out.push('\n');
            for _ in 0..pending_blanks {
                out.push('\n');
            }
        }
        pending_blanks = 0;
        out.push_str(line);
        started = true;
    }
    if started {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    fn finalize_all(raw: String) -> String {
        super::finalize(raw, &[])
    }

    use super::*;

    fn p(doc: &Doc, width: usize) -> String {
        print(
            doc,
            &PrintOptions {
                line_width: width,
                indent_width: 4,
                use_tabs: false,
            },
        )
    }

    #[test]
    fn text_and_concat() {
        let doc = concat(vec![text("a"), space(), text("b")]);
        assert_eq!(p(&doc, 80), "a b\n");
    }

    #[test]
    fn cjk_text_is_measured_double_width() {
        assert_eq!(text_width("abc"), 3);
        assert_eq!(text_width("長芋"), 4); // two wide chars
        assert_eq!(text_width("a長"), 3); // mixed
                                          // Flat width is 長(2) + space(1) + 芋(2) = 5: fits at 5, breaks at 4.
        let doc = group(concat(vec![text("長"), line(), text("芋")]));
        assert_eq!(p(&doc, 4), "長\n芋\n");
        assert_eq!(p(&doc, 5), "長 芋\n");
    }

    #[test]
    fn non_ascii_width_uses_unicode_sequence_width() {
        assert_eq!(text_width("e\u{301}"), 1); // e + combining acute accent
        assert_eq!(text_width("👩\u{200d}💻"), 2); // woman technologist ZWJ sequence

        // Flat width is é(1) + space(1) + 👩‍💻(2) = 4: fits at 4, breaks at 3.
        let doc = group(concat(vec![text("e\u{301}"), line(), text("👩\u{200d}💻")]));
        assert_eq!(p(&doc, 3), "e\u{301}\n👩\u{200d}💻\n");
        assert_eq!(p(&doc, 4), "e\u{301} 👩\u{200d}💻\n");
    }

    #[test]
    fn group_stays_flat_when_it_fits() {
        let doc = group(concat(vec![text("a"), line(), text("b")]));
        assert_eq!(p(&doc, 80), "a b\n");
    }

    #[test]
    fn group_breaks_when_too_wide() {
        let doc = group(concat(vec![
            text("aaaa"),
            indent(concat(vec![line(), text("bbbb")])),
        ]));
        assert_eq!(p(&doc, 5), "aaaa\n    bbbb\n");
    }

    #[test]
    fn hard_line_forces_enclosing_group_to_break() {
        let doc = group(concat(vec![text("a"), hard_line(), text("b")]));
        assert_eq!(p(&doc, 80), "a\nb\n");
    }

    #[test]
    fn soft_line_is_nothing_when_flat() {
        let doc = group(concat(vec![text("a"), soft_line(), text("b")]));
        assert_eq!(p(&doc, 80), "ab\n");
    }

    #[test]
    fn join_interleaves_separator() {
        let doc = join(text(", "), vec![text("a"), text("b"), text("c")]);
        assert_eq!(p(&doc, 80), "a, b, c\n");
    }

    #[test]
    fn best_fitting_picks_first_candidate_that_fits() {
        let doc = best_fitting(vec![
            text("short"),
            concat(vec![text("fallback"), hard_line(), text("layout")]),
        ]);
        assert_eq!(p(&doc, 10), "short\n");
    }

    #[test]
    fn best_fitting_falls_back_to_last_candidate() {
        let doc = best_fitting(vec![
            text("too-wide"),
            concat(vec![text("fallback"), hard_line(), text("layout")]),
        ]);
        assert_eq!(p(&doc, 4), "fallback\nlayout\n");
    }

    #[test]
    fn nested_indent_accumulates() {
        let doc = concat(vec![
            text("a"),
            indent(concat(vec![
                hard_line(),
                text("b"),
                indent(concat(vec![hard_line(), text("c")])),
            ])),
        ]);
        assert_eq!(p(&doc, 80), "a\n    b\n        c\n");
    }

    #[test]
    fn expanded_group_breaks_even_when_it_fits() {
        let doc = group_expanded(concat(vec![
            text("("),
            indent(concat(vec![soft_line(), text("a")])),
            soft_line(),
            text(")"),
        ]));
        assert_eq!(p(&doc, 80), "(\n    a\n)\n");
    }

    #[test]
    fn expanded_inner_group_forces_outer_to_break() {
        // An exploded inner collection can't sit inline, so the outer group breaks too: the soft
        // line before the inner group becomes a newline.
        let inner = group_expanded(concat(vec![
            text("("),
            indent(concat(vec![soft_line(), text("x")])),
            soft_line(),
            text(")"),
        ]));
        let outer = group(concat(vec![text("a"), line(), inner]));
        assert_eq!(p(&outer, 80), "a\n(\n    x\n)\n");
    }

    #[test]
    fn line_suffix_defers_content_to_the_end_of_the_line() {
        // The suffix is emitted before the hard line, even though it appears first in the concat.
        let doc = concat(vec![
            line_suffix(text(" -- note")),
            text("code"),
            hard_line(),
            text("next"),
        ]);
        assert_eq!(p(&doc, 80), "code -- note\nnext\n");
    }

    #[test]
    fn line_suffix_flushes_at_end_of_document() {
        let doc = concat(vec![line_suffix(text(" -- note")), text("code")]);
        assert_eq!(p(&doc, 80), "code -- note\n");
    }

    #[test]
    fn break_parent_forces_its_group_to_break() {
        let doc = group(concat(vec![
            text("a"),
            break_parent(),
            indent(concat(vec![line(), text("b")])),
        ]));
        assert_eq!(p(&doc, 80), "a\n    b\n");
    }

    #[test]
    fn empty_document_prints_nothing() {
        assert_eq!(p(&empty(), 80), "");
    }

    #[test]
    fn trailing_whitespace_is_trimmed() {
        // A broken group whose indented line is immediately followed by a hard line must not leave
        // spaces dangling on the blank line.
        let doc = concat(vec![text("a"), indent(hard_line()), hard_line(), text("b")]);
        assert_eq!(p(&doc, 80), "a\n\nb\n");
    }

    #[test]
    fn text_caches_its_display_width() {
        // The width folded in by `text` must equal a fresh measurement, for both ASCII (fast path)
        // and wide CJK input — this is what the fit/break decision now reads instead of re-scanning.
        for s in ["select", "a, b, c", "長芋", "a長b", ""] {
            match text(s) {
                Doc::Text(stored, width) => {
                    assert_eq!(stored, s);
                    assert_eq!(width, text_width(s));
                }
                other => panic!("text() should build a Text node, got {other:?}"),
            }
        }
        // The ASCII fast path agrees with the Unicode width implementation.
        assert_eq!(
            text_width("SELECT a, b"),
            UnicodeWidthStr::width("SELECT a, b")
        );
    }

    #[test]
    fn group_precomputes_its_forced_break() {
        // A plain group over flat content stays optional; a group wrapping a hard line is marked
        // must-break at construction, which is what the printer reads in O(1).
        match group(concat(vec![text("a"), line(), text("b")])) {
            Doc::Group { must_break, .. } => assert!(!must_break),
            other => panic!("expected a group, got {other:?}"),
        }
        match group(concat(vec![text("a"), hard_line(), text("b")])) {
            Doc::Group { must_break, .. } => assert!(must_break),
            other => panic!("expected a group, got {other:?}"),
        }
        // group_expanded is always must-break.
        match group_expanded(text("x")) {
            Doc::Group { must_break, .. } => assert!(must_break),
            other => panic!("expected a group, got {other:?}"),
        }
    }

    #[test]
    fn finalize_drops_leading_and_trailing_blank_lines_but_keeps_interior() {
        // Leading and trailing blank lines vanish; an interior blank-line run is preserved; every
        // line has generated spaces and tabs right-trimmed.
        let raw = String::from("\n  \na  \n\n\nb \n\n  \n");
        assert_eq!(finalize(raw, &[]), "a\n\n\nb\n");
        assert_eq!(finalize_all(String::new()), "");
        assert_eq!(finalize_all(String::from("   \n  ")), "");
        assert_eq!(finalize_all(String::from("only")), "only\n");
    }

    #[test]
    fn finalize_preserves_non_space_control_characters_in_source_slices() {
        assert_eq!(
            finalize_all(String::from("quoted\u{b}\nform-feed\u{c}\n")),
            "quoted\u{b}\nform-feed\u{c}\n"
        );
    }

    #[test]
    fn source_code_slice_single_line_behaves_like_text() {
        let doc = concat(vec![text("a "), source_code_slice("b = c"), text(" d")]);
        assert_eq!(p(&doc, 80), "a b = c d\n");
    }

    #[test]
    fn source_code_slice_caches_its_last_line_width() {
        match source_code_slice("alpha\nbeta\nlong-tail") {
            Doc::SourceCodeSlice(s, width) => {
                assert_eq!(s, "alpha\nbeta\nlong-tail");
                assert_eq!(width, "long-tail".len());
            }
            other => panic!("expected a source slice, got {other:?}"),
        }
        match source_code_slice("x\n") {
            Doc::SourceCodeSlice(_, width) => assert_eq!(width, 0),
            other => panic!("expected a source slice, got {other:?}"),
        }
    }

    #[test]
    fn source_code_slice_reindents_continuation_lines_under_indent() {
        let doc = concat(vec![
            text("header"),
            indent(concat(vec![hard_line(), source_code_slice("v1\nv2\nv3")])),
            hard_line(),
            text("footer"),
        ]);
        assert_eq!(p(&doc, 80), "header\n    v1\n    v2\n    v3\nfooter\n");
    }

    #[test]
    fn source_code_slice_tail_width_participates_in_fits() {
        let doc = group(concat(vec![
            source_code_slice("aa\nbbbb"),
            line(),
            text("c"),
        ]));
        assert_eq!(p(&doc, 6), "aa\nbbbb c\n");
        assert_eq!(p(&doc, 5), "aa\nbbbb\nc\n");
    }

    #[test]
    fn if_group_breaks_selects_layout_by_group_mode() {
        let doc = group(concat(vec![
            text("a"),
            if_group_breaks(text(","), empty()),
            line(),
            text("b"),
        ]));
        assert_eq!(p(&doc, 80), "a b\n");
        assert_eq!(p(&doc, 1), "a,\nb\n");
    }

    #[test]
    fn if_group_breaks_flat_arm_forced_break_propagates_but_broken_arm_does_not() {
        assert!(has_forced_break(&if_group_breaks(empty(), hard_line())));
        assert!(!has_forced_break(&if_group_breaks(hard_line(), empty())));
    }

    #[test]
    fn block_indent_frames_content_on_its_own_indented_line() {
        let doc = concat(vec![text("{"), block_indent(text("body")), text("}")]);
        assert_eq!(p(&doc, 80), "{\n    body\n}\n");
    }

    #[test]
    fn doc_write_composes_format_values_in_order() {
        let mut f = DocBuffer::new();
        doc_write!(f, [text("a"), text(" = "), text("b")]);
        assert_eq!(p(&group(f.finish()), 80), "a = b\n");
    }

    #[test]
    fn format_rule_decouples_layout_from_data() {
        struct AssignRule;
        impl FormatRule<str> for AssignRule {
            fn fmt(&self, item: &str, buffer: &mut DocBuffer) {
                doc_write!(
                    buffer,
                    [text("x => \""), text(item.to_string()), text("\"")]
                );
            }
        }

        let mut f = DocBuffer::new();
        f.write_with_rule(&AssignRule, "v");
        assert_eq!(p(&f.finish(), 80), "x => \"v\"\n");
    }

    #[test]
    fn width_bounded_group_uses_its_own_width_not_the_column() {
        // A group at column 0 whose flat width (7) exceeds its cap (3) breaks...
        let wide = group_with_width(concat(vec![text("abc"), line(), text("def")]), 3);
        assert_eq!(print(&wide, &PrintOptions::default()), "abc\ndef\n");
        // ...while one within the cap stays flat regardless of the line width.
        let narrow = group_with_width(concat(vec![text("ab"), line(), text("cd")]), 10);
        assert_eq!(print(&narrow, &PrintOptions::default()), "ab cd\n");
    }
}
