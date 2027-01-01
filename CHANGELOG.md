# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

The published crates share a single workspace version (see `RELEASING.md`).

## [Unreleased]

## [1.30.0] - 2027-01-01

### Fixed

- **Formatting could change what SQL does.** With a mistyped word (`wehre`), `LIKE ... ESCAPE`, or
  `COLLATE`, a `;` was inserted in the middle of the statement, turning an `UPDATE` or `DELETE`
  into one over every row. A `;` is now required before anything that is not a statement keyword,
  the output check compares statement boundaries (also inside routine bodies), and `;` is never
  added between statements, to SQL function bodies, to selections, or to Jinja / dbt templates.
  To find statements an older version already cut, run `--check` on the folder with this one: the
  leftover half is reported as a syntax error.
- Comments stay on the line they were written on and are no longer merged, repeated, or dropped,
  including before `AND`/`OR`, after a `;` inside a block, before a `;`, beside brackets, above
  leading commas, and under a commented clause.
- A line ending in spaces inside a string or another multi-line value no longer leaves the whole
  statement unformatted.
- Leading commas: `CASE`, `MERGE ... SET`, and other items that span lines stay aligned.
- A blank line after a header or section comment survives.
- Empty lines inside a statement are no longer removed: between list items, conditions and
  clauses, and above closing brackets, they stay (collapsed to one).
- A multi-line `/* */` comment moves as a whole instead of only its first line.
- Comments on their own lines above a closing bracket stay there, indented with what is inside.
- A `fmt: off` comment beside code, which does nothing there, is no longer moved onto a line of
  its own, where it would take effect.
- `-- fmt: off` inside a statement, such as inside a CTE, no longer refuses the whole file: the
  statement is kept as written and the others are formatted.
- `--check` and `--write` exit `2` when a syntax error keeps a file from being formatted, as the
  help said. They exited `0`, so CI and pre-commit passed such files without showing the message.
- Snowflake statements that left whole files unformatted are read: `ORDER BY ALL`, `UNSET`,
  `EXPLAIN`, `EXECUTE TASK` / `ALERT` / `NOTEBOOK` / `JOB SERVICE`, `EXECUTE IMMEDIATE FROM`,
  staged-file column positions (`t.$1`), `PIVOT ... IN (ANY | subquery)`,
  `UNPIVOT INCLUDE NULLS`, `FOR UPDATE`, `SEMANTIC_VIEW(...)`, `EXTRACT` / `SUBSTRING` / `TRIM` /
  `OVERLAY` / `POSITION` keyword arguments, lambdas (typed ones too), `MERGE ... ALL BY NAME`,
  view column comments and policies, `ls` / `rm`, and anonymous procedures. `CREATE ALERT`,
  `CLONE ... AT`, `FROM SHARE` and `DATABASE ROLE` are no longer split into one word per line.
- A comma-separated `FROM` that does not fit on one line puts one table on each line. Long lists,
  `LATERAL FLATTEN` above all, were packed against one another past the line width.
- `OPEN`, `CLOSE`, `EXIT`, `LEAVE`, `ITERATE`, `RAISE`, `AWAIT`, `CANCEL`, `ASYNC (...)` and
  `WHEN OTHER` in Snowflake Scripting follow the keyword case like `BREAK` and `CONTINUE`, and a
  variable named `break` is no longer up-cased.
- Language server: a file the project's `exclude` covers is left alone. It was formatted.
- VS Code: the status bar names the line as it is after formatting, not before.
- A syntax error is reported once for its statement, in the CLI, the editor and the language
  server. One mistake listed several lines, most with nothing wrong on them. A name such as
  `AS 件数` is reported as needing double quotes.
- `RETURNS`, `LANGUAGE`, `EXECUTE AS` and `AS` written on lines of their own stay there. They were
  joined whenever they fit on one line.
- VS Code: warnings stay until what they are about is fixed, and come back when an undo brings the
  mistake back. Formatting, or any keystroke, removed them all. The underline starts at the place,
  and a mistake in `sql-dialect-fmt.toml` shows when that file is saved.
- VS Code: formatting by a language mode's dialect that the command line does not know of says so
  when CI would then disagree, and how to name the dialect.
- VS Code: an unquoted `file://` path is no longer coloured as a comment.
- Language server: what was left as written is a warning in the file, not only a line in the
  output channel; `$$` bodies keep the editor's colours; a keyword is no longer offered twice.
- `JOIN ... USING` without `(` no longer panics the parser.
- `RETURN :x` and `INTO :x` keep the space before the bind variable.
- VS Code: selections are formatted as whole statements, parsed with the whole document.
- VS Code: formatting no longer removes the blank lines between statements, and a document's
  language mode picks the dialect again when `sqlDialectFmt.dialect` is unset.
- VS Code: in language server mode, `sql-dialect-fmt.toml` is applied again.
- VS Code: a language server that cannot start is reported once, without popups from the client
  library; formatting keeps working while it starts.
- Language server: a `$/cancelRequest` between `shutdown` and `exit` no longer makes it exit with
  an error.

### Added

- `SELECT ... INTO <targets>` in Snowflake Scripting.
- Anything left as written is reported: the CLI prints `path:line:col: reason`, counts files left
  unformatted because of syntax errors, and suggests `-- fmt: off`; the LSP server logs it; the
  Wasm notes carry it with a kind.
- `format_reporting` and `Kept` in the formatter crate, and `sql_dialect_fmt_exclude_v1` in Wasm.
- SnowSQL `!set` (and other client commands) and `&name` / `&{name}` substitutions.
- VS Code: the bundled formatter follows `sql-dialect-fmt.toml` and shows why anything was left
  unformatted.
- Language server: completion offers the names in the file in the typed case; the outline lists
  common table expressions.
- `#` comments in MySQL-family highlighting, backtick identifiers, and SnowSQL command lines.
- VS Code: `exclude` from the project file applies in the editor, and an untitled file uses the
  workspace's project file.

### Changed

- A `GRANT` or `REVOKE` that fits on one line stays on one.
- A directory stands for its `*.sql`, `*.snowsql` and `*.sfsql` files, in the CLI, the GitHub
  action and the pre-commit hooks.
- The message for a file that cannot be parsed names the dialect it was read as.
- VS Code: the built-in `SQL` language mode can be formatted; the commands are listed under
  **Snowflake SQL**; "Open Formatter Settings" opens `sql-dialect-fmt.toml` when it decides the
  style; every SQL language mode indents by two while typing.
- Language server: the outline names queries by what they read, and lint messages name the
  setting that turns the rule off.
- The formatter crate's `Doc` is `#[non_exhaustive]` and has new variants.
- `editor.tabSize` no longer overrides the project file or `sqlDialectFmt.indentWidth` unless
  `sqlDialectFmt.useEditorIndentation` is turned on (it is now off by default). The language server
  does the same for clients that do not say.
