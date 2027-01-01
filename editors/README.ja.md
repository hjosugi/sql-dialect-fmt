<!-- i18n: language-switcher -->
[English](https://github.com/hjosugi/sql-dialect-fmt/blob/main/editors/README.md) |
[日本語](https://github.com/hjosugi/sql-dialect-fmt/blob/main/editors/README.ja.md)

# Snowflake SQL

保存するたび、CI の検査と同じ形に SQL を整えます。Snowflake SQL（ほか 20 方言）の整形と構文ハイライトを手元の
マシンだけで行い、チームの `sql-dialect-fmt.toml` に従います。

![Snowflake SQL構文ハイライト](https://raw.githubusercontent.com/hjosugi/sql-dialect-fmt/main/editors/images/syntax-highlighting.png)

## はじめる

1. 拡張機能を入れて、`.sql`・`.snowsql`・`.sfsql` のファイルを開きます。
2. **Format Document**（`Shift+Alt+F`、Linux は `Ctrl+Shift+I`）または **Format Selection** を実行します。
   選択範囲の整形は、選択が触れる文全体を整えます。
3. 保存するたびに整形するには、設定に次を追加します。

```json
"[snowflake-sql]": {
  "editor.defaultFormatter": "sql-dialect-fmt.snowflake-sql-sql-dialect-fmt",
  "editor.formatOnSave": true
}
```

プロジェクト全体をまとめて整えるには、
[コマンドライン版](https://github.com/hjosugi/sql-dialect-fmt#install)で `sql-dialect-fmt --write .` を実行します。

### チームで書式をそろえる

プロジェクトの一番上に `sql-dialect-fmt.toml` を置きます。

```toml
indent_width = 4
keyword_case = "lower"
exclude = ["vendor/**"]
```

このファイルより下の SQL は、書式をこのファイルが決めます。エディタの結果がコマンドラインや CI と同じになります。
拡張機能の書式設定は使いません（ファイルに `dialect` がないときの `dialect` と、`useEditorIndentation` は除きます）。
`exclude` に一致するファイルは整形しません。

## 整形されないとき

意味を変えないと確かめられない箇所は書き換えません。その場所に下線を引き、**問題**にも出します。

- **構文エラー**があると、ファイル全体をそのまま残します。直すか、その文を書いたまま残します。

  ```sql
  -- fmt: off
  select   hand_aligned   from t;
  -- fmt: on
  ```

- **整形できないルーチン本体や文**はそこだけを残し、ほかは整形します。
- **Snowflake ではない場合**は、右下の言語モードをその方言にするか、プロジェクトのファイルか設定で `dialect` を指定します。

## できること

- ドキュメントと選択範囲の整形（CLI と同じエンジン、オフライン）
- キーワード、データ型、Snowflake の組み込み関数、オブジェクト名、変数（`$1`・`$name`・`:name`・`?`）、
  ステージ参照（`@stage`・`@~`・`@%table`）のハイライト
- `$$ ... $$` のルーチン本体を SQL・JavaScript・Python・Java・Scala としてハイライト
- 任意の[言語サーバー](#言語サーバーオプション)で lint の警告、ホバー、補完、アウトライン

## 設定

| 設定 | `sql-dialect-fmt.toml` のキー | 既定値 | 説明 |
| --- | --- | --- | --- |
| `sqlDialectFmt.dialect` | `dialect` | 空 | SQL 方言。空ならファイルの言語モードに従う（`.sql` は Snowflake）。 |
| `sqlDialectFmt.lineWidth` | `line_width` | `80` | 折り返しの目安にする行幅。 |
| `sqlDialectFmt.indentWidth` | `indent_width` | `2` | 字下げ 1 段の空白の数。 |
| `sqlDialectFmt.useEditorIndentation` | | `false` | エディタの `tabSize` で字下げする（プロジェクトのファイルより優先）。 |
| `sqlDialectFmt.keywordCase` | `keyword_case` | `upper` | キーワードを `upper`・`lower`・`preserve` にする。 |
| `sqlDialectFmt.selectItemLayout` | `select_item_layout` | `vertical` | SELECT の項目を 1 行に 1 つ。`auto` なら行幅で判断。 |
| `sqlDialectFmt.commaStyle` | `comma_style` | `trailing` | 折り返すときのカンマの位置 `trailing`・`leading`。 |
| `sqlDialectFmt.lineEnding` | `line_ending` | `auto` | ファイルの改行を保つ。または `lf`・`crlf`。 |
| `sqlDialectFmt.lsp.enabled` | | `false` | 言語サーバー `sql-dialect-fmt-lsp` を使う（下記）。 |
| `sqlDialectFmt.lsp.path` | | `""` | `sql-dialect-fmt-lsp` の場所。空なら `PATH` から探す。 |

## 言語サーバー（オプション）

整形とハイライトには、ほかに何も要りません。lint の警告、ホバーの説明、補完、セマンティックハイライト、
アウトライン、折りたたみ、入力中の整形が欲しい場合は、言語サーバー
[`sql-dialect-fmt-lsp`](https://crates.io/crates/sql-dialect-fmt-lsp) も使えます。

1. [Rust](https://rustup.rs) を入れて `cargo install sql-dialect-fmt-lsp` を実行します。
2. `"sqlDialectFmt.lsp.enabled": true` を設定します。`PATH` にない場合は `sqlDialectFmt.lsp.path` で場所を指定します。

サーバーの実行中は整形もサーバーが受け持ち、上と同じ決まりに従います。書いたまま残した箇所は出力の
**sql-dialect-fmt** に出ます。有効にしても見つからない、または起動できない場合は、理由を警告して内蔵の整形を使います。
`sqlDialectFmt.lint.*` で警告を個別に切り替えられます。

この拡張機能は SQL を実行せず、アカウントにも接続しません。

## プライバシー

この拡張機能は、テレメトリーや分析を実行せず、ネットワークリクエストを行わず、リモートフォーマッティングも行いません。フォーマットはバンドルされた WebAssembly モジュールによってローカルで実行され、SQL がマシンの外に出ることはありません。この拡張機能が提供するのは、静的な言語設定、TextMate文法、ローカルフォーマッタ、そして — オプトインした場合のみ — 同じくマシン上で完結するローカル `sql-dialect-fmt-lsp` プロセスのクライアントです。[プライバシーポリシー](https://github.com/hjosugi/sql-dialect-fmt/blob/main/docs/PRIVACY.md)を参照してください。

## その他のエディタ

このディレクトリには他のエディタ向けの統合もあります。いずれも同じ `sql-dialect-fmt-lsp`
言語サーバー（`cargo install sql-dialect-fmt-lsp`）で動作します：

- [`nvim/`](https://github.com/hjosugi/sql-dialect-fmt/tree/main/editors/nvim) — 小さな Neovim プラグイン：`snowflake-sql` ファイルタイプ、LSP セットアップ、
  および CLI ベースのフォーマット用 conform.nvim / null-ls レシピ。
- [`zed/`](https://github.com/hjosugi/sql-dialect-fmt/tree/main/editors/zed) — 保留中の Tree-sitter source に依存する Zed integration。
- [`helix/`](https://github.com/hjosugi/sql-dialect-fmt/tree/main/editors/helix) — Helix 用のドキュメント化された `languages.toml` スニペット
  （プラグインシステムなし）。

## サポートとソース

- [問題を報告する](https://github.com/hjosugi/sql-dialect-fmt/issues)
- [ソースコード](https://github.com/hjosugi/sql-dialect-fmt)
- ライセンス: [0BSD](LICENSE.md)
