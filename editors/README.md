<!-- i18n: language-switcher -->
[English](https://github.com/hjosugi/sql-dialect-fmt/blob/main/editors/README.md) |
[日本語](https://github.com/hjosugi/sql-dialect-fmt/blob/main/editors/README.ja.md)

# Snowflake SQL

Format SQL on save the same way your CI checks it: a formatter and syntax highlighting for
Snowflake SQL (and 20 other dialects) that runs on your machine and follows your team's
`sql-dialect-fmt.toml`.

![Snowflake SQL syntax highlighting](https://raw.githubusercontent.com/hjosugi/sql-dialect-fmt/main/editors/images/syntax-highlighting.png)

```sql
-- Before
select o.id, c.name, sum(o.total) as total from orders o join customers c on c.id = o.customer_id where o.created_at >= current_date - 7 group by 1, 2;

-- After
SELECT
  o.id,
  c.name,
  sum(o.total) AS total
FROM orders o
JOIN customers c ON c.id = o.customer_id
WHERE o.created_at >= current_date - 7
GROUP BY 1, 2;
```

## Set up

1. Install the extension and open a `.sql`, `.snowsql`, or `.sfsql` file.
2. Run **Format Document** (`Shift+Alt+F`; `Ctrl+Shift+I` on Linux) or **Format Selection**, which
   reformats the whole statements the selection touches.
3. To format on every save, add this to your settings:

```json
"[snowflake-sql]": {
  "editor.defaultFormatter": "sql-dialect-fmt.snowflake-sql-sql-dialect-fmt",
  "editor.formatOnSave": true
}
```

To format a whole project at once, use the
[command line](https://github.com/hjosugi/sql-dialect-fmt#install): `sql-dialect-fmt --write .`

### Style shared with your team

Put a `sql-dialect-fmt.toml` at the top of the project:

```toml
indent_width = 4
keyword_case = "lower"
exclude = ["vendor/**"]
```

For files under it, that file decides the style, so the editor writes what the command line and CI
expect. The extension's formatting settings are then ignored, except `dialect` when the file names
none and `useEditorIndentation`. Files matching `exclude` are left alone.

CI reads only the project file, not the editor's language mode or settings. If your SQL is not
Snowflake, name its `dialect` there.

## When something is not formatted

Nothing is rewritten when the formatter cannot be sure of the meaning. The place is underlined and
listed in **Problems** until it is fixed.

- **A syntax error** leaves the whole file as it is. Fix it, or keep that statement as written:

  ```sql
  -- fmt: off
  select   hand_aligned   from t;
  -- fmt: on
  ```

  The two lines can also sit inside a statement. Where the statement cannot be split there, all of
  it stays as written.

- **A routine body or statement** the formatter cannot lay out is left as written; the rest of the
  file is formatted.
- **Not Snowflake?** Pick the language mode of the dialect (bottom right), or set `dialect` in the
  project file or the settings.

## What you get

- formatting of documents and selections, offline, with the same engine as the CLI
- highlighting of keywords, data types, the built-in Snowflake functions, object names, variables
  (`$1`, `$name`, `:name`, `?`) and stage references (`@stage`, `@~`, `@%table`)
- `$$ ... $$` routine bodies highlighted as SQL, JavaScript, Python, Java, or Scala
- an optional [language server](#language-server-optional) for lint warnings, hover, completion and
  outline

## Settings

| Setting | `sql-dialect-fmt.toml` key | Default | Description |
| --- | --- | --- | --- |
| `sqlDialectFmt.dialect` | `dialect` | empty | SQL dialect. Empty follows the file's language mode (`.sql` is Snowflake). |
| `sqlDialectFmt.lineWidth` | `line_width` | `80` | Target line width before wrapping. |
| `sqlDialectFmt.indentWidth` | `indent_width` | `2` | Spaces per indent level. |
| `sqlDialectFmt.useEditorIndentation` | | `false` | Indent with the editor's `tabSize` instead, even under a project file. |
| `sqlDialectFmt.keywordCase` | `keyword_case` | `upper` | `upper`, `lower`, or `preserve` SQL keywords. |
| `sqlDialectFmt.selectItemLayout` | `select_item_layout` | `vertical` | One SELECT item per line, or `auto` to fit the width. |
| `sqlDialectFmt.commaStyle` | `comma_style` | `trailing` | `trailing` or `leading` commas when lists wrap. |
| `sqlDialectFmt.linesBetweenQueries` | `lines_between_queries` | unset | Exactly this many empty lines between statements. Unset keeps yours (at most one). |
| `sqlDialectFmt.logicalOperatorNewline` | `logical_operator_newline` | `before` | `AND`/`OR` at the start or the end of a wrapped line. |
| `sqlDialectFmt.functionCase` | `function_case` | `preserve` | Case of function names. |
| `sqlDialectFmt.dataTypeCase` | `data_type_case` | `preserve` | Case of data types. |
| `sqlDialectFmt.identifierCase` | `identifier_case` | `preserve` | Case of unquoted table and column names. |
| `sqlDialectFmt.expressionWidth` | `expression_width` | unset | Wrap a bracketed list longer than this. |
| `sqlDialectFmt.denseOperators` | `dense_operators` | `false` | No spaces around operators. |
| `sqlDialectFmt.newlineBeforeSemicolon` | `newline_before_semicolon` | `false` | `;` on its own line. |
| `sqlDialectFmt.useTabs` | `use_tabs` | `false` | Indent with tabs. |
| `sqlDialectFmt.lineEnding` | `line_ending` | `auto` | Keep the file's line endings, or force `lf` / `crlf`. |
| `sqlDialectFmt.lsp.enabled` | | `false` | Use the `sql-dialect-fmt-lsp` language server (below). |
| `sqlDialectFmt.lsp.path` | | `""` | Path to `sql-dialect-fmt-lsp`; empty looks it up on `PATH`. |
| `sqlDialectFmt.lint` | | `{}` | Which warnings the language server shows: `enabled`, `deleteWithoutWhere`, `updateWithoutWhere`, `commaJoin`, `selectWildcard`, `orderByOrdinal`, `largeInList`, `largeInListThreshold`, `unsupportedEmbeddedLanguage`. |

## Language server (optional)

Formatting and highlighting need nothing else. For lint warnings, hover documentation, completion,
semantic highlighting, the outline, folding, and on-type formatting, the extension can also run the
[`sql-dialect-fmt-lsp`](https://crates.io/crates/sql-dialect-fmt-lsp) language server:

1. Install it with [Rust](https://rustup.rs): `cargo install sql-dialect-fmt-lsp`.
2. Set `"sqlDialectFmt.lsp.enabled": true`. If the program is not on `PATH`, point
   `sqlDialectFmt.lsp.path` at it.

While it runs it also formats, with the same rules as above; what it leaves as written is listed in
the **sql-dialect-fmt** output channel. If it is enabled but missing or fails to start, a warning
says why and the built-in formatter is used. The `sqlDialectFmt.lint.*` settings turn individual
warnings on or off.

This extension does not execute SQL or connect to any account.

## Privacy

The extension runs no telemetry or analytics, makes no network requests, and performs no remote
formatting. Formatting is done locally by a bundled WebAssembly module; your SQL never leaves the
machine. The extension only contributes static language configuration, a TextMate grammar, the
local formatter, and — only if you opt in — a client for the local `sql-dialect-fmt-lsp` process,
which also runs entirely on your machine. See the
[privacy policy](https://github.com/hjosugi/sql-dialect-fmt/blob/main/docs/PRIVACY.md).

## Support and source

- [Report an issue](https://github.com/hjosugi/sql-dialect-fmt/issues)
- [Source code](https://github.com/hjosugi/sql-dialect-fmt), with setups for
  [Neovim, Helix and Zed](https://github.com/hjosugi/sql-dialect-fmt/tree/main/editors)
- License: [0BSD](LICENSE.md)
