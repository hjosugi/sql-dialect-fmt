//! What a format call left as written although it parses, and why, so that a caller can say so
//! instead of looking done.

use std::{cell::RefCell, ops::Range};

/// A part of the source that was left as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// Byte range in the source that was formatted.
    pub range: Range<usize>,
    pub reason: String,
}

thread_local! {
    static LOG: RefCell<Option<Vec<Kept>>> = const { RefCell::new(None) };
}

pub(crate) const ANONYMOUS_PROCEDURE: &str =
    "left as written: a `WITH ... AS PROCEDURE` statement is not laid out yet";
pub(crate) const DIRECTIVE_BESIDE_CODE: &str = "left as written: a `fmt: off` or `fmt: on` comment beside code does nothing there, and formatting could move it onto a line of its own";

/// Run `format`, collecting what it leaves as written.
pub(crate) fn collect<T>(format: impl FnOnce() -> T) -> (T, Vec<Kept>) {
    let outer = LOG.with(|log| log.replace(Some(Vec::new())));
    let result = format();
    let mut kept = LOG.with(|log| log.replace(outer)).unwrap_or_default();
    kept.sort_by_key(|kept| (kept.range.start, kept.range.end));
    (result, kept)
}

pub(crate) fn report(range: Range<usize>, reason: impl Into<String>) {
    LOG.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.push(Kept {
                range,
                reason: reason.into(),
            });
        }
    });
}

/// A position in the log, for [`forget_since`] and [`shift_since`].
pub(crate) fn mark() -> usize {
    LOG.with(|log| log.borrow().as_ref().map_or(0, Vec::len))
}

/// Drop what an abandoned attempt reported.
pub(crate) fn forget_since(mark: usize) {
    LOG.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.truncate(mark);
        }
    });
}

/// Move what was reported about a piece of the source to where the piece starts in it.
pub(crate) fn shift_since(mark: usize, offset: usize) {
    LOG.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            for kept in log.iter_mut().skip(mark) {
                kept.range = kept.range.start + offset..kept.range.end + offset;
            }
        }
    });
}

pub(crate) const COMMENT_HAS_NO_PLACE: &str =
    "left as written: the layout has no place for a comment in this statement";
pub(crate) const OFF_INSIDE_STATEMENT: &str =
    "left as written: a `fmt: off` or `fmt: on` line inside a statement keeps all of it as written";
pub(crate) const REJECTED: &str =
    "left as written: the safety check rejected the formatter's result; please report this SQL";