- VS Code: under a `sql-dialect-fmt.toml`, that file decides the style, as on the command line.
  The extension's formatting settings are ignored there, except `dialect` when the file names none
  and `useEditorIndentation`.
- VS Code: `sqlDialectFmt.dialect` defaults to empty (follow the language mode), Snowflake files
  default to a tab size of 2, and the settings are split into formatting and language server.
- A broken `sql-dialect-fmt.toml` is reported instead of formatting with the defaults, with the
  line and a suggestion for a mistyped key.
- A routine header or a parenthesized option list that does not fit on one line puts one clause or
  option on each line.
- A window function keeps its arguments on one line and wraps inside `OVER (...)`.
- `SELECT *` and `ORDER BY` ordinal are information, not warnings.
- Parsing is about three times faster; formatting is faster than 1.29.2.
- Releases can publish to the VS Code Marketplace with Trusted Publishing (`VSCE_AUTH_MODE=oidc`).

## [1.29.2] - 2026-12-31

### Fixed

- The parser no longer trips a debug assertion when its lookahead budget runs out just before a `;`
  (found by the `parser_lossless` fuzz target).
- The VS Code extension's language server mode (`sqlDialectFmt.lsp.enabled`) starts again. With
  vscode-languageclient 10 and later it failed on startup, because the extension handed the client a
  plain output channel, and silently fell back to the bundled WebAssembly formatter. The extension
  now bundles vscode-languageclient 12.0.0 with a patched minimatch 11, so the compatibility shim
  is gone.

## [1.29.1] - 2026-10-24

- Update the reviewed dependencies and retain the recorded security compatibility fixes.

## [1.29.0] - 2026-09-27

### Added

- The language server infers the dialect from a document's language id (for example
  `sql-postgresql`) when neither the config file nor editor settings set `dialect`, so
  formatting and semantic tokens match the extension's language inference.

## [1.28.0] - 2026-09-27

### Added

- VS Code: 20 dialect-specific language ids (`sql-postgresql`, `sql-mysql`, `sql-bigquery`, …)
  with a shared dialect-neutral grammar (`editors/sql.tmLanguage.json`, generated alongside the
  Snowflake grammar). The extension registers its formatter and language server for every
  dialect language and infers the dialect from the document language when `dialect` is unset.
- Jinja/dbt control tags `{% ... %}` are their own statement boundaries: they stay on their own
  line without an invented `;`, so templated files with `{% if %}`/`{% for %}` blocks format.

## [1.27.0] - 2026-09-27

### Added

- `param_types.custom` regex patterns: `sql-dialect-fmt.toml` can list regexes (for example
  `<<name>>`) that the lexer treats as atomic placeholders. The core lexer stays dependency-free
  via the new `PlaceholderMatcher` trait; the CLI compiles the patterns with the `regex` crate.
  Custom placeholders are also substituted by `params`.

### Changed

- `expression_width` now measures the rendered flat width of a group in the Doc printer
  (a width-bounded group), replacing the earlier source-length heuristic.

## [1.26.0] - 2026-09-27

### Added

- ClickHouse `FROM t FINAL` is treated as a table modifier (not an alias); Oracle anchored
  types `name%TYPE` / `name%ROWTYPE` parse; and Jinja/dbt `{{ ... }}` expression tags are
  lexed as atomic placeholders so templated SQL still formats.
- `expression_width` now also breaks parenthesized expressions `( expr )` that exceed the cap
  (previously only parenthesized lists).

### Changed

- Refactor: unified the three argument-boundary scanners in the expression parser, folded the
  nine config enum deserializers into one macro, pinned the dialect Wasm-ABI order with a test,
  and added an editor test that keeps the extension and playground dialect lists in sync. No
  behavior change.

## [1.25.0] - 2026-09-27

### Added

- `docs/schema.json`: a JSON Schema for `sql-dialect-fmt.toml` (all keys, enums, and
  `[param_types]`), with a config-crate test that keeps it in sync with the parser. Editors
  that support TOML schema (Taplo, the VS Code TOML extension via `#:schema`) get completion.
- Transact-SQL `GO` batch separators (emitted on their own line without a trailing `;`) and
  DuckDB FROM-first queries (`FROM t SELECT … WHERE …`), whose clause order is preserved.
- Oracle PL/SQL named routines: `CREATE [OR REPLACE] PROCEDURE p IS …` and
  `FUNCTION f RETURN <type> IS …` use the PL/SQL body/return markers, and DML supports
  `RETURNING <expr> INTO <bind> [, …]`.
- `param_types`: `sql-dialect-fmt.toml` can override which placeholder spellings the lexer
  recognizes (`positional`, `named_colon`/`named_at`/`named_dollar`,
  `numbered_question`/`numbered_colon`/`numbered_dollar`,
  `quoted_colon`/`quoted_at`/`quoted_dollar`). Unset flags keep the dialect's native answer.

## [1.24.0] - 2026-09-27

### Added

- Oracle PL/SQL anonymous blocks (`DECLARE ... BEGIN ... EXCEPTION ... END;`) parse and
  format, including `IF`/`ELSE`, `SELECT ... INTO :bind`, and structured `EXCEPTION WHEN`
  sections. `EXCEPTION` and `CURSOR` are reserved under PL/SQL; Snowflake/Databricks unchanged.
- Placeholder substitution (`params`): `sql-dialect-fmt-formatter::substitute_params` and
  `format_with_params` replace recognized placeholders (`?`, `?n`, `$n`, `:name`, `@name`) with
  supplied values in order of appearance. The CLI exposes `--param VALUE` (repeatable) and
  `sql-dialect-fmt.toml` accepts a `params` array.
- MySQL-family `GROUP_CONCAT(x ORDER BY y SEPARATOR ',')` aggregate options are parsed and
  formatted instead of splitting the statement.
- The docs-site playground now exposes every formatter option (dialect — all 21 names —,
  data-type/function/identifier casing, AND/OR placement, dense operators, tabs, newline before
  `;`, blank lines between queries, expression width) and uses the Wasm v2 ABI with a v1
  fallback.
- The committed TextMate grammar's keyword alternation is now generated from the full
  dialect keyword table (156 words) by `scripts/generate-textmate-keywords.py`, so `.sql` files
  claimed by this extension highlight every dialect's keywords. A test enforces the grammar is
  in sync (`--check` guards drift).
- The committed TextMate grammar now also colours the dialect-specific clause keywords
  (`RETURNING`, `ON CONFLICT`, `DUPLICATE`, `NOTHING`, `PREWHERE`), so dialect SQL pasted into
  the editor language still highlights its keywords.
- Non-core dialects now require an explicit `;` between statements: an unrecognized trailing
  clause is diagnosed (so the formatter falls back to verbatim) instead of being silently
  re-parsed as a new statement with an invented separator. Snowflake and Databricks keep their
  existing implicit-boundary behavior.
