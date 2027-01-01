//! Raw WebAssembly bindings for the bundled VS Code formatter.
//!
//! This crate deliberately avoids `wasm-bindgen` so the VS Code extension can load a single local
//! `.wasm` file without generated JavaScript glue. JavaScript owns input buffers allocated through
//! `sql_dialect_fmt_alloc`; this module owns the last formatted result until the next call or
//! `sql_dialect_fmt_clear_result`.

use std::{cell::RefCell, mem, ops::Range, ptr, slice, str};

use sql_dialect_fmt_config::Config;
use sql_dialect_fmt_formatter::{
    first_error_per_statement, format, format_range, format_reporting, CommaStyle, Dialect,
    FormatOptions, KeywordCase, LineEnding, LogicalOperatorNewline, SelectItemLayout,
};

thread_local! {
    static LAST_RESULT: RefCell<Option<Box<[u8]>>> = const { RefCell::new(None) };
    static NOTES: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Allocate a writable byte buffer in Wasm memory.
///
/// JavaScript should copy UTF-8 bytes into the returned pointer, call `sql_dialect_fmt_format`, then free
/// this input buffer with `sql_dialect_fmt_dealloc(ptr, len)`.
#[no_mangle]
pub extern "C" fn sql_dialect_fmt_alloc(len: u32) -> u32 {
    let mut buffer = Vec::<u8>::with_capacity(len as usize);
    let ptr = buffer.as_mut_ptr();
    mem::forget(buffer);
    ptr as u32
}

/// Free a buffer previously allocated by `sql_dialect_fmt_alloc`.
///
/// # Safety
///
/// `ptr` must be a pointer returned by `sql_dialect_fmt_alloc` with the same `capacity`, and it must not
/// have already been freed. Passing any other pointer or capacity is undefined behavior.
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_dealloc(ptr: u32, capacity: u32) {
    if ptr == 0 || capacity == 0 {
        return;
    }
    drop(Vec::from_raw_parts(ptr as *mut u8, 0, capacity as usize));
}

/// Format the UTF-8 SQL source stored at `ptr..ptr + len`.
///
/// Returns:
/// - `0`: success; read `sql_dialect_fmt_result_ptr()` and `sql_dialect_fmt_result_len()`.
/// - `1`: invalid UTF-8 input; no result is stored.
///
/// # Safety
///
/// `ptr` must point to `len` initialized bytes in Wasm memory for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_format(
    ptr: u32,
    len: u32,
    line_width: u32,
    indent_width: u32,
    uppercase_keywords: u32,
) -> u32 {
    sql_dialect_fmt_format_with_dialect(ptr, len, line_width, indent_width, uppercase_keywords, 0)
}

/// Format the UTF-8 SQL source stored at `ptr..ptr + len` using an explicit dialect.
///
/// `dialect` values follow [`Dialect::ALL`]: `0` Snowflake, `1` Databricks, `2` Spark,
/// `3` BigQuery, `4` ClickHouse, `5` Db2, `6` Db2i, `7` DuckDb, `8` Hive, `9` MariaDb, `10` MySql,
/// `11` TiDb, `12` N1ql, `13` PlSql (Oracle), `14` PostgreSql, `15` Redshift, `16` SingleStoreDb,
/// `17` Sqlite, `18` Sql, `19` TransactSql, `20` Trino.
///
/// Unknown values fall back to Snowflake for forwards-compatible callers.
///
/// # Safety
///
/// `ptr` must point to `len` initialized bytes in Wasm memory for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_format_with_dialect(
    ptr: u32,
    len: u32,
    line_width: u32,
    indent_width: u32,
    uppercase_keywords: u32,
    dialect: u32,
) -> u32 {
    let bytes = slice::from_raw_parts(ptr as *const u8, len as usize);
    format_bytes(bytes, line_width, indent_width, uppercase_keywords, dialect)
}

