<!-- i18n: language-switcher -->
[English](https://github.com/hjosugi/sql-dialect-fmt/blob/main/editors/README.md) |
[日本語](https://github.com/hjosugi/sql-dialect-fmt/blob/main/editors/README.ja.md)

# Snowflake SQL

Format SQL on save the same way your CI checks it: a formatter and syntax highlighting for
Snowflake SQL (and 20 other dialects) that runs on your machine and follows your team's
`sql-dialect-fmt.toml`.

![Snowflake SQL syntax highlighting](https://raw.githubusercontent.com/hjosugi/sql-dialect-fmt/main/editors/images/syntax-highlighting.png)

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

## When something is not formatted

Nothing is rewritten when the formatter cannot be sure of the meaning. The place is underlined and
listed in **Problems**.

- **A syntax error** leaves the whole file as it is. Fix it, or keep that statement as written:

  ```sql
  -- fmt: off
  select   hand_aligned   from t;
  -- fmt: on
  ```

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
| `sqlDialectFmt.lineEnding` | `line_ending` | `auto` | Keep the file's line endings, or force `lf` / `crlf`. |
| `sqlDialectFmt.lsp.enabled` | | `false` | Use the `sql-dialect-fmt-lsp` language server (below). |
| `sqlDialectFmt.lsp.path` | | `""` | Path to `sql-dialect-fmt-lsp`; empty looks it up on `PATH`. |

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

## Other editors

This directory also carries integrations for other editors, all driven by the same
`sql-dialect-fmt-lsp` language server (`cargo install sql-dialect-fmt-lsp`):

- [`nvim/`](https://github.com/hjosugi/sql-dialect-fmt/tree/main/editors/nvim) — a small Neovim plugin: `snowflake-sql` filetype, LSP setup, and
  conform.nvim/null-ls recipes for CLI-based formatting.
- [`zed/`](https://github.com/hjosugi/sql-dialect-fmt/tree/main/editors/zed) — a paused Zed integration that still depends on the retained Tree-sitter sources.
- [`helix/`](https://github.com/hjosugi/sql-dialect-fmt/tree/main/editors/helix) — a documented `languages.toml` snippet for Helix (no plugin system).

## Support and source

- [Report an issue](https://github.com/hjosugi/sql-dialect-fmt/issues)
- [Source code](https://github.com/hjosugi/sql-dialect-fmt)
- License: [0BSD](LICENSE.md)