- ClickHouse `SETTINGS k = v` and `FORMAT <name>` query tails, Transact-SQL `EXEC <proc>`
  statements, and the SQLite `GLOB` comparison operator no longer split into spurious
  statements.
- More dialect syntax: PostgreSQL/DuckDB `DISTINCT ON`, `FOR UPDATE`/`FOR SHARE` locking,
  `->`/`->>` JSON operators (also MySQL family) and aggregate `ORDER BY` inside arguments
  (`array_agg(x ORDER BY y)`); MySQL-family `INSERT ... SET` and `REPLACE INTO`; Transact-SQL
  `SELECT ... INTO`, `WITH (NOLOCK)` table hints and `FETCH NEXT`; BigQuery
  `STRUCT(expr AS name)` argument aliases. All dialect-gated; Snowflake/Databricks unchanged.
- Dialect-specific DML and query clauses now parse and format instead of splitting into spurious
  statements: PostgreSQL/SQLite/DuckDB/MariaDB `RETURNING`, `ON CONFLICT … DO NOTHING|UPDATE`
  (including `ON CONSTRAINT` and partial-index `WHERE`), MySQL-family `ON DUPLICATE KEY UPDATE`,
  SQLite `INSERT OR REPLACE|IGNORE|…`, ClickHouse `PREWHERE`, BigQuery `SELECT * EXCEPT (…)` /
  `REPLACE (…)`, and Transact-SQL `OUTPUT … [INTO …]` and `FOR JSON|XML`, plus `OFFSET n ROWS` /
  `FETCH FIRST|NEXT n ROWS ONLY`. Snowflake and Databricks output is unchanged.
- WebAssembly ABI v2 (`sql_dialect_fmt_format_with_options_v2`) and VS Code settings expose
  the extended formatter options (`dataTypeCase`, `functionCase`, `identifierCase`,
  `logicalOperatorNewline`, `denseOperators`, `useTabs`, `newlineBeforeSemicolon`,
  `linesBetweenQueries`, `expressionWidth`). The extension prefers v2 and falls back to the
  v1 export, and the dialect setting now offers every supported dialect (aliases included).
- The Language Server's editor settings now cover the extended formatter options
  (`dataTypeCase`, `functionCase`, `identifierCase`, `logicalOperatorNewline`,
  `denseOperators`, `useTabs`, `newlineBeforeSemicolon`, `linesBetweenQueries`,
  `expressionWidth`), accepting camelCase keys and snake_case aliases.

## [1.23.0] - 2026-09-27

### Added

