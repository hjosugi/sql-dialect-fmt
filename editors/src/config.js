"use strict";

// Canonical dialect names, in the same order as the Rust `Dialect::ALL` (the Wasm ABI index).
const DIALECTS = Object.freeze([
  "snowflake",
  "databricks",
  "spark",
  "bigquery",
  "clickhouse",
  "db2",
  "db2i",
  "duckdb",
  "hive",
  "mariadb",
  "mysql",
  "tidb",
  "n1ql",
  "plsql",
  "postgresql",
  "redshift",
  "singlestoredb",
  "sqlite",
  "sql",
  "transactsql",
  "trino",
]);

// Common aliases accepted in settings, normalized to a canonical dialect name.
const DIALECT_ALIASES = Object.freeze({
  oracle: "plsql",
  "pl/sql": "plsql",
  tsql: "transactsql",
  mssql: "transactsql",
  sqlserver: "transactsql",
  postgres: "postgresql",
  pg: "postgresql",
  presto: "trino",
  couchbase: "n1ql",
  singlestore: "singlestoredb",
  memsql: "singlestoredb",
  maria: "mariadb",
  sqlite3: "sqlite",
  sparksql: "spark",
  bq: "bigquery",
  standard: "sql",
  ansi: "sql",
  generic: "sql",
});

const FORMATTER_DEFAULTS = Object.freeze({
  dialect: "snowflake",
  lineWidth: 80,
  indentWidth: 2,
  keywordCase: "upper",
  dataTypeCase: "preserve",
  functionCase: "preserve",
  identifierCase: "preserve",
  selectItemLayout: "vertical",
  commaStyle: "trailing",
  lineEnding: "auto",
  logicalOperatorNewline: "before",
  denseOperators: false,
  useTabs: false,
  newlineBeforeSemicolon: false,
  linesBetweenQueries: null,
  expressionWidth: null,
});

const EXPLICIT_SCOPES = Object.freeze([
  "globalValue",
  "workspaceValue",
  "workspaceFolderValue",
  "globalLanguageValue",
  "workspaceLanguageValue",
  "workspaceFolderLanguageValue",
]);

// `get()` falls back to the schema default, so only `inspect()` tells what the user set.
function isExplicit(config, key) {
  const inspection = typeof config.inspect === "function" ? config.inspect(key) : null;
  return inspection
    ? EXPLICIT_SCOPES.some((scope) => inspection[scope] !== undefined)
    : config.get(key) !== undefined;
}

// What the language server should layer over `sql-dialect-fmt.toml`: only what the user set.
// Sending the schema defaults too would override every project's config file.
function readExplicitSettings(config) {
  const options = readFormatterOptions(config);
  const settings = Object.fromEntries(
    Object.entries(options).filter(([key]) => isExplicit(config, key)),
  );
  // The empty choice follows the file's language, like leaving it unset.
  if (!String(config.get("dialect") ?? "").trim()) {
    delete settings.dialect;
  }
  // The legacy boolean reaches the server as `keywordCase`.
  if (isExplicit(config, "uppercaseKeywords")) {
    settings.keywordCase = options.keywordCase;
  }
  for (const key of ["useEditorIndentation", "lint"]) {
    if (isExplicit(config, key)) {
      settings[key] = config.get(key);
    }
  }
  return settings;
}

// The `sql-dialect-fmt.toml` spelling of each formatter setting.
const TOML_KEYS = Object.freeze({
  dialect: "dialect",
  lineWidth: "line_width",
  indentWidth: "indent_width",
  keywordCase: "keyword_case",
  dataTypeCase: "data_type_case",
  functionCase: "function_case",
  identifierCase: "identifier_case",
  selectItemLayout: "select_item_layout",
  commaStyle: "comma_style",
  lineEnding: "line_ending",
  logicalOperatorNewline: "logical_operator_newline",
  denseOperators: "dense_operators",
  useTabs: "use_tabs",
  newlineBeforeSemicolon: "newline_before_semicolon",
  linesBetweenQueries: "lines_between_queries",
  expressionWidth: "expression_width",
});

function toToml(settings) {
  return Object.entries(TOML_KEYS)
    .filter(([key]) => settings[key] !== undefined && settings[key] !== null)
    .map(([key, name]) => `${name} = ${JSON.stringify(settings[key])}`)
    .join("\n");
}

/**
 * The configuration layers under (`base`) and over (`user`) the project's `sql-dialect-fmt.toml`.
 *
 * With a project file, it decides the style, so the editor writes what the command line and the
 * rest of the team get; the user's settings only name a dialect the file leaves out. Without one,
 * the user's settings apply. `useEditorIndentation` is an explicit request to differ, either way.
 */