/// Format UTF-8 SQL with the complete stable editor option set.
///
/// Enum values are keyword case `0 = upper`, `1 = lower`, `2 = preserve`; SELECT layout
/// `0 = auto`, `1 = vertical`; comma style `0 = trailing`, `1 = leading`; line ending `0 = auto`,
/// `1 = LF`, `2 = CRLF`; and dialect values follow [`Dialect::ALL`] (see
/// [`sql_dialect_fmt_format_with_dialect`]). Unknown values fall back
/// to the product default for that option, keeping extension hosts forwards-compatible with newer
/// Wasm builds.
///
/// # Safety
///
/// `ptr` must point to `len` initialized bytes in Wasm memory for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_format_with_options(
    ptr: u32,
    len: u32,
    line_width: u32,
    indent_width: u32,
    keyword_case: u32,
    select_item_layout: u32,
    comma_style: u32,
    line_ending: u32,
    dialect: u32,
) -> u32 {
    let bytes = slice::from_raw_parts(ptr as *const u8, len as usize);
    format_bytes_with_options(
        bytes,
        line_width,
        indent_width,
        keyword_case,
        select_item_layout,
        comma_style,
        line_ending,
        dialect,
    )
}

/// Format UTF-8 SQL with the **extended** (v2) option set, including the options added in 1.24:
/// independent data-type/function/identifier casing, logical-operator placement, dense operators,
/// tab indentation, a newline before the terminator, and the `lines_between_queries` /
/// `expression_width` knobs.
///
/// `lines_between_queries` and `expression_width` use `u32::MAX` as the "unset" sentinel (the
/// formatter then preserves the author's grouping / uses `line_width`). `flags` packs the booleans:
/// bit 0 `dense_operators`, bit 1 `use_tabs`, bit 2 `newline_before_semicolon`.
///
/// # Safety
///
/// `ptr` must point to `len` initialized bytes in Wasm memory for the duration of the call.
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_format_with_options_v2(
    ptr: u32,
    len: u32,
    line_width: u32,
    indent_width: u32,
    keyword_case: u32,
    select_item_layout: u32,
    comma_style: u32,
    line_ending: u32,
    dialect: u32,
    data_type_case: u32,
    function_case: u32,
    identifier_case: u32,
    logical_operator_newline: u32,
    flags: u32,
    lines_between_queries: u32,
    expression_width: u32,
) -> u32 {
    let bytes = slice::from_raw_parts(ptr as *const u8, len as usize);
    format_bytes_with_options_v2(
        bytes,
        line_width,
        indent_width,
        keyword_case,
        select_item_layout,
        comma_style,
        line_ending,
        dialect,
        data_type_case,
        function_case,
        identifier_case,
        logical_operator_newline,
        flags,
        lines_between_queries,
        expression_width,
    )
}

/// The safe core of the format ABI: validate `bytes` as UTF-8, format with the decoded raw
/// options, and stash the result for the `result_ptr`/`result_len` accessors. Split out so the
/// exact option decoding (clamping, dialect fallback) is testable without Wasm linear memory.
fn format_bytes(
    bytes: &[u8],
    line_width: u32,
    indent_width: u32,
    uppercase_keywords: u32,
    dialect: u32,
) -> u32 {
    format_bytes_with_options(
        bytes,
        line_width,
        indent_width,
        if uppercase_keywords == 0 { 2 } else { 0 },
        1,
        0,
        0,
        dialect,
    )
}

#[allow(clippy::too_many_arguments)]
fn format_bytes_with_options(
    bytes: &[u8],
    line_width: u32,
    indent_width: u32,
    keyword_case: u32,
    select_item_layout: u32,
    comma_style: u32,
    line_ending: u32,
    dialect: u32,
) -> u32 {
    clear_last_result();

    let Ok(source) = str::from_utf8(bytes) else {
        return 1;
    };

    let options = FormatOptions::default()
        .with_line_width(line_width.max(1) as usize)
        .with_indent_width(indent_width.clamp(1, 16) as usize)
        .with_keyword_case(keyword_case_from_u32(keyword_case))
        .with_select_item_layout(select_item_layout_from_u32(select_item_layout))
        .with_comma_style(comma_style_from_u32(comma_style))
        .with_line_ending(line_ending_from_u32(line_ending))
        .with_dialect(dialect_from_u32(dialect));

    store_last_result(format(source, &options).into_bytes().into_boxed_slice());
    0
}

