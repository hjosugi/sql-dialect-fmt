"use strict";

const assert = require("node:assert/strict");
const test = require("node:test");

const {
  FORMATTER_DEFAULTS,
  readExplicitSettings,
  readFormatterOptions,
  readLayers,
} = require("../src/config");
const config = require("./vscode-config");

test("with nothing set, the project file and the defaults decide", () => {
  assert.deepEqual(readFormatterOptions(config()), FORMATTER_DEFAULTS);
  assert.deepEqual(readLayers(config(), { tabSize: 4 }, "mysql"), {
    base: 'dialect = "mysql"',
    user: "",
  });
});

test("the editor's tab size overrides only when asked for", () => {
  const layers = readLayers(
    config({ useEditorIndentation: true, indentWidth: 3, lineWidth: 100 }),
    { tabSize: 8 },
  );
  assert.deepEqual(layers, { base: "", user: "line_width = 100\nindent_width = 8" });
  assert.equal(readLayers(config({ indentWidth: 3 }), { tabSize: 8 }).user, "indent_width = 3");
});

test("every public style setting is normalized", () => {
  assert.deepEqual(
    readFormatterOptions(
      config({
        dialect: "databricks",
        lineWidth: 120,
        indentWidth: 3,
        keywordCase: "lower",
        dataTypeCase: "upper",
        functionCase: "lower",
        identifierCase: "upper",
        selectItemLayout: "auto",
        commaStyle: "leading",
        lineEnding: "crlf",
        logicalOperatorNewline: "after",
        denseOperators: true,
        useTabs: true,
        newlineBeforeSemicolon: true,
        linesBetweenQueries: 2,
        expressionWidth: 40,
      }),
    ),
    {
      dialect: "databricks",
      lineWidth: 120,
      indentWidth: 3,
      keywordCase: "lower",
      dataTypeCase: "upper",
      functionCase: "lower",
      identifierCase: "upper",
      selectItemLayout: "auto",
      commaStyle: "leading",
      lineEnding: "crlf",
      logicalOperatorNewline: "after",
      denseOperators: true,
      useTabs: true,
      newlineBeforeSemicolon: true,
      linesBetweenQueries: 2,
      expressionWidth: 40,
    },
  );
});

test("dialect aliases normalize to canonical names", () => {
  assert.equal(readFormatterOptions(config({ dialect: "oracle" })).dialect, "plsql");
  assert.equal(readFormatterOptions(config({ dialect: "tsql" })).dialect, "transactsql");
  assert.equal(readFormatterOptions(config({ dialect: "POSTGRES" })).dialect, "postgresql");
  assert.equal(readFormatterOptions(config({ dialect: "nonsense" })).dialect, "snowflake");
});

test("optional numeric settings accept zero or positive values and reject the rest", () => {
  const options = readFormatterOptions(config({ linesBetweenQueries: 0, expressionWidth: 40 }));
  assert.equal(options.linesBetweenQueries, 0);
  assert.equal(options.expressionWidth, 40);
  const unset = readFormatterOptions(config({ linesBetweenQueries: -1, expressionWidth: "x" }));
  assert.equal(unset.linesBetweenQueries, null);
  assert.equal(unset.expressionWidth, null);
});

test("legacy uppercase setting remains compatible until keywordCase is explicitly set", () => {
  assert.equal(readFormatterOptions(config({ uppercaseKeywords: false })).keywordCase, "preserve");
  assert.equal(
    readFormatterOptions(config({ uppercaseKeywords: false, keywordCase: "lower" })).keywordCase,
    "lower",
  );
});

test("an unset optional number stays unset instead of becoming zero", () => {
  for (const values of [{}, { linesBetweenQueries: null, expressionWidth: null }]) {
    const options = readFormatterOptions(config(values));
    assert.equal(options.linesBetweenQueries, null);
    assert.equal(options.expressionWidth, null);
  }
  assert.equal(readFormatterOptions(config({ linesBetweenQueries: 0 })).linesBetweenQueries, 0);
});

test("the language server is only told what the user set", () => {
  assert.deepEqual(readExplicitSettings(config()), {});
  assert.deepEqual(
    readExplicitSettings(
      config({ keywordCase: "lower", lint: { selectStar: false }, useEditorIndentation: false }),
    ),
    { keywordCase: "lower", lint: { selectStar: false }, useEditorIndentation: false },
  );
  assert.deepEqual(readExplicitSettings(config({ uppercaseKeywords: false })), {
    keywordCase: "preserve",
  });
});

test("with a project file, style settings give way to it", () => {
  const settings = config({ commaStyle: "leading", dialect: "mysql", lineWidth: 100 });
  assert.deepEqual(readLayers(settings, { tabSize: 4 }, "snowflake", true), {
    base: 'dialect = "mysql"',
    user: "",
  });
  // The empty choice means "follow the language", not "Snowflake".
  assert.deepEqual(readLayers(config({ dialect: "" }), {}, "mysql", false), {
    base: 'dialect = "mysql"',
    user: "",
  });
  assert.equal(
    readLayers(config({ useEditorIndentation: true }), { tabSize: 8 }, undefined, true).user,
    "indent_width = 8",
  );
});
