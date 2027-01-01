"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const Module = require("node:module");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");

const vscodeConfig = require("./vscode-config");

const EDITORS_DIR = path.resolve(__dirname, "..");

function vscodeMock(settings = {}) {
  const documentProviders = [];
  const problems = new Map();
  const errors = [];
  const statuses = [];
  const rangeProviders = [];
  const changeListeners = [];
  const saveListeners = [];

  class Disposable {
    constructor(dispose = () => {}) {
      this.dispose = dispose;
    }
  }

  class Range {
    constructor(start, end) {
      this.start = start;
      this.end = end;
    }
  }

  class Position {
    constructor(line, character) {
      Object.assign(this, { line, character });
    }
  }

  class Diagnostic {
    constructor(range, message, severity) {
      Object.assign(this, { range, message, severity });
    }
  }

  return {
    api: {
      Diagnostic,
      Position,
      DiagnosticSeverity: { Error: 0, Warning: 1, Information: 2 },
      Uri: { file: (fsPath) => ({ scheme: "file", fsPath }) },
      Disposable,
      Range,
      TextEdit: {
        replace(range, newText) {
          return { range, newText };
        },
      },
      window: {
        createOutputChannel() {
          return { info() {}, warn() {}, error() {}, dispose() {} };
        },
        setStatusBarMessage: (message) => statuses.push(message),
        showErrorMessage(message) {
          errors.push(message);
        },
      },
      workspace: {
        getConfiguration() {
          return vscodeConfig(settings);
        },
        onDidChangeConfiguration() {
          return new Disposable();
        },
        onDidChangeTextDocument: (listener) => {
          changeListeners.push(listener);
          return new Disposable();
        },
        onDidSaveTextDocument: (listener) => {
          saveListeners.push(listener);
          return new Disposable();
        },
        onDidCloseTextDocument: () => new Disposable(),
      },
      commands: {
        registerCommand() {
          return new Disposable();
        },
        executeCommand() {},
      },
      languages: {
        createDiagnosticCollection: () => ({
          set: (uri, notes) => problems.set(uri, notes),
          has: (uri) => problems.has(uri),
          delete: (uri) => problems.delete(uri),
          clear: () => problems.clear(),
          dispose() {},
        }),
        registerDocumentFormattingEditProvider(_selector, provider) {
          documentProviders.push(provider);
          return new Disposable();
        },
        registerDocumentRangeFormattingEditProvider(_selector, provider) {
          rangeProviders.push(provider);
          return new Disposable();
        },
      },
    },
    documentProviders,
    rangeProviders,
    problems,
    errors,
    statuses,
    changeListeners,
    saveListeners,
  };
}

async function waitFor(predicate) {
  for (let attempt = 0; attempt < 50; attempt += 1) {
    if (predicate()) {
      return;
    }
    await new Promise((resolve) => setImmediate(resolve));
  }
  assert.fail("extension activation did not register its formatter");
}

test("bundled provider applies the complete VS Code format configuration through Wasm", async () => {
  const mock = vscodeMock({
    keywordCase: "lower",
    selectItemLayout: "vertical",
    commaStyle: "leading",
    lineEnding: "lf",
  });
  const originalLoad = Module._load;
  Module._load = function load(request, parent, isMain) {
    if (request === "vscode") {
      return mock.api;
    }
    return originalLoad.call(this, request, parent, isMain);
  };

  let extension;
  try {
    const bundlePath = path.join(EDITORS_DIR, "dist", "extension.js");
    delete require.cache[require.resolve(bundlePath)];
    extension = require(bundlePath);
  } finally {
    Module._load = originalLoad;
  }

  const context = {
    subscriptions: [],
    asAbsolutePath(relativePath) {
      return path.join(EDITORS_DIR, relativePath);
    },
  };
  extension.activate(context);
  await waitFor(() => mock.documentProviders.length === 1);
  assert.equal(mock.rangeProviders.length, 1);

  const input = "SELECT customer_id,customer_name FROM customers";
  const expected =
    "select\n" +
    "    customer_id\n" +
    "  , customer_name\n" +
    "from customers;\n";
  const document = {
    getText() {
      return input;
    },
    positionAt(offset) {
      return { offset };
    },
  };

  const edits = await mock.documentProviders[0].provideDocumentFormattingEdits(document, {
    insertSpaces: true,
    tabSize: 4,
  });
  assert.equal(edits.length, 1, "formatter should replace the broken input");
  assert.equal(edits[0].newText, expected);
  assert.equal(edits[0].range.start.offset, 0);
  assert.equal(edits[0].range.end.offset, input.length);

  await extension.deactivate();
  for (const subscription of context.subscriptions) {
    subscription.dispose?.();
  }
});

function loadBundle(mock) {
  const originalLoad = Module._load;
  Module._load = function load(request, parent, isMain) {
    return request === "vscode" ? mock.api : originalLoad.call(this, request, parent, isMain);
  };
  try {
    const bundlePath = path.join(EDITORS_DIR, "dist", "extension.js");
    delete require.cache[require.resolve(bundlePath)];
    return require(bundlePath);
  } finally {
    Module._load = originalLoad;
  }
}