/// The extended counterpart of [`format_bytes_with_options`]. See
/// [`sql_dialect_fmt_format_with_options_v2`] for the encoding.
#[allow(clippy::too_many_arguments)]
fn format_bytes_with_options_v2(
    bytes: &[u8],
    line_width: u32,
    indent_width: u32,
    keyword_case: u32,
    select_item_layout: u32,
    comma_style: u32,
    line_ending: u32,
    dialect: u32,
    data_type_case: u32,
    function_case: u32,
    identifier_case: u32,
    logical_operator_newline: u32,
    flags: u32,
    lines_between_queries: u32,
    expression_width: u32,
) -> u32 {
    clear_last_result();

    let Ok(source) = str::from_utf8(bytes) else {
        return 1;
    };

    let options = options_v2(
        line_width,
        indent_width,
        keyword_case,
        select_item_layout,
        comma_style,
        line_ending,
        dialect,
        data_type_case,
        function_case,
        identifier_case,
        logical_operator_newline,
        flags,
        lines_between_queries,
        expression_width,
    );

    store_last_result(format(source, &options).into_bytes().into_boxed_slice());
    0
}

/// Decode the v2 option words, in the order of [`sql_dialect_fmt_format_with_options_v2`].
#[allow(clippy::too_many_arguments)]
fn options_v2(
    line_width: u32,
    indent_width: u32,
    keyword_case: u32,
    select_item_layout: u32,
    comma_style: u32,
    line_ending: u32,
    dialect: u32,
    data_type_case: u32,
    function_case: u32,
    identifier_case: u32,
    logical_operator_newline: u32,
    flags: u32,
    lines_between_queries: u32,
    expression_width: u32,
) -> FormatOptions {
    FormatOptions::default()
        .with_line_width(line_width.max(1) as usize)
        .with_indent_width(indent_width.clamp(1, 16) as usize)
        .with_keyword_case(keyword_case_from_u32(keyword_case))
        .with_select_item_layout(select_item_layout_from_u32(select_item_layout))
        .with_comma_style(comma_style_from_u32(comma_style))
        .with_line_ending(line_ending_from_u32(line_ending))
        .with_dialect(dialect_from_u32(dialect))
        .with_data_type_case(keyword_case_from_u32(data_type_case))
        .with_function_case(keyword_case_from_u32(function_case))
        .with_identifier_case(keyword_case_from_u32(identifier_case))
        .with_logical_operator_newline(logical_operator_newline_from_u32(logical_operator_newline))
        .with_dense_operators(flags & 1 != 0)
        .with_use_tabs(flags & 2 != 0)
        .with_newline_before_semicolon(flags & 4 != 0)
        .with_lines_between_queries(optional_usize(lines_between_queries))
        .with_expression_width(optional_usize(expression_width))
}

/// Format a document the way the command line formats it inside its project.
///
/// `ptr..ptr + len` holds the source. `layers_ptr..layers_ptr + layers_len` holds
/// `sql-dialect-fmt.toml` documents separated by NUL bytes, applied in order over the defaults:
/// what the editor suggests, the project's file, what the user set. With `start != u32::MAX` only
/// the statements touching the byte range `start..end` are reformatted.
///
/// Returns:
/// - `0`: the result is the whole document; `sql_dialect_fmt_notes_*` holds why anything was left
///   unformatted, one `start\tend\tkind\tmessage` line per problem, `kind` being `syntax` (the
///   whole document) or `kept` (that part).
/// - `1`: invalid UTF-8 or range; no result is stored.
/// - `2`: a layer is not a valid configuration; the result is the explanation.
///
/// # Safety
///
/// Both pointer and length pairs must describe initialized bytes in Wasm memory for the duration
/// of the call.
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_format_project_v1(
    ptr: u32,
    len: u32,
    layers_ptr: u32,
    layers_len: u32,
    start: u32,
    end: u32,
) -> u32 {
    let bytes = slice::from_raw_parts(ptr as *const u8, len as usize);
    let layers = slice::from_raw_parts(layers_ptr as *const u8, layers_len as usize);
    let range = (start != u32::MAX).then_some(start as usize..end as usize);
    format_project(bytes, layers, range)
}