function readLayers(config, editorOptions = {}, languageDialect, hasProject = false) {
  const explicit = readExplicitSettings(config);
  const tabSize = normalizeInteger(editorOptions.tabSize, null);
  const indentation =
    config.get("useEditorIndentation") === true && tabSize ? { indentWidth: tabSize } : {};
  if (hasProject) {
    return {
      base: toToml({ dialect: explicit.dialect ?? languageDialect }),
      user: toToml(indentation),
    };
  }
  return {
    base: toToml({ dialect: languageDialect }),
    user: toToml({ ...explicit, ...indentation }),
  };
}

function readFormatterOptions(config) {
  return {
    dialect: readDialect(config),
    lineWidth: normalizeInteger(
      config.get("lineWidth", FORMATTER_DEFAULTS.lineWidth),
      FORMATTER_DEFAULTS.lineWidth,
    ),
    indentWidth: normalizeInteger(
      config.get("indentWidth", FORMATTER_DEFAULTS.indentWidth),
      FORMATTER_DEFAULTS.indentWidth,
    ),
    keywordCase: readKeywordCase(config),
    dataTypeCase: enumValue(
      config.get("dataTypeCase"),
      ["upper", "lower", "preserve"],
      FORMATTER_DEFAULTS.dataTypeCase,
    ),
    functionCase: enumValue(
      config.get("functionCase"),
      ["upper", "lower", "preserve"],
      FORMATTER_DEFAULTS.functionCase,
    ),
    identifierCase: enumValue(
      config.get("identifierCase"),
      ["upper", "lower", "preserve"],
      FORMATTER_DEFAULTS.identifierCase,
    ),
    selectItemLayout: enumValue(
      config.get("selectItemLayout"),
      ["auto", "vertical"],
      FORMATTER_DEFAULTS.selectItemLayout,
    ),
    commaStyle: enumValue(
      config.get("commaStyle"),
      ["trailing", "leading"],
      FORMATTER_DEFAULTS.commaStyle,
    ),
    lineEnding: enumValue(
      config.get("lineEnding"),
      ["auto", "lf", "crlf"],
      FORMATTER_DEFAULTS.lineEnding,
    ),
    logicalOperatorNewline: enumValue(
      config.get("logicalOperatorNewline"),
      ["before", "after"],
      FORMATTER_DEFAULTS.logicalOperatorNewline,
    ),
    denseOperators: config.get("denseOperators", FORMATTER_DEFAULTS.denseOperators) === true,
    useTabs: config.get("useTabs", FORMATTER_DEFAULTS.useTabs) === true,
    newlineBeforeSemicolon:
      config.get("newlineBeforeSemicolon", FORMATTER_DEFAULTS.newlineBeforeSemicolon) === true,
    linesBetweenQueries: optionalNonNegativeInteger(config.get("linesBetweenQueries")),
    expressionWidth: optionalPositiveInteger(config.get("expressionWidth")),
  };
}

function readDialect(config) {
  const raw = String(config.get("dialect") ?? "").toLowerCase();
  if (DIALECTS.includes(raw)) {
    return raw;
  }
  return DIALECT_ALIASES[raw] ?? FORMATTER_DEFAULTS.dialect;
}

function readKeywordCase(config) {
  // Preserve the old boolean setting only when `keywordCase` has not been explicitly configured.
  if (!isExplicit(config, "keywordCase") && config.get("uppercaseKeywords", true) === false) {
    return "preserve";
  }
  return enumValue(
    config.get("keywordCase"),
    ["upper", "lower", "preserve"],
    FORMATTER_DEFAULTS.keywordCase,
  );
}

function enumValue(value, allowed, fallback) {
  const normalized = String(value ?? "").toLowerCase();
  return allowed.includes(normalized) ? normalized : fallback;
}

function normalizeInteger(value, fallback) {
  const number = Number(value);
  return Number.isInteger(number) && number > 0 ? number : fallback;
}

function optionalPositiveInteger(value) {
  if (value === null || value === "") {
    return null; // `Number()` would turn these into 0.
  }
  const number = Number(value);
  return Number.isInteger(number) && number > 0 ? number : null;
}

function optionalNonNegativeInteger(value) {
  if (value === null || value === "") {
    return null; // `Number()` would turn these into 0.
  }
  const number = Number(value);
  return Number.isInteger(number) && number >= 0 ? number : null;
}

module.exports = {
  DIALECTS,
  FORMATTER_DEFAULTS,
  isExplicit,
  readExplicitSettings,
  readFormatterOptions,
  readLayers,
};
