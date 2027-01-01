<!-- i18n: language-switcher -->
[English](https://github.com/hjosugi/sql-dialect-fmt/blob/main/editors/README.md) |
[日本語](https://github.com/hjosugi/sql-dialect-fmt/blob/main/editors/README.ja.md)

# Snowflake SQL

保存するたび、CI の検査と同じ形に SQL を整えます。Snowflake SQL（ほか 20 方言）の整形と構文ハイライトを手元の
マシンだけで行い、チームの `sql-dialect-fmt.toml` に従います。

![Snowflake SQL構文ハイライト](https://raw.githubusercontent.com/hjosugi/sql-dialect-fmt/main/editors/images/syntax-highlighting.png)

```sql
-- 整形前
select o.id, c.name, sum(o.total) as total from orders o join customers c on c.id = o.customer_id where o.created_at >= current_date - 7 group by 1, 2;

-- 整形後
SELECT
  o.id,
  c.name,
  sum(o.total) AS total
FROM orders o
JOIN customers c ON c.id = o.customer_id
WHERE o.created_at >= current_date - 7
GROUP BY 1, 2;
```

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

CI が読むのはプロジェクトのファイルだけで、エディタの言語モードや設定は読みません。Snowflake 以外の
SQL は、このファイルに `dialect` を書いてください。

## 整形されないとき

意味を変えないと確かめられない箇所は書き換えません。その場所に下線を引き、直るまで**問題**にも出します。

- **構文エラー**があると、ファイル全体をそのまま残します。直すか、その文を書いたまま残します。

  ```sql
  -- fmt: off
  select   hand_aligned   from t;
  -- fmt: on
  ```

  この 2 行は文の途中にも置けます。そこで文を分けられないときは、文全体を書いたまま残します。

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
| `sqlDialectFmt.linesBetweenQueries` | `lines_between_queries` | 未設定 | 文の間の空行をこの数にそろえる。未設定なら書いたまま（最大 1 行）。 |
| `sqlDialectFmt.logicalOperatorNewline` | `logical_operator_newline` | `before` | 折り返した行の先頭か末尾に `AND`・`OR` を置く。 |
| `sqlDialectFmt.functionCase` | `function_case` | `preserve` | 関数名の大文字・小文字。 |
| `sqlDialectFmt.dataTypeCase` | `data_type_case` | `preserve` | データ型の大文字・小文字。 |
| `sqlDialectFmt.identifierCase` | `identifier_case` | `preserve` | 引用符のない表名・列名の大文字・小文字。 |
| `sqlDialectFmt.expressionWidth` | `expression_width` | 未設定 | 括弧内の並びがこの幅を超えたら折り返す。 |
| `sqlDialectFmt.denseOperators` | `dense_operators` | `false` | 演算子の前後に空白を入れない。 |
| `sqlDialectFmt.newlineBeforeSemicolon` | `newline_before_semicolon` | `false` | `;` を単独の行に置く。 |
| `sqlDialectFmt.useTabs` | `use_tabs` | `false` | タブで字下げする。 |
| `sqlDialectFmt.lineEnding` | `line_ending` | `auto` | ファイルの改行を保つ。または `lf`・`crlf`。 |
| `sqlDialectFmt.lsp.enabled` | | `false` | 言語サーバー `sql-dialect-fmt-lsp` を使う（下記）。 |
| `sqlDialectFmt.lsp.path` | | `""` | `sql-dialect-fmt-lsp` の場所。空なら `PATH` から探す。 |
| `sqlDialectFmt.lint` | | `{}` | 言語サーバーが出す警告: `enabled`、`deleteWithoutWhere`、`updateWithoutWhere`、`commaJoin`、`selectWildcard`、`orderByOrdinal`、`largeInList`、`largeInListThreshold`、`unsupportedEmbeddedLanguage`。 |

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

## サポートとソース

- [問題を報告する](https://github.com/hjosugi/sql-dialect-fmt/issues)
- [ソースコード](https://github.com/hjosugi/sql-dialect-fmt)（[Neovim・Helix・Zed 向けの設定](https://github.com/hjosugi/sql-dialect-fmt/tree/main/editors)もここにあります）
- ライセンス: [0BSD](LICENSE.md)