/// The safe core of the project ABI.
fn format_project(bytes: &[u8], layers: &[u8], range: Option<Range<usize>>) -> u32 {
    clear_last_result();
    store_notes(String::new());

    let (Ok(source), Ok(layers)) = (str::from_utf8(bytes), str::from_utf8(layers)) else {
        return 1;
    };
    let mut options = FormatOptions::default();
    for layer in layers.split('\0') {
        match Config::parse(layer) {
            Ok(config) => config.apply_to(&mut options),
            Err(error) => {
                store_last_result(error.into_bytes().into_boxed_slice());
                return 2;
            }
        }
    }

    let (whole, kept) = format_reporting(source, &options, &[]);
    // `syntax`: nothing in the document was formatted. `kept`: only that part was left.
    let mut notes: Vec<(&str, Range<usize>, String)> =
        first_error_per_statement(source, options.dialect, &whole.parse_errors, |error| {
            error.offset
        })
        .into_iter()
        .map(|error| ("syntax", error.range(), error.message.clone()))
        .collect();
    if notes.is_empty() && whole.formatted == source {
        notes.extend(
            sql_dialect_fmt_lexer::tokenize_for_dialect(source, options.dialect)
                .errors
                .iter()
                .map(|error| ("syntax", error.range(), error.message.clone())),
        );
    }
    notes.extend(
        kept.into_iter()
            .map(|kept| ("kept", kept.range, kept.reason)),
    );
    store_notes(
        notes
            .iter()
            .map(|(kind, range, message)| {
                format!("{}\t{}\t{kind}\t{message}\n", range.start, range.end)
            })
            .collect(),
    );

    let result = match range {
        None => whole.formatted,
        Some(range) => {
            if source.get(range.clone()).is_none() {
                return 1;
            }
            let mut result = source.to_string();
            if let Some(edit) = format_range(source, range, &options) {
                result.replace_range(edit.range, &edit.new_text);
            }
            result
        }
    };
    store_last_result(result.into_bytes().into_boxed_slice());
    0
}

/// The `exclude` patterns of the `sql-dialect-fmt.toml` document at `ptr..ptr + len`, one per line
/// in the result. Status codes are those of [`sql_dialect_fmt_format_project_v1`].
///
/// # Safety
///
/// `ptr` must point to `len` initialized bytes in Wasm memory for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_exclude_v1(ptr: u32, len: u32) -> u32 {
    clear_last_result();
    let Ok(project) = str::from_utf8(slice::from_raw_parts(ptr as *const u8, len as usize)) else {
        return 1;
    };
    let (status, result) = match Config::parse(project) {
        Ok(config) => (0, config.exclude.join("\n")),
        Err(error) => (2, error),
    };
    store_last_result(result.into_bytes().into_boxed_slice());
    status
}

/// Pointer to the notes of the last `sql_dialect_fmt_format_project_v1` call.
#[no_mangle]
pub extern "C" fn sql_dialect_fmt_notes_ptr() -> u32 {
    NOTES.with(|notes| notes.borrow().as_ptr() as u32)
}

/// Byte length of those notes.
#[no_mangle]
pub extern "C" fn sql_dialect_fmt_notes_len() -> u32 {
    NOTES.with(|notes| notes.borrow().len() as u32)
}

fn store_notes(text: String) {
    NOTES.with(|notes| *notes.borrow_mut() = text);
}

/// Decode an optional `usize` argument: `u32::MAX` means "not set".
fn optional_usize(value: u32) -> Option<usize> {
    (value != u32::MAX).then_some(value as usize)
}

fn logical_operator_newline_from_u32(value: u32) -> LogicalOperatorNewline {
    match value {
        1 => LogicalOperatorNewline::After,
        _ => LogicalOperatorNewline::Before,
    }
}

fn keyword_case_from_u32(value: u32) -> KeywordCase {
    match value {
        1 => KeywordCase::Lower,
        2 => KeywordCase::Preserve,
        _ => KeywordCase::Upper,
    }
}

fn select_item_layout_from_u32(value: u32) -> SelectItemLayout {
    match value {
        0 => SelectItemLayout::Auto,
        _ => SelectItemLayout::Vertical,
    }
}

fn comma_style_from_u32(value: u32) -> CommaStyle {
    match value {
        1 => CommaStyle::Leading,
        _ => CommaStyle::Trailing,
    }
}

