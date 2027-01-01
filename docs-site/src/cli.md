# CLI Reference

```sh
sql-dialect-fmt [OPTIONS] [PATH ...]
```

With no paths, or with `-`, the CLI reads stdin and writes formatted SQL to stdout. Directory
arguments are searched recursively for `*.sql`, `*.snowsql` and `*.sfsql` files while common
generated directories such as `.git`, `node_modules`, and `target` are skipped.

## Modes

| Mode | Command | Exit behavior |
| --- | --- | --- |
| Print | `sql-dialect-fmt query.sql` | formatted SQL on stdout |
| Write | `sql-dialect-fmt --write query.sql` | rewrites files in place |
| Check | `sql-dialect-fmt --check sql/` | exits `1` if any file would change |
| Diff | `sql-dialect-fmt --check --diff sql/` | prints unified diffs for unformatted files |

`--check` and `--write` exit `2` when a syntax error kept a file from being formatted. Formatting
to stdout passes such input through and exits `0`. To keep part of a file as written, put it
between `-- fmt: off` and `-- fmt: on` lines.

## Options

| Option | Meaning |
| --- | --- |
| `--dialect NAME` | Select the SQL dialect (`snowflake` by default; `--help` lists all). |
| `--line-width N` | Target print width. |
| `--indent-width N` | Spaces per indent level. |
| `--keyword-case upper\|lower\|preserve` | Choose recognized keyword casing. |
| `--select-item-layout auto\|vertical` | Keep short SELECT lists inline or put one item per line. |
| `--comma-style trailing\|leading` | Place commas at the end or start of wrapped list lines. |
| `--line-ending auto\|lf\|crlf` | Preserve or select output line endings. |
| `--no-uppercase` | Deprecated shorthand for preserving keyword casing. |
| `--stdin-filepath PATH` | Use a path for stdin config discovery and diagnostics. |
| `--no-config` | Ignore `sql-dialect-fmt.toml`. |
| `--write` | Rewrite path arguments in place. |
| `--check` | Verify formatting without writing. |
| `--diff` | Show diffs with `--check`. |

## Homebrew

```sh
brew tap hjosugi/sql-dialect-fmt https://github.com/hjosugi/sql-dialect-fmt
brew install sql-dialect-fmt
```

## CI

```yaml
- uses: hjosugi/sql-dialect-fmt@v1.30.0
  with:
    args: "sql/"
```

```sh
docker run --rm -v "$PWD:/work" -w /work ghcr.io/hjosugi/sql-dialect-fmt:1.30.0 --check .
```

## pre-commit

```yaml
repos:
  - repo: https://github.com/hjosugi/sql-dialect-fmt
    rev: v1.30.0
    hooks:
      - id: sql-dialect-fmt
```

Use `sql-dialect-fmt-check` for verification-only hooks.