- Multi-dialect foundation: the `Dialect` selector now covers the full
  [`sql-formatter`](https://github.com/sql-formatter-org/sql-formatter) vocabulary — Snowflake
  (default), Databricks, Spark, BigQuery, ClickHouse, Db2, Db2i, DuckDB, Hive, MariaDB, MySQL,
  TiDB, N1QL, Oracle PL/SQL, PostgreSQL, Redshift, SingleStoreDB, SQLite, standard `sql`,
  Transact-SQL, and Trino. `Dialect::from_name` resolves canonical names plus aliases
  (`oracle`/`plsql`, `tsql`/`transactsql`, `postgres`, `presto`, …), and `Dialect::ALL` lists them
  in ABI order.
- Data-driven keyword reservation: the per-keyword dialect classification is now a
  `DialectSet` bitmask over `Dialect` (replacing the two-dialect `KeywordDialect` enum), and several
  keywords carry accurate per-dialect memberships (`top`, `qualify`, `ilike`, `rlike`, `regexp`).
  Snowflake and Databricks reservation is unchanged.
- Dialect-aware lexing: identifier quoting (`"…"`, `` `…` ``, `[…]`), line comments (`--`, `//`,
  `#`), nested block comments, dictionary-string prefixes (`E''`, `N''`, `X''`, `B''`, `R''`),
  `@var`/`@@var`, `:bind`, `#temp` identifiers, `$1`/`$$…$$`, and null-safe `<=>` now diverge per
  dialect. Snowflake and Databricks output is byte-identical to before.
- Dialect-aware syntax highlighting: `sql-dialect-fmt-highlight` exposes
  `highlight_for_dialect`/`classify_for`, so identifier quotes, comments, variables, and keyword
  reservation follow the active dialect. The LSP's `textDocument/semanticTokens` requests now use
  the document's configured dialect too.
- Configuration parity with `sql-formatter`: `data_type_case`, `function_case`, and
  `identifier_case` (independent casing for type words, function names, and unquoted identifiers),
  `logical_operator_newline` (`before`/`after`), `dense_operators`, `newline_before_semicolon`,
  `lines_between_queries`, and `expression_width`. `use_tabs` indents with tabs, and `tab_width`
  is accepted as a `sql-dialect-fmt.toml` alias for `indent_width`. Every option is available on
  the CLI (`--data-type-case`, `--function-case`, `--identifier-case`,
  `--logical-operator-newline`, `--dense-operators`, `--newline-before-semicolon`,
  `--lines-between-queries`, `--expression-width`, `--use-tabs`) and in config files; the formatter
  defaults are unchanged.
- The external grammar oracle report now has a Generator Hazards table for the grammars-v4
  Snowflake and Apache Spark grammars: semantic predicates, inline and named actions, lexer modes,
  trivia routed off the parse tree, and keyword fallback rules with their alternative counts.
- `docs/research/official-grammar-cst-feasibility.md` (and `.ja.md`) records the 2026-09
  re-evaluation for #121: neither Snowflake nor Databricks publishes the grammar its parser is
  built from, so the handwritten event/rowan parser stays the source of truth and third-party
  grammars stay conformance oracles.

## [1.22.3] - 2026-09-22

### Changed

- Updated dependencies: toml 1.1.5, esbuild and vscode-languageclient 10.1.1 in the editor
  packages, and the cargo group bumps from #176.

### Fixed

- Decode UTF-16 words through `as_chunks` so the workspace clippy gate passes on Rust 1.98
  (`chunks_exact_to_as_chunks`). No change to formatter output.

## [1.22.2] - 2026-08-09

### Changed

- Isolated candidate finalization and losslessness checks from formatter orchestration, reused one
  meaningful-token pipeline for plain and directive-formatted output, removed candidate-side
  signature allocations, and unified Pratt prefix-chain parsing without changing SQL output.

## [1.22.1] - 2026-08-09

### Changed

- Added a formatter-level output postcondition: every candidate is re-lexed and falls back to the
  clean source if layout would change the meaningful token-kind sequence. CLI, editor, LSP, and
  Wasm callers now share this protection rather than relying on fuzz assertions alone.

### Fixed

- Preserved vertical tabs, form feeds, and other non-space control characters inside quoted source
  tokens; final line cleanup now removes only generated trailing spaces and tabs.
- Made parser fuel exhaustion a recoverable diagnostic in debug and release builds instead of a
  debug-only panic, and collapsed equal-precedence prefix chains into one linear parse step.
- Prevented comment reflow from swallowing a standalone minus when it would become adjacent to a
  double-dash line comment.
- Added all seven 60-second fuzz failures as permanent parser and formatter regressions, then passed
  the accumulated lexer, parser, and formatter corpora for 60 seconds each.

## [1.22.0] - 2026-08-09

### Added

- Added complete playground controls for keyword case, top-level `SELECT` layout, comma style,
  line endings, line width, indentation, and dialect through the stable full-options Wasm ABI.
- Added VS Code lifecycle regressions for Wasm-to-LSP transitions, disabling LSP, and falling back
  cleanly when language-server startup fails.

### Changed

- Standardized the Rust API, CLI, config, LSP, legacy and full Wasm APIs, playground, and VS Code
  on conventional defaults: 80 columns, two-space indentation, upper-case keywords, one top-level
  `SELECT` item per line, trailing commas, and automatic input line-ending preservation. Existing
  keyword and Wasm compatibility aliases remain supported.
- Made the formatter golden-test profile explicit instead of coupling structural coverage to
  product defaults, and synchronized the Zed, Neovim, Helix, playground, CLI, and style guides.
- Centralized Cargo target-directory discovery for docs and VS Code builds so both reuse configured
  build caches, and regenerated the fuzz lockfile without inactive Biome and Ruff dependency trees.

### Fixed

- Stopped malformed deep prefix/infix operator chains from repeatedly scanning one recovery point
  while Pratt-parser frames unwind. The scheduled `parser_lossless` and `formatter_idempotent`
  fuzz crashes now recover with diagnostics, stay lossless, and do not exhaust parser fuel.
- Fixed docs-site packaging when `CARGO_TARGET_DIR` or Cargo configuration places the Wasm artifact
  outside the repository-local `target` directory.

## [1.21.0] - 2026-08-09

### Added

- Added first-class `keyword_case`, `select_item_layout`, `comma_style`, and `line_ending`
  formatter options across the Rust API, project config, CLI, LSP, raw Wasm ABI, and VS Code
  settings. VS Code now defaults to an 80-column, editor-indented, vertical `SELECT` layout and
  supports upper, lower, or preserved keyword case plus leading or trailing commas.
- Added a go-task build interface for formatting, checking, testing, linting, measuring build
  speed, and building or packaging the VS Code extension.

### Changed

- Split VS Code configuration parsing and Wasm execution into focused modules, validate the
  complete Wasm API at load time, and keep Wasm and optional-LSP formatting behavior in sync,
  including `useEditorIndentation = false`.
- Centralized wrapped-list separators so comma placement applies consistently to SELECT items,
  expressions, CTEs, DDL definitions, semantic-view lists, and multi-action ALTER statements.
- Paused Tree-sitter outside the active Cargo workspace, CI, and release scope. JavaScript and
  Python embedded-body formatters are now explicit `external-formatters` opt-ins, removing
  Tree-sitter, Biome, and Ruff from the default dependency graph and cutting a clean all-target
  check from 57.509 seconds to 26.557 seconds in the release benchmark.

### Removed

- Removed the Chrome extension, Chrome Web Store assets and publishing automation. Distribution
  now focuses on the bundled VS Code extension.

## [1.20.1] - 2026-07-30

### Added

- Added `scripts/release.sh`, a one-command release driver covering `RELEASING.md`
  steps 1-6: preflight, version bump, changelog heading, green gate, extension
  packaging, release commit, tag, and push. `--dry-run` prints the plan without
  touching anything, and `--via-ci` dispatches the Release workflow instead of pushing
  a tag, for credentials that cannot create tag refs.

### Fixed

- A `workflow_dispatch` run of the Release workflow now produces the same artifacts as
  a tag push. The Docker image and the cross-platform release binaries were gated on
  `github.event_name == 'push'`, so a dispatched release silently shipped without them.
- Parsed and formatted Snowflake's parenthesized pipe body variant
  (`CREATE PIPE … AS (COPY INTO …)`) structurally, preserving the wrapper while laying
  out the inner `FROM` and COPY options instead of reporting parse errors and replaying
  the body unchanged.
- Allowed extension packaging with distribution-provided Rust wasm targets when `rustup`
  is not installed, while still failing clearly when `wasm32-unknown-unknown` is absent.

## [1.20.0] - 2026-07-29

### Added

- Modeled Snowpipe DDL. `CREATE [OR REPLACE] PIPE <name> <properties> AS COPY INTO …` is now an
  object DDL like `CREATE TASK`/`CREATE STREAM`: each property lands on its own line and the
  `COPY INTO` body is parsed structurally, so its `FROM` and option clauses lay out instead of
  collapsing the whole statement onto one line. `ALTER PIPE` joins the structured ALTER kinds, and
  `AUTO_INGEST` / `AWS_SNS_TOPIC` / `INTEGRATION` up-case in key position.

### Fixed

- Formatted a `COPY INTO <table> (<columns>)` target structurally instead of replaying it verbatim,
  so a wide load column list wraps to the line width rather than keeping the indentation of the
  input.
- Kept the space between a `@stage/path` reference and the staged-file arguments that follow it
  (`FROM @s/in/ (FILE_FORMAT => ff)`); the arguments are not a call on the path, so they no longer
  hug it.
- Kept a qualified option/property value on its property line. `ERROR_INTEGRATION =
  ops.notification_int`, `WAREHOUSE = db.sch.wh`, and `FILE_FORMAT = db.sch.ff` were split at every
  `.` and stacked one segment per line, because each `.` and name counted as its own property.

## [1.19.0] - 2026-07-27

### Added

- Added an attributed external-grammar oracle report for grammars-v4 Snowflake examples, Apache
  Spark SQL tests/rules, and sqlfluff Snowflake/Databricks keywords/segments. The weekly Corpus
  workflow now sparse-checks out current upstream heads, runs Snowflake and Databricks conformance
  corpora, and uploads revision-stamped checklists without treating them as parser-generator input.

### Fixed

- Preserved Databricks/Spark `CREATE TABLE` property order when `USING` is followed by `COMMENT` or
  a `CLUSTERED BY (...) [SORTED BY (...)] INTO n BUCKETS` specification, as detected by the new
  upstream Spark corpus oracle.

## [1.18.0] - 2026-07-26

### Added

- Rebuilt the VS Code TextMate grammar around the official Snowflake reference material, replacing
  the single flat keyword scope with differentiated scopes: control-flow keywords
  (`keyword.control`), `TRUE`/`FALSE`/`NULL` constants (`constant.language`), Snowflake Scripting
  status variables such as `SQLROWCOUNT` (`variable.language`), built-in exceptions
  (`STATEMENT_ERROR`, `EXPRESSION_ERROR`), and the 900 built-in functions documented in the
  Snowflake "All functions" reference (`support.function.builtin`), with a generic
  function-call fallback for UDFs.
- Highlighted `LANGUAGE SQL`, `EXECUTE IMMEDIATE`, and `AS $$` routine bodies as Snowflake SQL
  instead of one opaque dollar-quoted string, and fenced `LANGUAGE PYTHON` / `JAVA` / `SCALA`
  bodies as embedded Python/Java/Scala the way `LANGUAGE JAVASCRIPT` bodies already were.
- Completed the type list from the official data-type summary (`SMALLINT`, `TINYINT`, `BYTEINT`,
  `FLOAT4`, `FLOAT8`, `DOUBLE PRECISION`, `CHARACTER`, `NCHAR`, `NVARCHAR`, `NVARCHAR2`,
  `VARBINARY`, `DECFLOAT`, `FILE`, `UUID`) plus the Snowflake Scripting declaration types
  `CURSOR` and `RESULTSET`, and added missing DDL/clause keywords (`DATABASE`, `SCHEMA`, `STAGE`,
  `STREAM`, `TASK` object words, `ASOF`/`MATCH_CONDITION`, `EXCLUDE`, `AT`/`BEFORE`/`CHANGES`
  time travel, `BREAK`/`CONTINUE`/`EXIT`/`ITERATE`/`RAISE` scripting words, and more).
- Named the object created, altered, or dropped by DDL statements with an `entity.name` scope so
  `CREATE OR REPLACE PROCEDURE db.schema.proc` visibly highlights the procedure name.

### Changed

- Extended the shared built-in type table (`BUILTIN_TYPE_WORDS`) with the thirteen additional
  official Snowflake type words, so LSP completions, the lexical highlighter, and the Tree-sitter
  grammar recognize them everywhere the original set was recognized; the Tree-sitter parser was
  regenerated (tree-sitter-cli 0.26.11) and its corpus updated accordingly.

## [1.17.2] - 2026-07-22

### Fixed

- Fixed crates.io packaging for the CLI, LSP, and Wasm crates by keeping their private test-fixture
  dependency path-only, and added CI/release validation to prevent private workspace crates from
  leaking into published manifests again.

## [1.17.1] - 2026-07-21

### Fixed

- Hardened the generic token walker against eight additional compound-operator boundary fusions,
  preserving the original token sequence when adjacent `=`, `<`, `>`, `->`, `|`, or `!` tokens
  could otherwise be re-lexed as a different multi-character operator.

## [1.17.0] - 2026-07-21

### Added

- Recognized `${ ... }` template-substitution placeholders as first-class tokens, so SQL embedded
  in a host language now formats and highlights cleanly: a JavaScript template literal
  (`` `SELECT ${cfg.col} FROM ${cfg.t}` ``) or a Databricks / Spark / dbt `${var}` substitution.
  The lexer keeps each placeholder as one atomic token, balancing nested braces and skipping quoted
  `}` and nested template literals so `SELECT ${ fn({a: 1}, '}') }` stays intact; the parser accepts
  a placeholder wherever a name or value can appear; the formatter lays the statement out normally
  while preserving the placeholder verbatim; and the lexical highlighter, TextMate grammar, and
  Tree-sitter grammar colour it as a parameter (with nine new lexer/parser/formatter/highlight cases
  and four Tree-sitter corpus cases).

## [1.16.2] - 2026-07-19

### Changed

- Centralized Chrome extension, docs playground, and store-demo typography and repeated visual
  values in namespaced CSS custom properties; the store-asset validator now prevents consumers
  from bypassing the shared font tokens.
- Updated the bundled VS Code language client to 10.1.0, aligned the extension's minimum VS Code
  version to 1.91.0, and refreshed the Rust lockfile for serde 1.0.229 and cc 1.3.0.

## [1.16.1] - 2026-07-18

### Added

- Added end-to-end LSP stdio coverage for initialization, diagnostics, document lifecycle,
  formatting, hover, symbols, semantic tokens, configuration changes, and clean shutdown; expanded
  the raw WebAssembly ABI tests and added 24 Tree-sitter corpus cases across six statement
  families (#81).
- Added a strict realistic JavaScript-procedure regression fixture and exercised its exact output
  through the formatter API, CLI, LSP stdio server, raw WebAssembly ABI, bundled VS Code provider,
  and the VS Code TextMate tokenization engine.
- Added a CI gate that builds the VS Code WebAssembly artifact and JavaScript bundle, runs the
  editor integration tests, packages a VSIX, and inspects the archive contents.

### Changed

- Bundled the VS Code extension and `vscode-languageclient` into one `dist/extension.js`; VSIX
  packages now contain 12 files instead of hundreds of transitive `node_modules` files, and a
  package validator prevents dependency trees from returning.
- Reused routine bodies prepared by the trailing-whitespace safety pass during lowering, avoiding
  a second embedded-formatter run; the realistic JavaScript-procedure benchmark improved by about
  31% on the development machine.
- Measured multiline embedded bodies by their final line instead of their full byte length, so a
  short routine signature stays inline when it fits the configured line width.

### Fixed

- Preserved the token boundary between unary `-` and `>=` in lenient statements; a minimized
  property-test regression had previously fused them into `->=`, breaking idempotency.
- Allowed supported embedded-language formatters to normalize whitespace-only lines inside
  multiline routine bodies instead of silently returning the entire SQL document unchanged.
- Injected VS Code's JavaScript grammar inside `LANGUAGE JAVASCRIPT ... $$ ... $$` routine bodies,
  including multiline headers, instead of coloring the whole body as a dollar-quoted SQL string.

## [1.16.0] - 2026-07-18

### Added

- Structured parsing and formatting for the common `ALTER TABLE / VIEW / SESSION / WAREHOUSE /
  TASK` (plus SCHEMA / DATABASE / MATERIALIZED VIEW / DYNAMIC TABLE) statements: the object head
  and each action clause (`ADD/DROP/RENAME COLUMN`, `RENAME TO`, `SET`/`UNSET`,
  `SUSPEND`/`RESUME`, `SWAP WITH`, …) are now CST nodes, so multiple actions stack one per line
  and `ALTER SESSION SET` property lists wrap with proper keyword casing; unmodeled ALTER kinds
  keep the lossless lenient token run.
- Added an opt-in LSP client to the VS Code extension (#82): with `sqlDialectFmt.lsp.enabled` set
  and the `sql-dialect-fmt-lsp` binary installed (`sqlDialectFmt.lsp.path` or `PATH`),
  `snowflake-sql` documents get lint diagnostics, hover, completion, semantic tokens, document
  symbols, folding, and on-type formatting, and the server takes over formatting from the bundled
  WebAssembly engine; when the binary is missing the extension logs and falls back to wasm-only,
  so the Marketplace package keeps working offline with no external dependency.

### Changed

- Structured the bundled Tree-sitter grammar with coarse statement-kind nodes
  (`select_statement`, `insert_statement`, `create_statement`, ..., with a lenient `statement`
  fallback), improving editor folding, outlines, and text objects while keeping the tolerant
  token-run parsing unchanged.

## [1.15.0] - 2026-07-18

### Added

- Added spec-driven rich hover (#92): keywords, clauses, and other constructs tracked in
  `spec/seed/features.json` now hover with their syntax, GA/Preview status, parser coverage, and a
  Snowflake docs link — including multi-word phrases such as `GROUP BY` or `LEFT OUTER JOIN`, and
  `CREATE OR REPLACE ...` / `IS NOT NULL` forms.
- Added `spec/seed/functions.json`, a curated function signature table (109 common Snowflake
  functions), and hover for function calls: signature, return type, summary, and docs link.
  Qualified names such as `SNOWFLAKE.CORTEX.SENTIMENT` and parenthesis-free context functions such
  as `CURRENT_TIMESTAMP` are recognized.
- Added `scripts/generate-hover-tables.py`, which generates the hover tables from the spec seeds
  into `crates/sql-dialect-fmt-hover/src/generated.rs`; CI fails when the file is out of sync.
- Added `textDocument/onTypeFormatting` to the language server: typing `;` or a newline reformats
  the statement that just ended, using the same statement-level range formatting engine, and leaves
  already formatted statements untouched.
- Added four lint rules, each individually toggleable and suppressible with
  `-- sql-dialect-fmt: disable-next-line SDFxxx`: `DELETE` without `WHERE` (SDF004), `UPDATE`
  without `WHERE` (SDF005), comma join in `FROM` — implicit cross join, with the Snowflake
  `, LATERAL ...` / `, TABLE(...)` idioms exempt (SDF006), and `ORDER BY` ordinal (SDF007).
- Added a CLI `--lint` flag that lints inputs instead of formatting them, printing findings as
  `path:line:col: SDFxxx message` (1-based) and exiting `1` when any exist; it honors `--dialect`
  and `sql-dialect-fmt.toml` dialect discovery.
- Added Neovim (`editors/nvim`, filetype + LSP plugin), Zed (`editors/zed`, dev-installable
  extension), and Helix (`editors/helix`, documented `languages.toml` snippet) packaging for the
  `sql-dialect-fmt-lsp` language server and the bundled tree-sitter grammar.

### Changed

- Split the formatter's SQL lowering module into focused query/DML/DDL/scripting/expression
  submodules so the statement-family rules no longer live in one large file.
- Split the parser grammar module into focused per-family submodules (queries, expressions, DDL,
  access control, COPY INTO, scripting, MATCH_RECOGNIZE) so the grammar no longer lives in one
  large file.
- Extracted the lint engine into a published, LSP-independent `sql-dialect-fmt-lint` crate
  (byte-ranged diagnostics; publishes after `parser`, before the CLI and LSP crates). The LSP
  crate keeps its public lint API (`LintOptions`, `LintCode`, `diagnostic_lint_code`, …) as a
  thin adapter over the new crate.

## [1.14.0] - 2026-07-16

### Added

- Added a local document and selection formatter to the VS Code extension, powered by the bundled
  `sql-dialect-fmt` WebAssembly engine, so **Format Document**, **Format Selection**, and
  `editor.formatOnSave` work with no external binary and no network access.
- Added `sqlDialectFmt.dialect`, `sqlDialectFmt.lineWidth`, `sqlDialectFmt.indentWidth`, and
  `sqlDialectFmt.uppercaseKeywords` settings to the VS Code extension.
- Added `sql-dialect-fmt.toml` discovery to the language server, which now layers configuration as
  defaults → `sql-dialect-fmt.toml` → editor settings, so an editor formats consistently with CI.
- Added `sql-dialect-fmt-config`, a published crate holding the shared `sql-dialect-fmt.toml`
  model and discovery used by both the CLI and the language server.
- Added statement-level range formatting: `sql_dialect_fmt_formatter::format_range` reformats only
  the statements intersecting a byte range and leaves the rest of the document byte-identical,
  preserving leading blank lines and same-line trailing comments.
- Added `textDocument/rangeFormatting` to the language server, backing **Format Selection** in
  LSP-driven editors.
- Added a CLI `--range START:END` flag that reformats only the statements intersecting a byte
  range when reading from stdin.

### Changed

- Added `sql-dialect-fmt-config` to the ordered crates.io publish list and the version updater, so
  releases publish it before the dependent CLI and LSP crates.

## [1.13.0] - 2026-07-11

### Added

- Added complete Chrome Web Store artwork: 128×128 icon, two 1280×800 product screenshots,
  440×280 promo tile, optional 1400×560 marquee, YouTube-ready demo video and thumbnail.
- Added a copy/paste Chrome review submission sheet, asset provenance, and CI validation for image
  dimensions, alpha channels, manifest references, privacy copy, and video encoding.
- Added a VS Code Marketplace icon and accurate Snowflake SQL highlighting screenshot.

### Changed

- Reworked the VS Code Marketplace README and changelog around user-facing features, setup,
  support, and the extension's static/no-telemetry behavior.
- Documented Databricks access and `chrome.storage.sync` formatter preferences in the privacy
  policy and Chrome review permission justifications.
- Updated initial store upload and workflow examples to v1.13.0 and packaged Chrome runtime icons.

## [1.12.1] - 2026-07-11

### Fixed

- Fixed crates.io index polling so it queries the exact published crate/version instead of an
  invalid temporary Cargo package.
- Excluded unpublished internal test helpers from published crate metadata, allowing dependent
  workspace crates to pass `cargo publish` verification.

## [1.12.0] - 2026-07-11

### Added

- Added redacting publication credential preflight checks and a helper that configures the
  crates.io token and tag-triggered GitHub Actions publication.
- Added isolated CI coverage and char-literal regressions for the opt-in Java/Scala brace-aware
  embedded formatter.

### Changed

- Made ordered crates.io publishing resumable by skipping crate versions that are already
  published, so a partially completed release can be retried safely.
- Documented first publication and subsequent Marketplace, Web Store, and crates.io update flows.

## [1.11.0] - 2026-07-10

### Added

- Structured unambiguous `CREATE ... AS <query>` bodies for object kinds without a specialized
  grammar, while leaving non-query `AS (...)` surfaces lossless and verbatim.
- Added dedicated CST nodes for routine `RETURNS <type>` and `LANGUAGE <language>` clauses.

### Changed

- Added CI coverage for minimal, JavaScript-only, and Python-only formatter feature sets, including
  dependency-tree checks that keep disabled Biome/Ruff formatter graphs out of each build.

### Fixed

- Increased bounded parser lookahead headroom so broad statement dispatch cannot trip the progress
  guard on malformed token sequences; the minimized regression remains covered by proptest.

## [1.10.0] - 2026-07-10

### Added

- Structured Snowflake `PUT`, `GET`, `LIST`, and `REMOVE` stage file operations, including
  contextual command/option casing and lossless local `file://` locations.
- Modeled `FINAL` and `RUNNING` window semantics on `MATCH_RECOGNIZE` measure items.

### Fixed

- Kept `//` inside unquoted Snowflake `file://` locations from being lexed as a line comment.

## [1.9.0] - 2026-07-10

### Added

- Added formatter Cargo features for embedded language formatting:
  `embedded-javascript`, `embedded-python`, the default aggregate `external-formatters`, and the
  opt-in `embedded-brace-formatters`.

### Changed

- Made the Biome/Ruff formatter dependency graph optional; `sql-dialect-fmt-formatter` now builds
  without those dependencies under `--no-default-features`.
- Made the simple Java/Scala brace-aware embedded body formatter opt-in. Java/Scala bodies are
  preserved verbatim by default unless `embedded-brace-formatters` is enabled.

## [1.8.0] - 2026-07-10

### Changed

- Preserved statement grouping in the formatter: adjacent statements stay adjacent, while one or
  more source blank lines are retained as a single blank line.
- Formatted `EXECUTE IMMEDIATE $$...$$` bodies as embedded SQL/Snowflake Scripting when they parse
  cleanly, with the existing verbatim fallback for unsupported bodies.

## [1.7.1] - 2026-07-10

### Changed

- Archived the stale `HANDOFF.md` snapshot and replaced it with current restart,
  validation, release, and source-of-truth guidance.
- Updated the roadmap status summary to reflect the current release lane and issue-based follow-up
  tracking.

## [1.7.0] - 2026-07-10

### Changed

- Centralized built-in type and keyword list consumption through the syntax crate for highlighter
  and LSP completions, and added TextMate/tree-sitter synchronization tests.
- Brought the bundled tree-sitter keyword table back in sync with the syntax keyword table.

## [1.6.1] - 2026-07-10

### Changed

- Split the hover crate into focused scan/data modules so token scanning, static hover tables, and
  object-hover logic no longer live in one large file.

## [1.6.0] - 2026-07-10

### Added

- Added LSP `textDocument/codeAction` quick fixes for lint diagnostics, starting with suppression
  comments such as `-- sql-dialect-fmt: disable-next-line SDF001`.

### Changed

- Moved LSP lint rules into a dedicated trait-based `lint` module with shared rule-code helpers,
  keeping diagnostics and quick fixes on the same `SDF001`-`SDF003` contract.

## [1.5.0] - 2026-07-10

### Added

- Added LSP `textDocument/documentSymbol` support for top-level SQL statement outlines.
- Added LSP `textDocument/completion` support for SQL keywords, Snowflake-style data types, and
  common statement snippets.
- Added LSP semantic token range support and advertised full/delta semantic token requests with
  stable result ids.

### Changed

- LSP lint diagnostics now include stable rule codes (`SDF001`-`SDF003`) and configurable lint
  settings for enabling rules and tuning the large `IN (...)` list threshold.

## [1.4.0] - 2026-07-09

### Added

- Added formatter keyword casing modes (`upper`, `lower`, `preserve`) and line-ending modes
  (`lf`, `crlf`, `auto`) across the API, CLI flags, and `sql-dialect-fmt.toml`.
- Added formatter off/on region directives (`-- sql-dialect-fmt: off/on`, `-- snowfmt: off/on`,
  and `-- fmt: off/on`) so intentionally hand-written SQL can be preserved verbatim.
- Added LSP support for `positionEncoding` negotiation, UTF-8 ranges, formatting options, and
  initialization / `workspace/didChangeConfiguration` settings.

### Changed

- Structured more Databricks SQL, including `<=>`, raw/hex prefixed strings, `DISTRIBUTE BY`,
  `SORT BY`, `CLUSTER BY`, Delta `RESTORE`, `ANALYZE TABLE`, `MSCK REPAIR TABLE`, and
  `CREATE TABLE [SHALLOW|DEEP] CLONE`.
- Structured Snowflake `COPY INTO` stage locations as `STAGE_REF` nodes inside `COPY_LOCATION`
  without swallowing following `FROM` clauses after trailing stage-path slashes.

### Fixed

- Made embedded SQL routine bodies format with the active dialect instead of falling back to the
  default Snowflake lexer/parser.
- Kept Databricks from treating Snowflake-style `//` as a line comment.

## [1.3.0] - 2026-07-09

### Added

- Added a release version updater (`scripts/update-version.py`) that keeps workspace, lockfile,
  extension, Homebrew, README, and docs-site version references in sync.
- Enabled Databricks SQL scripting compound blocks, including `BEGIN [NOT] ATOMIC`, in the parser
  and formatter.

### Changed

- Structured Snowflake time-travel and sampling clauses so contextual words inside those clauses
  are keyword-cased consistently.
- Hid the unused Doc composition layer from public docs while keeping it available for internal
  use and compatibility.

### Fixed

- Upper-cased recognized keywords in lenient statements such as `ALTER`, `SHOW`, and scripting
  declaration runs.
- Prevented comments immediately before synthesized closing delimiters from forcing whole-statement
  verbatim fallback.
- Wrapped long `WHERE` / `JOIN ON` logical chains and long `OVER (...)` window specs using the
  formatter's line-width-aware Doc layout.
- Reused one parser pass for CLI diagnostics and formatting on text inputs.

## [1.2.3] - 2026-07-08

### Fixed

- Limited the GHCR release image to `linux/amd64` so Docker publishing completes without the slow
  QEMU arm64 source build.

## [1.2.2] - 2026-07-08

### Fixed

- Removed the one-time GitHub Pages enablement flag from the docs workflow after provisioning the
  Pages site for GitHub Actions deployment.

## [1.2.1] - 2026-07-08

### Fixed

- Enabled GitHub Pages from the docs workflow on non-PR runs so the mdBook site can be
  provisioned and deployed by CI.

## [1.2.0] - 2026-07-08

### Added

- Added cargo-fuzz targets for lexer round-trip, parser losslessness, and formatter idempotency,
  with a scheduled/manual workflow that uploads crash artifacts.
- Added an mdBook documentation site with a browser WASM playground and GitHub Pages deployment
  workflow.
- Added a Homebrew formula so this repository can be used directly as a tap.

## [1.1.0] - 2026-07-08

### Added

- Added CLI `--diff`, `--stdin-filepath`, and directory exclude handling for safer CI usage.
- Added a Chrome extension options page backed by `chrome.storage.sync` for dialect, line width,
  indent width, and keyword casing.
- Added Databricks browser host coverage for the Chrome extension.
- Added an explicit WASM dialect API and wired the Chrome extension to pass Snowflake/Databricks
  mode through to the formatter.
- Added pre-commit hooks, a composite GitHub Action, cargo-binstall metadata, and a Docker/GHCR
  release path for CI-oriented distribution.
- Added CI gates for rustdoc warnings and formatter benchmark smoke runs.
- Added MSRV, wasm, dependency-audit, and coverage workflow coverage.

### Changed

- Improved CLI file processing by reusing decoded input for diagnostics and formatting, and by
  caching config resolution per directory during parallel runs.
- Kept the Chrome extension's Monaco editor tracking alive for delayed editor loads.
- Centralized internal crate dependency versions in `[workspace.dependencies]`.
- Made tag-push extension packaging/publishing part of the Release workflow, leaving the extension
  workflow for manual package/publish runs.
- Split corpus CI behavior so PR/push uses the committed sample and scheduled/manual runs may use
  the configured external corpus URL.
- Switched the project license metadata to `0BSD`.

### Fixed

- Fixed several formatter/parser edge cases from post-1.0 work, including malformed delimiters,
  adjacent operator boundaries, directive-comment source reuse, and formatter width measurement.

## [1.0.0] - 2026-06-27

This is the first release line of **sql-dialect-fmt**, a Rust toolchain for formatting and
highlighting Snowflake SQL and Databricks SQL. The format is mechanically **lossless and idempotent**:
unparseable input passes through unchanged, significant tokens and comments are
preserved, and `format(format(x)) == format(x)`.

### Added

- **Lossless lexer** (`sql-dialect-fmt-lexer`): hand-written, error-resilient tokenizer
  covering Snowflake operators (`|>`, `->>`, `::`, `$$…$$` dollar-quoted bodies),
  all three comment styles, and string escapes; byte-exact round-trip.
- **Error-resilient parser** (`sql-dialect-fmt-parser`): event-based recursive-descent
  parser producing a lossless `rowan` CST. Never panics, never fails.
  - SELECT pipeline, `JOIN` / `ORDER BY` / `GROUP BY`, `CASE`, subqueries / CTEs,
    set operations.
  - Aggregate `DISTINCT`, `WITHIN GROUP`, `PIVOT` / `UNPIVOT`,
    `GROUPING SETS` / `CUBE` / `ROLLUP`, `LATERAL FLATTEN` / table functions /
    named arguments, `MATCH_RECOGNIZE`, `ASOF JOIN`, time-travel `AT` / `BEFORE`,
    `IS [NOT] DISTINCT FROM`, `FROM VALUES`, quantified comparisons, nested `WITH`.
  - DML: `INSERT` (single / `OVERWRITE` / `ALL` / `FIRST`), `UPDATE`, `DELETE`,
    `MERGE`.
  - DDL: `CREATE TABLE` / `VIEW` / CTAS, `DROP`, lenient `ALTER`,
    `CREATE PROCEDURE` / `FUNCTION` skeletons with verbatim `$$…$$` bodies.
  - `COPY INTO` (load / unload, stage paths preserved verbatim).
  - Databricks dialect slice: backtick identifiers, `LATERAL VIEW`, Delta table
    options, `VERSION` / `TIMESTAMP AS OF`, and higher-order-function lambdas.
- **Formatter** (`sql-dialect-fmt-formatter`): generic Wadler/Prettier-style Doc IR engine
  with a width-aware printer, plus Snowflake formatting rules built on the CST.
  Headline feature: **magic trailing comma**. Real comment attachment
  (leading / trailing / dangling). East Asian Width aware line measurement.
- **Highlighter** (`sql-dialect-fmt-highlight`): lexical token classification
  (keyword / type / string / comment / operator / variable) with byte ranges.
- **Hover** (`sql-dialect-fmt-hover`): editor-ready hover text for Snowflake types,
  procedures, and tasks.
- **Syntax core** (`sql-dialect-fmt-syntax`): `SyntaxKind`, keyword recognition, and the
  `rowan` language definition shared across the toolchain.
- **Encoding** (`sql-dialect-fmt-encoding`): byte-to-text decoding/re-encoding helpers so
  the CLI preserves the input's original encoding and line endings.
- **CLI** (`sql-dialect-fmt`): the `sql-dialect-fmt` binary with `--write`, `--check`,
  stdin/stdout, `--dialect`, and `--line-width` / `--indent-width` / `--no-uppercase`
  options.
- **LSP** (`sql-dialect-fmt-lsp`): Language Server providing formatting, semantic tokens,
  diagnostics, hover, folding ranges, and first-pass lint warnings over stdio.
- **Conformance generator** (`scripts/conformance-report.py`): mines `.sql` files and SQL
  fenced blocks from local paths or archives, then runs the external corpus harness and emits
  a parser/formatter conformance report.
- **Distribution packages**: GitHub Release assets for the CLI binary, Snowsight Chrome
  extension zip, and VS Code VSIX, plus manual Marketplace/Web Store publish workflow gates.

### Notes

- `sql-dialect-fmt-tree-sitter`, `sql-dialect-fmt-test-fixtures`, and `sql-dialect-fmt-test-support` are
  internal crates and are **not published** to crates.io.

[Unreleased]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.30.0...HEAD
[1.30.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.29.2...v1.30.0
[1.29.2]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.29.1...v1.29.2
[1.29.1]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.29.0...v1.29.1
[1.29.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.28.0...v1.29.0
[1.28.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.27.0...v1.28.0
[1.27.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.26.0...v1.27.0
[1.26.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.25.0...v1.26.0
[1.25.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.24.0...v1.25.0
[1.24.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.23.0...v1.24.0
[1.23.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.22.3...v1.23.0
[1.22.3]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.22.2...v1.22.3
[1.22.2]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.22.1...v1.22.2
[1.22.1]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.22.0...v1.22.1
[1.22.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.21.0...v1.22.0
[1.21.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.20.1...v1.21.0
[1.20.1]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.20.0...v1.20.1
[1.20.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.19.0...v1.20.0
[1.19.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.18.0...v1.19.0
[1.18.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.17.2...v1.18.0
[1.17.2]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.17.1...v1.17.2
[1.17.1]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.17.0...v1.17.1
[1.17.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.16.2...v1.17.0
[1.16.2]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.16.1...v1.16.2
[1.16.1]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.16.0...v1.16.1
[1.16.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.15.0...v1.16.0
[1.15.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.14.0...v1.15.0
[1.14.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.13.0...v1.14.0
[1.13.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.12.1...v1.13.0
[1.12.1]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.12.0...v1.12.1
[1.12.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.11.0...v1.12.0
[1.11.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.10.0...v1.11.0
[1.10.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.9.0...v1.10.0
[1.9.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.8.0...v1.9.0
[1.8.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.7.1...v1.8.0
[1.7.1]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.7.0...v1.7.1
[1.7.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.6.1...v1.7.0
[1.6.1]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.6.0...v1.6.1
[1.6.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.5.0...v1.6.0
[1.5.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.4.0...v1.5.0
[1.4.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.2.3...v1.3.0
[1.2.3]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.2.2...v1.2.3
[1.2.2]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.2.1...v1.2.2
[1.2.1]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/hjosugi/sql-dialect-fmt/compare/v0.1.0...v1.0.0