fn line_ending_from_u32(value: u32) -> LineEnding {
    match value {
        1 => LineEnding::Lf,
        2 => LineEnding::Crlf,
        _ => LineEnding::Auto,
    }
}

fn dialect_from_u32(dialect: u32) -> Dialect {
    // `Dialect::ALL` order is the ABI: 0 = Snowflake, 1 = Databricks, 2 = Spark, 3 = BigQuery,
    // 4 = ClickHouse, 5 = Db2, 6 = Db2i, 7 = DuckDb, 8 = Hive, 9 = MariaDb, 10 = MySql, 11 = TiDb,
    // 12 = N1ql, 13 = PlSql, 14 = PostgreSql, 15 = Redshift, 16 = SingleStoreDb, 17 = Sqlite,
    // 18 = Sql, 19 = TransactSql, 20 = Trino. Unknown values fall back to Snowflake.
    Dialect::ALL
        .get(dialect as usize)
        .copied()
        .unwrap_or(Dialect::Snowflake)
}

/// Pointer to the most recent formatted result.
///
/// # Safety
///
/// The returned pointer is valid only until the next `sql_dialect_fmt_format` or `sql_dialect_fmt_clear_result`
/// call. Callers must pair it with `sql_dialect_fmt_result_len` and copy the bytes before releasing it.
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_result_ptr() -> u32 {
    last_result_ptr() as u32
}

/// Byte length of the most recent formatted result.
///
/// # Safety
///
/// The value describes the buffer returned by `sql_dialect_fmt_result_ptr` and is valid only until the next
/// `sql_dialect_fmt_format` or `sql_dialect_fmt_clear_result` call.
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_result_len() -> u32 {
    last_result_len() as u32
}

/// Release the most recent formatted result, if any.
///
/// # Safety
///
/// Callers must not read from a previously returned result pointer after this function runs.
#[no_mangle]
pub unsafe extern "C" fn sql_dialect_fmt_clear_result() {
    clear_last_result();
}

fn clear_last_result() {
    LAST_RESULT.with(|last_result| {
        last_result.borrow_mut().take();
    });
}

fn store_last_result(result: Box<[u8]>) {
    LAST_RESULT.with(|last_result| {
        *last_result.borrow_mut() = Some(result);
    });
}

fn last_result_ptr() -> *const u8 {
    LAST_RESULT.with(|last_result| {
        last_result
            .borrow()
            .as_deref()
            .map_or(ptr::null(), |result| result.as_ptr())
    })
}