test("with nothing set, the language mode picks the dialect and blank lines survive", async () => {
  const mock = vscodeMock();
  const extension = loadBundle(mock);
  const context = {
    subscriptions: [],
    asAbsolutePath: (relativePath) => path.join(EDITORS_DIR, relativePath),
  };
  extension.activate(context);
  await waitFor(() => mock.documentProviders.length === 1);

  const format = async (languageId, input) => {
    const document = { languageId, getText: () => input, positionAt: (offset) => ({ offset }) };
    const edits = await mock.documentProviders[0].provideDocumentFormattingEdits(document, {
      insertSpaces: true,
      tabSize: 4,
    });
    return edits.length === 0 ? input : edits[0].newText;
  };

  // `#` starts a comment in MySQL and is a syntax error in Snowflake.
  assert.equal(
    await format("sql-mysql", "select a # note\nfrom t;\n"),
    "SELECT\n  a # note\nFROM t;\n",
  );
  assert.equal(
    await format("snowflake-sql", "select 1;\n\nselect 2;\n"),
    "SELECT\n  1;\n\nSELECT\n  2;\n",
  );

  await extension.deactivate();
  for (const subscription of context.subscriptions) {
    subscription.dispose?.();
  }
});

test("the project file is followed, mistakes are shown, and selections stay whole", async (t) => {
  const project = fs.mkdtempSync(path.join(os.tmpdir(), "sql-dialect-fmt-"));
  t.after(() => fs.rmSync(project, { recursive: true, force: true }));
  fs.mkdirSync(path.join(project, "models"));
  const config = path.join(project, "sql-dialect-fmt.toml");
  fs.writeFileSync(config, 'indent_width = 3\nkeyword_case = "lower"\n');

  const mock = vscodeMock();
  const extension = loadBundle(mock);
  const context = {
    subscriptions: [],
    asAbsolutePath: (relativePath) => path.join(EDITORS_DIR, relativePath),
  };
  extension.activate(context);
  await waitFor(() => mock.documentProviders.length === 1);

  const open = (text, name = "a.sql") => ({
    languageId: "snowflake-sql",
    uri: { scheme: "file", fsPath: path.join(project, "models", name) },
    getText: () => text,
    offsetAt: (position) => position.offset,
    positionAt: (offset) => {
      const before = text.slice(0, offset).split("\n");
      return { offset, line: before.length - 1, character: before.at(-1).length };
    },
    lineAt: (number) => {
      const line = text.split("\n")[number];
      return {
        firstNonWhitespaceCharacterIndex: line.length - line.trimStart().length,
        range: { end: { line: number, character: line.length } },
      };
    },
  });
  const format = async (text, selection) => {
    const options = { insertSpaces: true, tabSize: 4 };
    const edits = selection
      ? await mock.rangeProviders[0].provideDocumentRangeFormattingEdits(
          open(text),
          { start: { offset: selection[0] }, end: { offset: selection[1] } },
          options,
        )
      : await mock.documentProviders[0].provideDocumentFormattingEdits(open(text), options);
    return edits.length === 0 ? text : edits[0].newText;
  };

  assert.equal(await format("SELECT a FROM t;\n"), "select\n   a\nfrom t;\n");

  // A multi-byte character before the selection: byte and UTF-16 offsets differ.
  const nested = "select 'é';\nselect * from t where x in (\n  select y from u\n);\n";
  const at = nested.indexOf("select y");
  const reflowed = await format(nested, [at, at + "select y from u".length]);
  assert.notEqual(reflowed, nested);
  assert.ok(reflowed.startsWith("select 'é';\nselect\n"), reflowed);
  assert.equal(reflowed.split(";").length, 3, reflowed);

  const typo = "-- é\nupdate t set a = 1 wehre id = 2;\n";
  assert.equal(await format(typo), typo);
  const [notes] = [...mock.problems.values()];
  assert.equal(notes.length, 1);
  // Underlined from where the mistake is to the end of the line.
  assert.equal(notes[0].range.start.line, 1);
  assert.equal(notes[0].range.start.character, typo.split("\n")[1].indexOf("wehre"));
  assert.match(notes[0].message, /^Syntax error: .* Nothing in this file was formatted\. Fix it/);

  // A routine body with a mistake: the rest is formatted and the place is shown.
  const body =
    "select 1;\ncreate procedure p() returns int language sql as $$\nbegin\n  select max(a from t;\nend;\n$$;\n";
  const formattedBody = await format(body);
  assert.notEqual(formattedBody, body);
  const lineOfTypo = (text) =>
    text.split("\n").findIndex((line) => line.includes("select max(a from t")) + 1;
  const left = [...mock.problems.values()].at(-1);
  assert.equal(left[0].range.start.line, 3);
  assert.match(left[0].message, /^Routine body left as written: /);
  // The status bar names the line as it is once the edit is applied.
  assert.equal(mock.statuses.at(-1), `sql-dialect-fmt: line ${lineOfTypo(formattedBody)} left as written`);
  assert.equal(lineOfTypo(formattedBody), 5);
  const header = body.replace("returns int language sql", "returns int language sql execute as caller");
  const moved = await format(`select a,b,c from some_rather_long_table_name where a = 1;\n${header}`);
  assert.ok(lineOfTypo(moved) > 5, moved);
  assert.equal(mock.statuses.at(-1), `sql-dialect-fmt: line ${lineOfTypo(moved)} left as written`);

  // What the command line skips, the editor leaves alone.
  fs.writeFileSync(config, 'keyword_case = "lower"\nexclude = ["models/*.gen.sql"]\n');
  const generated = open("SELECT a FROM t;\n", "b.gen.sql");
  assert.deepEqual(
    await mock.documentProviders[0].provideDocumentFormattingEdits(generated, {
      insertSpaces: true,
      tabSize: 4,
    }),
    [],
  );

  // The language mode is not known to the command line: say so when CI would then disagree.
  fs.writeFileSync(config, 'keyword_case = "lower"\n');
  const mysql = { ...open("SELECT `a` FROM t;\n", "c.sql"), languageId: "sql-mysql" };
  await mock.documentProviders[0].provideDocumentFormattingEdits(mysql, {
    insertSpaces: true,
    tabSize: 4,
  });
  const noteAbout = () => mock.problems.get(mysql.uri) ?? [];
  assert.match(noteAbout()[0]?.message ?? "", /^For CI, add dialect = "mysql" to sql-dialect-fmt\.toml/);
  fs.writeFileSync(config, 'keyword_case = "lower"\ndialect = "mysql"\n');
  await mock.documentProviders[0].provideDocumentFormattingEdits(mysql, {
    insertSpaces: true,
    tabSize: 4,
  });
  assert.deepEqual(noteAbout(), []);

  // A mistake in the project file shows when that file is saved.
  mock.problems.clear();
  mock.saveListeners[0]({
    uri: { scheme: "file", fsPath: config },
    getText: () => "indent_widht = 3\n",
  });
  await waitFor(() => mock.problems.size === 1);
  assert.match([...mock.problems.values()][0][0].message, /unknown key `indent_widht`/);

  fs.writeFileSync(config, "indent_widht = 3\n");
  assert.equal(await format("select 1;\n"), "select 1;\n");
  assert.equal(await format("select 1;\n"), "select 1;\n");
  assert.equal(mock.errors.length, 1, "one popup per mistake");
  assert.match(mock.errors[0], /sql-dialect-fmt\.toml: line 1: unknown key `indent_widht`/);

  await extension.deactivate();
  for (const subscription of context.subscriptions) {
    subscription.dispose?.();
  }
});