fn last_result_len() -> usize {
    LAST_RESULT.with(|last_result| last_result.borrow().as_deref().map_or(0, <[u8]>::len))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "external-formatters")]
    use sql_dialect_fmt_test_fixtures::{
        javascript_routine_trailing_whitespace_input,
        JAVASCRIPT_ROUTINE_TRAILING_WHITESPACE_EXPECTED,
    };

    #[test]
    fn range_formatting_returns_the_whole_document_with_whole_statements_reflowed() {
        let source = "select  1;\nselect a from t where x in (\n  select y from u\n);\n";
        let at = source.find("select y").unwrap();
        assert_eq!(format_project(source.as_bytes(), b"", Some(at..at + 8)), 0);
        let out = String::from_utf8(last_result_bytes()).unwrap();
        assert!(out.starts_with("select  1;\nSELECT\n"), "{out}");
        assert_eq!(out.matches(';').count(), 2, "{out}");
        // A selection of the first line, newline included, stops there.
        assert_eq!(format_project(source.as_bytes(), b"", Some(0..11)), 0);
        let out = String::from_utf8(last_result_bytes()).unwrap();
        assert!(out.ends_with(&source[11..]), "{out}");
        clear_last_result();
    }

    #[test]
    fn project_layers_apply_in_order_and_problems_are_reported() {
        let layers =
            b"dialect = 'databricks'\0indent_width = 4\nkeyword_case = 'lower'\0indent_width = 3";
        assert_eq!(format_project(b"SELECT a FROM t;", layers, None), 0);
        assert_eq!(last_result_bytes(), b"select\n   a\nfrom t;\n");
        assert_eq!(sql_dialect_fmt_notes_len(), 0);

        let typo = "update t set a = 1 wehre id = 2;";
        assert_eq!(format_project(typo.as_bytes(), b"", None), 0);
        assert_eq!(last_result_bytes(), typo.as_bytes());
        NOTES.with(|notes| {
            let notes = notes.borrow();
            let mut fields = notes.lines().next().expect("a note").split('\t');
            let start: usize = fields.next().unwrap().parse().unwrap();
            assert_eq!(&typo[start..start + 5], "wehre");
        });

        assert_eq!(format_project(b"select 1;", b"\0indnt_width = 4", None), 2);
        let why = String::from_utf8(last_result_bytes()).unwrap();
        assert!(why.contains("indnt_width"), "{why}");
        clear_last_result();
    }

    fn last_result_bytes() -> Vec<u8> {
        let ptr = last_result_ptr();
        let len = last_result_len();

        if len == 0 {
            return Vec::new();
        }

        assert!(!ptr.is_null());
        unsafe { slice::from_raw_parts(ptr, len).to_vec() }
    }

    #[test]
    fn stores_result_bytes() {
        clear_last_result();

        store_last_result(b"select 1".to_vec().into_boxed_slice());

        assert_eq!(last_result_len(), 8);
        assert_eq!(last_result_bytes(), b"select 1");

        clear_last_result();
    }

    #[test]
    fn replacing_result_exposes_only_new_bytes() {
        clear_last_result();

        store_last_result(b"old result".to_vec().into_boxed_slice());
        store_last_result(b"new".to_vec().into_boxed_slice());

        assert_eq!(last_result_len(), 3);
        assert_eq!(last_result_bytes(), b"new");

        clear_last_result();
    }

    #[test]
    fn clear_result_removes_state_and_is_idempotent() {
        clear_last_result();
        store_last_result(b"temporary".to_vec().into_boxed_slice());

        clear_last_result();
        assert!(last_result_ptr().is_null());
        assert_eq!(last_result_len(), 0);
        assert_eq!(last_result_bytes(), b"");

        clear_last_result();
        assert!(last_result_ptr().is_null());
        assert_eq!(last_result_len(), 0);
    }

    /// Run [`format_bytes`] and copy the stored result out, mirroring how JavaScript reads the
    /// `result_ptr`/`result_len` pair after a successful call.
    fn format_to_string(
        source: &str,
        line_width: u32,
        indent_width: u32,
        uppercase_keywords: u32,
        dialect: u32,
    ) -> String {
        let status = format_bytes(
            source.as_bytes(),
            line_width,
            indent_width,
            uppercase_keywords,
            dialect,
        );
        assert_eq!(status, 0, "format_bytes({source:?}) failed");
        let result = String::from_utf8(last_result_bytes()).expect("UTF-8 result");
        clear_last_result();
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn format_to_string_with_options(
        source: &str,
        line_width: u32,
        indent_width: u32,
        keyword_case: u32,
        select_item_layout: u32,
        comma_style: u32,
        line_ending: u32,
        dialect: u32,
    ) -> String {
        let status = format_bytes_with_options(
            source.as_bytes(),
            line_width,
            indent_width,
            keyword_case,
            select_item_layout,
            comma_style,
            line_ending,
            dialect,
        );
        assert_eq!(status, 0, "format_bytes_with_options({source:?}) failed");
        let result = String::from_utf8(last_result_bytes()).expect("UTF-8 result");
        clear_last_result();
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn format_to_string_with_options_v2(
        source: &str,
        line_width: u32,
        indent_width: u32,
        keyword_case: u32,
        data_type_case: u32,
        function_case: u32,
        identifier_case: u32,
        logical_operator_newline: u32,
        flags: u32,
        lines_between_queries: u32,
        expression_width: u32,
    ) -> String {
        let status = format_bytes_with_options_v2(
            source.as_bytes(),
            line_width,
            indent_width,
            keyword_case,
            1,
            0,
            0,
            0,
            data_type_case,
            function_case,
            identifier_case,
            logical_operator_newline,
            flags,
            lines_between_queries,
            expression_width,
        );
        assert_eq!(status, 0, "format_bytes_with_options_v2({source:?}) failed");
        let result = String::from_utf8(last_result_bytes()).expect("UTF-8 result");
        clear_last_result();
        result
    }

    #[test]
    fn v2_options_apply_dense_operators_and_newline_before_semicolon() {
        // flags: bit0 dense_operators, bit2 newline_before_semicolon.
        assert_eq!(
            format_to_string_with_options_v2(
                "select a + b from t",
                80,
                2,
                0,
                2,
                2,
                2,
                0,
                1 | 4,
                u32::MAX,
                u32::MAX,
            ),
            "SELECT\n  a+b\nFROM t\n;\n"
        );
    }

    #[test]
    fn v2_options_apply_function_case_and_lines_between_queries() {
        assert_eq!(
            format_to_string_with_options_v2(
                "select COUNT(x) from t",
                80,
                2,
                0,
                2,
                1,
                2,
                0,
                0,
                u32::MAX,
                u32::MAX,
            ),
            "SELECT\n  count(x)\nFROM t;\n"
        );
        assert_eq!(
            format_to_string_with_options_v2(
                "select 1; select 2;",
                80,
                2,
                0,
                2,
                2,
                2,
                0,
                0,
                2,
                u32::MAX,
            ),
            "SELECT\n  1;\n\n\nSELECT\n  2;\n"
        );
    }

    #[test]
    fn v2_optional_usize_uses_u32_max_as_unset() {
        assert_eq!(optional_usize(u32::MAX), None);
        assert_eq!(optional_usize(0), Some(0));
        assert_eq!(optional_usize(40), Some(40));
        assert_eq!(
            logical_operator_newline_from_u32(1),
            LogicalOperatorNewline::After
        );
        assert_eq!(
            logical_operator_newline_from_u32(99),
            LogicalOperatorNewline::Before
        );
    }

    #[test]
    fn format_defaults_produce_uppercase_snowflake_output() {
        assert_eq!(
            format_to_string("select a,b from t", 80, 4, 1, 0),
            "SELECT\n    a,\n    b\nFROM t;\n"
        );
    }

    #[test]
    fn uppercase_flag_zero_preserves_source_keyword_case() {
        // `uppercase_keywords = 0` maps to KeywordCase::Preserve, not lowercasing.
        assert_eq!(
            format_to_string("select a from t", 80, 4, 0, 0),
            "select\n    a\nfrom t;\n"
        );
        assert_eq!(
            format_to_string("SELECT a from t", 80, 4, 0, 0),
            "SELECT\n    a\nfrom t;\n"
        );
    }

    #[test]
    fn line_width_controls_select_list_wrapping() {
        let source = "select aaaa, bbbb, cccc from t";
        assert_eq!(
            format_to_string_with_options(source, 100, 4, 0, 0, 0, 0, 0),
            "SELECT aaaa, bbbb, cccc\nFROM t;\n"
        );
        assert_eq!(
            format_to_string_with_options(source, 10, 4, 0, 0, 0, 0, 0),
            "SELECT\n    aaaa,\n    bbbb,\n    cccc\nFROM t;\n"
        );
    }

    #[test]
    fn extended_options_support_lowercase_vertical_selects_and_leading_commas() {
        assert_eq!(
            format_to_string_with_options(
                "SELECT customer_id, customer_name FROM customers",
                80,
                2,
                1,
                1,
                1,
                1,
                0,
            ),
            "select\n    customer_id\n  , customer_name\nfrom customers;\n"
        );
    }

    #[test]
    fn indent_width_is_applied_and_clamped() {
        let source = "select aaaa, bbbb from t";
        assert_eq!(
            format_to_string(source, 10, 8, 1, 0),
            "SELECT\n        aaaa,\n        bbbb\nFROM t;\n"
        );
        // 0 clamps up to 1 space, out-of-range values clamp down to 16.
        assert_eq!(
            format_to_string(source, 10, 0, 1, 0),
            "SELECT\n aaaa,\n bbbb\nFROM t;\n"
        );
        assert_eq!(
            format_to_string(source, 10, 999, 1, 0),
            format_to_string(source, 10, 16, 1, 0)
        );
    }

    #[test]
    fn zero_line_width_is_clamped_instead_of_panicking() {
        assert_eq!(
            format_to_string("select a from t", 0, 4, 1, 0),
            format_to_string("select a from t", 1, 4, 1, 0)
        );
    }

    #[test]
    fn dialect_one_selects_databricks_and_unknown_values_fall_back_to_snowflake() {
        // `a <=> b` only parses under Databricks; Snowflake passes the statement through verbatim.
        let source = "select a <=> b from t";
        assert_eq!(
            format_to_string(source, 80, 4, 1, 1),
            "SELECT\n    a <=> b\nFROM t;\n"
        );
        let snowflake = format_to_string(source, 80, 4, 1, 0);
        assert_eq!(format_to_string(source, 80, 4, 1, 999), snowflake);
        assert_eq!(dialect_from_u32(0), Dialect::Snowflake);
        assert_eq!(dialect_from_u32(1), Dialect::Databricks);
        assert_eq!(dialect_from_u32(u32::MAX), Dialect::Snowflake);
    }

    #[test]
    fn unknown_style_codes_fall_back_to_product_defaults() {
        assert_eq!(keyword_case_from_u32(u32::MAX), KeywordCase::Upper);
        assert_eq!(select_item_layout_from_u32(0), SelectItemLayout::Auto);
        assert_eq!(
            select_item_layout_from_u32(u32::MAX),
            SelectItemLayout::Vertical
        );
        assert_eq!(comma_style_from_u32(u32::MAX), CommaStyle::Trailing);
        assert_eq!(line_ending_from_u32(1), LineEnding::Lf);
        assert_eq!(line_ending_from_u32(2), LineEnding::Crlf);
        assert_eq!(line_ending_from_u32(u32::MAX), LineEnding::Auto);
    }

    #[test]
    fn formatting_is_idempotent() {
        let first = format_to_string("select a,b from t where x=1", 80, 4, 1, 0);
        assert_eq!(format_to_string(&first, 80, 4, 1, 0), first);
    }

    #[cfg(feature = "external-formatters")]
    #[test]
    fn javascript_routine_regression_formats_through_the_wasm_abi() {
        let input = javascript_routine_trailing_whitespace_input();
        let output = format_to_string(&input, 100, 4, 1, 0);

        assert_eq!(output, JAVASCRIPT_ROUTINE_TRAILING_WHITESPACE_EXPECTED);
        assert_eq!(format_to_string(&output, 100, 4, 1, 0), output);
    }

    #[test]
    fn unparseable_statements_pass_through_verbatim() {
        let source = "select from where";
        let result = format_to_string(source, 80, 4, 1, 0);
        assert!(
            result.contains(source),
            "broken input should survive verbatim, got {result:?}"
        );
    }

    #[test]
    fn invalid_utf8_input_reports_failure_and_stores_no_result() {
        // Leave a stale result behind to prove a failed call clears it.
        store_last_result(b"stale".to_vec().into_boxed_slice());

        let status = format_bytes(&[0x66, 0xFF, 0xFE], 80, 4, 1, 0);

        assert_eq!(status, 1);
        assert!(last_result_ptr().is_null());
        assert_eq!(last_result_len(), 0);
    }

    #[test]
    fn empty_input_formats_to_empty_output() {
        assert_eq!(format_bytes(b"", 80, 4, 1, 0), 0);
        assert_eq!(last_result_len(), 0);
        clear_last_result();
    }

    #[test]
    fn sequential_calls_replace_the_stored_result() {
        assert_eq!(format_bytes(b"select 1", 80, 4, 1, 0), 0);
        assert_eq!(last_result_bytes(), b"SELECT\n    1;\n");

        assert_eq!(format_bytes(b"select 2", 80, 4, 1, 0), 0);
        assert_eq!(last_result_bytes(), b"SELECT\n    2;\n");
        clear_last_result();
    }

    #[test]
    fn dealloc_ignores_null_and_zero_capacity_buffers() {
        // The guard clauses must make these calls no-ops on any target.
        unsafe {
            sql_dialect_fmt_dealloc(0, 0);
            sql_dialect_fmt_dealloc(0, 16);
            sql_dialect_fmt_dealloc(4, 0);
        }
    }
}