test("notes stay while a document is edited and go once what they are about is fixed", async () => {
  const mock = vscodeMock();
  const extension = loadBundle(mock);
  const context = {
    subscriptions: [],
    asAbsolutePath: (relativePath) => path.join(EDITORS_DIR, relativePath),
  };
  extension.activate(context);
  await waitFor(() => mock.documentProviders.length === 1);

  let text = "select 1;\nselect from where 1;\n";
  const document = {
    languageId: "snowflake-sql",
    version: 1,
    uri: { scheme: "untitled", fsPath: "Untitled-1" },
    getText: () => text,
    positionAt: (offset) => {
      const before = text.slice(0, offset).split("\n");
      return { line: before.length - 1, character: before.at(-1).length };
    },
    lineAt: (number) => {
      const line = text.split("\n")[number];
      return {
        firstNonWhitespaceCharacterIndex: line.length - line.trimStart().length,
        range: { end: { line: number, character: line.length } },
      };
    },
  };
  await mock.documentProviders[0].provideDocumentFormattingEdits(document, {});
  assert.equal(mock.problems.get(document.uri)[0].range.start.line, 1);
  assert.match(mock.problems.get(document.uri)[0].message, /Read as Snowflake/);

  const edit = (next) => {
    text = next;
    document.version += 1;
    for (const listener of mock.changeListeners) {
      listener({ document, contentChanges: [{}] });
    }
  };
  const settle = () => new Promise((resolve) => setTimeout(resolve, 1200));

  // A line added above: the note is still there, and moves with its line.
  edit("-- note\nselect 1;\nselect from where 1;\n");
  assert.ok(mock.problems.has(document.uri), "an edit elsewhere must not drop the note");
  await settle();
  assert.equal(mock.problems.get(document.uri)[0].range.start.line, 2);

  edit("-- note\nselect 1;\nselect 2;\n");
  await settle();
  assert.equal(mock.problems.has(document.uri), false);

  await extension.deactivate();
  for (const subscription of context.subscriptions) {
    subscription.dispose?.();
  }
});
