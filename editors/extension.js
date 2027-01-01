// Runtime entry point for the Snowflake SQL (sql-dialect-fmt) VS Code extension.
//
// The extension contributes a document (and range) formatter for the `snowflake-sql` language.
// Formatting runs entirely locally: the bundled `vendor/sql_dialect_fmt_wasm.wasm` module is the
// same Rust formatter used by the CLI and LSP, loaded here through Node's `WebAssembly` API.
// There is no network access, telemetry, or remote formatting — the SQL never leaves the machine.
//
// Optionally (`sqlDialectFmt.lsp.enabled`, off by default), the extension starts the
// `sql-dialect-fmt-lsp` language server for diagnostics, hover, completion, semantic tokens,
// document symbols, folding, and on-type formatting. The server also runs locally over stdio.
// While the server is running it takes over formatting (the WebAssembly providers are
// unregistered so documents never see two competing formatters); when the binary is missing or
// fails to start, the extension logs to the "sql-dialect-fmt" output channel and keeps the
// bundled WebAssembly formatter — never an error popup at startup.

const vscode = require("vscode");
const fs = require("fs");
const os = require("os");
const path = require("path");

const { isExplicit, readExplicitSettings, readLayers } = require("./src/config");
const { isExcluded } = require("./src/exclude");
const { ConfigError, formatText, readExclude, resetWasm } = require("./src/wasm-formatter");

/** Canonical dialect -> VS Code language id. `.sql` stays `snowflake-sql` (the default). */
const DIALECT_LANGUAGES = Object.freeze({
  snowflake: "snowflake-sql",
  databricks: "sql-databricks",
  spark: "sql-spark",
  bigquery: "sql-bigquery",
  clickhouse: "sql-clickhouse",
  db2: "sql-db2",
  db2i: "sql-db2i",
  duckdb: "sql-duckdb",
  hive: "sql-hive",
  mariadb: "sql-mariadb",
  mysql: "sql-mysql",
  tidb: "sql-tidb",
  n1ql: "sql-n1ql",
  plsql: "sql-plsql",
  postgresql: "sql-postgresql",
  redshift: "sql-redshift",
  singlestoredb: "sql-singlestoredb",
  sqlite: "sql-sqlite",
  sql: "sql-standard",
  transactsql: "sql-transactsql",
  trino: "sql-trino",
});
const LANGUAGE_ID = DIALECT_LANGUAGES.snowflake;
const FORMATTER_LANGUAGES = Object.freeze(Object.values(DIALECT_LANGUAGES));
const DIALECT_BY_LANGUAGE = Object.freeze(
  Object.fromEntries(Object.entries(DIALECT_LANGUAGES).map(([dialect, id]) => [id, dialect])),
);
// VS Code's own "SQL" language mode, which other extensions leave `.sql` files in.
const BUILTIN_SQL_ID = "sql";
// Any scheme on purpose (files, untitled, diffs, virtual workspaces); VS Code logs a notice for a
// selector that leaves it out.
const DOCUMENT_SELECTOR = Object.freeze(
  [...FORMATTER_LANGUAGES, BUILTIN_SQL_ID].map((language) =>
    Object.freeze({ scheme: "*", language }),
  ),
);
// Notes are checked again this long after typing stops; larger documents wait for a save.
const RECHECK_DELAY_MS = 800;
const RECHECK_MAX_LENGTH = 200_000;
const CONFIG_SECTION = "sqlDialectFmt";
const PROJECT_CONFIG_NAME = "sql-dialect-fmt.toml";
const SERVER_BINARY_NAME = "sql-dialect-fmt-lsp";
const SERVER_START_TIMEOUT_MS = 10_000;

// Client-mode state: either the WebAssembly formatter providers are registered, or the language
// server client is running — never both. Transitions are serialized through `modeTransition`.
let outputChannel = null;
let lspClient = null;
let wasmProviderRegistrations = [];
let modeTransition = Promise.resolve();
let serverSettings = ""; // What the running server was started with.
let problemCollection = null; // Why the bundled formatter left something as written.
// Documents that have had notes: an undo can bring back what one was about.
const noted = new Set();
let lastConfigError = "";
let lastServerWarning = "";

function activate(context) {
  // vscode-languageclient logs through `info`/`warn`/`error`, which only a log channel has.
  outputChannel = vscode.window.createOutputChannel("sql-dialect-fmt", { log: true });
  problemCollection = vscode.languages.createDiagnosticCollection("sql-dialect-fmt");
  // Notes stay while the document is edited and are checked again, so that they go when what they
  // are about is fixed and not before. Our own formatting is such an edit.
  const rechecks = new Map();
  const cancelRecheck = (uri) => {
    clearTimeout(rechecks.get(String(uri)));
    rechecks.delete(String(uri));
  };
  context.subscriptions.push(
    outputChannel,
    problemCollection,
    vscode.workspace.onDidChangeTextDocument((event) => {
      const { document } = event;
      if (event.contentChanges.length === 0) {
        return;
      }
      if (isProjectConfig(document)) {
        problemCollection.delete(document.uri);
        return;
      }
      cancelRecheck(document.uri);
      if (noted.has(String(document.uri)) && document.getText().length <= RECHECK_MAX_LENGTH) {
        rechecks.set(
          String(document.uri),
          setTimeout(() => recheck(context, document), RECHECK_DELAY_MS),
        );
      }
    }),
    vscode.workspace.onDidSaveTextDocument((document) => {
      cancelRecheck(document.uri);
      if (isProjectConfig(document)) {
        checkProjectConfig(context, document);
      } else if (noted.has(String(document.uri))) {
        recheck(context, document);
      }
    }),
    vscode.workspace.onDidCloseTextDocument((document) => {
      cancelRecheck(document.uri);
      noted.delete(String(document.uri));
      problemCollection.delete(document.uri);
    }),
    new vscode.Disposable(() => {
      for (const timer of rechecks.values()) {
        clearTimeout(timer);
      }
    }),
    new vscode.Disposable(disposeWasmProviders),
    vscode.commands.registerCommand("sqlDialectFmt.openSettings", openSettings),
    vscode.commands.registerCommand("sqlDialectFmt.restartLanguageServer", async () => {
      lastServerWarning = "";
      await scheduleModeSync(context);
      if (lspClient) {
        vscode.window.setStatusBarMessage("sql-dialect-fmt: language server restarted", 5000);
      }
    }),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration(CONFIG_SECTION)) {
        scheduleModeSync(context, event.affectsConfiguration(`${CONFIG_SECTION}.lsp`));
      }
    }),
  );
  scheduleModeSync(context);
}

function deactivate() {
  resetWasm();
  // Queued behind any transition in flight, so a server that is still starting is not left behind.
  return modeTransition.then(stopLspClient);
}

/** Queue a (re)evaluation of the formatter/LSP mode; transitions run one at a time. */
function scheduleModeSync(context, restart = true) {
  modeTransition = modeTransition
    .then(() => applyMode(context, restart))
    .catch((error) => log(`failed to apply the sqlDialectFmt.lsp settings: ${messageOf(error)}`));
  return modeTransition;
}

/**
 * Reconcile the runtime with the `sqlDialectFmt.lsp.*` settings: start the language server when
 * it is enabled and its binary exists, otherwise fall back to the bundled WebAssembly formatter.
 */
async function applyMode(context, restart) {
  // The server reads its settings once, when it starts. Outside `sqlDialectFmt.lsp`, a change
  // only matters to a running server whose settings it actually alters.
  if (!restart && (!lspClient || serverSettings === JSON.stringify(serverSettingsSnapshot()))) {
    return;
  }

  const config = vscode.workspace.getConfiguration(CONFIG_SECTION);
  const command = config.get("lsp.enabled", false) === true ? resolveServerCommand(config) : null;

  // Restarting even when the command is unchanged is what users expect after editing a
  // `sqlDialectFmt.lsp` setting or rebuilding the binary.
  await stopLspClient();
  // First, so that formatting keeps working while a server is starting.
  ensureWasmProviders(context);
  if (command && (await startLspClient(context, command))) {
    disposeWasmProviders();
    problemCollection.clear(); // The server reports its own.
  }
}

/** The user asked for a server they are not getting: say so once, with the way to fix it. */
function warnServerUnavailable(reason) {
  const message = `${reason} Using the bundled formatter.`;
  log(message);
  if (message === lastServerWarning) {
    return;
  }
  lastServerWarning = message;
  const open = "Open Settings";
  vscode.window.showWarningMessage(`sql-dialect-fmt: ${message}`, open).then((choice) => {
    if (choice === open) {
      vscode.commands.executeCommand("workbench.action.openSettings", "sqlDialectFmt.lsp");
    }
  });
}

/** Resolve the server executable, warning why the LSP stays off. */
function resolveServerCommand(config) {
  const configured = String(config.get("lsp.path", "") || "").trim();
  if (configured) {
    const candidate = expandHomePath(configured);
    if (isExecutableFile(candidate)) {
      return candidate;
    }
    warnServerUnavailable(`There is no executable at sqlDialectFmt.lsp.path ("${configured}").`);
    return null;
  }
  const found = findOnPath(SERVER_BINARY_NAME);
  if (!found) {
    warnServerUnavailable(
      `"${SERVER_BINARY_NAME}" was not found on PATH. Install it with ` +
        `"cargo install ${SERVER_BINARY_NAME}" or set sqlDialectFmt.lsp.path.`,
    );
  }
  return found;
}

/** Start the language client for `command`; on any failure log and report `false`. */
async function startLspClient(context, command) {
  let languageclient;
  try {
    // Lazy so a source checkout without `npm install` still provides the WebAssembly formatter.
    languageclient = require("vscode-languageclient/node");
  } catch (error) {
    warnServerUnavailable(`The language client could not be loaded (${messageOf(error)}).`);
    return false;
  }

  const serverOptions = { command, args: [] };
  const health = { initialized: false };
  const clientOptions = {
    documentSelector: [...DOCUMENT_SELECTOR],
    outputChannel,
    revealOutputChannelOn: languageclient.RevealOutputChannelOn.Never,
    // No `synchronize.configurationSection`: its notification races the shutdown that an
    // `lsp.*` change triggers, and the server cannot unset a setting from it anyway.
    initializationOptions: () => {
      const settings = serverSettingsSnapshot();
      serverSettings = JSON.stringify(settings);
      return { [CONFIG_SECTION]: settings };
    },
    initializationFailedHandler: (error) => {
      if (!health.abandoned) {
        log(`language server initialization failed: ${messageOf(error)}`);
      }
      return false;
    },
    errorHandler: makeErrorHandler(context, languageclient, health),
  };
  const client = new languageclient.LanguageClient(
    "sqlDialectFmtLsp",
    "sql-dialect-fmt language server",
    serverOptions,
    clientOptions,
  );

  quietLibraryErrors(client, health);

  try {
    await startWithin(client, SERVER_START_TIMEOUT_MS);
    health.initialized = true;
  } catch (error) {
    health.abandoned = true;
    warnServerUnavailable(`"${command}" did not start (${messageOf(error)}).`);
    // A program that never answered is still running, and a starting client cannot be stopped.
    client.serverProcess?.kill();
    try {
      await client.dispose();
    } catch {
      // The client never became healthy; there is nothing more to clean up.
    }
    return false;
  }
  lspClient = client;
  log(`language server started: ${command}`, "info");
  return true;
}

/**
 * The library reports its own startup failures with a popup and stack traces, and keeps logging
 * about a server that was given up on. `warnServerUnavailable` already says why, once.
 */
function quietLibraryErrors(client, health) {
  const report = client.error?.bind(client);
  client.error = (message, data) => {
    if (health.initialized && !health.abandoned) {
      report?.(message, data, false);
    }
  };
}

/**
 * `client.start()` waits forever on a program that never answers `initialize`, which would leave
 * no formatter at all and hold up every later mode change.
 */
async function startWithin(client, milliseconds) {
  let timer;
  const timeout = new Promise((_resolve, reject) => {
    timer = setTimeout(
      () => reject(new Error(`no answer within ${milliseconds / 1000} seconds`)),
      milliseconds,
    );
  });
  try {
    await Promise.race([client.start(), timeout]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Like vscode-languageclient's default handler (restart the server, up to 4 crashes in 3
 * minutes) but without its error popups, and with a final fallback: when the server keeps
 * crashing — or never comes up at all — re-register the WebAssembly formatters so formatting
 * keeps working.
 */
function makeErrorHandler(context, languageclient, health) {
  let crashTimes = [];
  const giveUp = (reason) => {
    health.abandoned = true;
    warnServerUnavailable(`${reason}.`);
    modeTransition = modeTransition
      .then(async () => {
        await stopLspClient();
        ensureWasmProviders(context);
      })
      .catch((fallbackError) => log(`wasm fallback failed: ${messageOf(fallbackError)}`));
    return { action: languageclient.CloseAction.DoNotRestart, handled: true };
  };
  return {
    error(error) {
      log(`language server connection error: ${messageOf(error)}`);
      return { action: languageclient.ErrorAction.Continue, handled: true };
    },
    closed() {
      if (health.abandoned) {
        // `startLspClient` already logged why and is falling back.
        return { action: languageclient.CloseAction.DoNotRestart, handled: true };
      }
      if (!health.initialized) {
        // The server never completed a handshake; restarting the same broken binary would loop.
        return giveUp("The language server exited while starting");
      }
      crashTimes.push(Date.now());
      crashTimes = crashTimes.filter((time) => Date.now() - time <= 3 * 60 * 1000);
      if (crashTimes.length <= 4) {
        log("the language server connection closed; restarting it.", "info");
        return { action: languageclient.CloseAction.Restart, handled: true };
      }
      return giveUp("The language server keeps crashing");
    },
  };
}

async function stopLspClient() {
  const client = lspClient;
  if (!client) {
    return;
  }
  lspClient = null;
  try {
    await client.dispose();
  } catch (error) {
    log(`error while stopping the language server: ${messageOf(error)}`);
    client.serverProcess?.kill();
  }
}

/** Settings snapshot forwarded to the server (`initializationOptions`, nested per its schema). */
function serverSettingsSnapshot() {
  const config = vscode.workspace.getConfiguration(CONFIG_SECTION);
  // Other editors leave these unset; say that ours follows the project's file.
  const useEditorIndentation = config.get("useEditorIndentation") === true;
  return { ...readExplicitSettings(config), useEditorIndentation, preferProjectConfig: true };
}

/** Register the WebAssembly document/range formatters unless they are already registered. */
function ensureWasmProviders(context) {
  if (wasmProviderRegistrations.length > 0) {
    return;
  }
  const selector = [...DOCUMENT_SELECTOR];
  wasmProviderRegistrations = [
    vscode.languages.registerDocumentFormattingEditProvider(selector, {
      provideDocumentFormattingEdits(document, options) {
        return formatWithBundled(context, document, options);
      },
    }),
    vscode.languages.registerDocumentRangeFormattingEditProvider(selector, {
      provideDocumentRangeFormattingEdits(document, range, options) {
        return formatWithBundled(context, document, options, range);
      },
    }),
  ];
}

function disposeWasmProviders() {
  for (const registration of wasmProviderRegistrations.splice(0)) {
    registration.dispose();
  }
}

/** Locate `binary` on PATH, honoring PATHEXT on Windows. Returns the full path or `null`. */
function findOnPath(binary) {
  const suffixes =
    process.platform === "win32"
      ? (process.env.PATHEXT || ".EXE;.CMD;.BAT;.COM").split(";").filter(Boolean)
      : [""];
  for (const directory of (process.env.PATH || "").split(path.delimiter)) {
    if (!directory) {
      continue;
    }
    for (const suffix of suffixes) {
      const candidate = path.join(directory, binary + suffix.toLowerCase());
      if (isExecutableFile(candidate)) {
        return candidate;
      }
    }
  }
  return null;
}

function isExecutableFile(candidate) {
  try {
    if (!fs.statSync(candidate).isFile()) {
      return false;
    }
    if (process.platform !== "win32") {
      fs.accessSync(candidate, fs.constants.X_OK);
    }
    return true;
  } catch {
    return false;
  }
}

function expandHomePath(value) {
  if (value === "~") {
    return os.homedir();
  }
  if (value.startsWith("~/") || value.startsWith("~\\")) {
    return path.join(os.homedir(), value.slice(2));
  }
  return value;
}

function log(message, level = "warn") {
  outputChannel?.[level]?.(message);
}

/**
 * The nearest `sql-dialect-fmt.toml` above a file, as the command line would find it. An untitled
 * document belongs to the first workspace folder.
 */
async function readProjectConfig(uri) {
  let start = null;
  if (uri?.scheme === "file") {
    start = path.dirname(uri.fsPath);
  } else if (uri?.scheme === "untitled") {
    const folder = vscode.workspace.workspaceFolders?.[0]?.uri;
    start = folder?.scheme === "file" ? folder.fsPath : null;
  }
  if (!start) {
    return null;
  }
  for (let directory = start; ; directory = path.dirname(directory)) {
    const file = path.join(directory, PROJECT_CONFIG_NAME);
    try {
      return { file, text: await fs.promises.readFile(file, "utf8") };
    } catch (error) {
      if (!["ENOENT", "ENOTDIR", "EISDIR"].includes(error.code)) {
        throw new ConfigError(`${file}: ${messageOf(error)}`);
      }
    }
    if (directory === path.dirname(directory)) {
      return null;
    }
  }
}

function isProjectConfig(document) {
  return path.basename(document.uri.fsPath ?? "") === PROJECT_CONFIG_NAME;
}

/** A mistake in the project file shows as soon as it is saved, and goes once it is fixed. */
async function checkProjectConfig(context, document) {
  if (lspClient) {
    return;
  }
  try {
    await readExclude(context, document.getText()); // Reads the whole file to get at one key.
    problemCollection.delete(document.uri);
    lastConfigError = "";
  } catch (error) {
    if (error instanceof ConfigError) {
      reportConfigError({ file: document.uri.fsPath }, error);
    } else {
      log(`could not check ${document.uri}: ${messageOf(error)}`);
    }
  }
}

/** The settings page, or the project's file when that is what decides the style. */
async function openSettings() {
  const document = vscode.window.activeTextEditor?.document;
  try {
    const project = document ? await readProjectConfig(document.uri) : null;
    if (project) {
      await vscode.commands.executeCommand("vscode.open", vscode.Uri.file(project.file));
      vscode.window.setStatusBarMessage(
        `sql-dialect-fmt: the style of ${path.basename(document.uri.fsPath ?? "this file")} is decided by sql-dialect-fmt.toml`,
        8000,
      );
      return;
    }
  } catch (error) {
    reportError(error);
  }
  await vscode.commands.executeCommand(
    "workbench.action.openSettings",
    "@ext:sql-dialect-fmt.snowflake-sql-sql-dialect-fmt",
  );
}

/**
 * Run the bundled formatter on the document as it is configured. `null`: the project excludes it.
 */
async function runBundled(context, document, editorOptions, range, found) {
  const original = document.getText();
  const config = vscode.workspace.getConfiguration(CONFIG_SECTION, document.uri);
  found.project = await readProjectConfig(document.uri);
  const { project } = found;
  if (project && (await excludedBy(context, project, document.uri))) {
    return null;
  }
  const layers = readLayers(
    config,
    editorOptions,
    DIALECT_BY_LANGUAGE[document.languageId],
    project !== null,
  );
  const input = { ...layers, project: project?.text ?? "" };
  const result = await formatText(
    context,
    original,
    input,
    range && { start: document.offsetAt(range.start), end: document.offsetAt(range.end) },
  );
  if (project) {
    problemCollection.delete(vscode.Uri.file(project.file)); // It reads now.
  }
  lastConfigError = "";
  const differs = await readDifferently(context, document, config, input, result);
  return { original, result, input, differs, hint: dialectHint(document, config, project) };
}

/**
 * The command line reads neither the language mode nor the editor settings. Where the dialect
 * came from one of them and the command line would change the result again, say so: CI would.
 */
async function readDifferently(context, document, config, input, result) {
  if (document.uri?.scheme !== "file" || /^\s*dialect\s*=/m.test(input.project)) {
    return null;
  }
  const dialect = isExplicit(config, "dialect")
    ? readExplicitSettings(config).dialect
    : DIALECT_BY_LANGUAGE[document.languageId];
  if (!dialect || dialect === "snowflake") {
    return null;
  }
  if (result.problems.some(({ kind }) => kind === "syntax")) {
    return null;
  }
  const commandLine = await formatText(context, result.text, {
    base: "",
    project: input.project,
    user: input.user.replace(/^dialect = .*$/m, ""),
  });
  const changes =
    commandLine.text !== result.text || commandLine.problems.some(({ kind }) => kind === "syntax");
  return changes ? dialect : null;
}

/**
 * Format the document, or only the statements the selection touches, and return a single
 * replacement edit (nothing when unchanged). The whole document is parsed either way, so a
 * selection inside a statement never gains a `;`.
 */
async function formatWithBundled(context, document, editorOptions, range) {
  const found = { project: null };
  try {
    const run = await runBundled(context, document, editorOptions, range, found);
    if (!run) {
      problemCollection.delete(document.uri);
      vscode.window.setStatusBarMessage(
        "sql-dialect-fmt: not formatted (excluded in sql-dialect-fmt.toml)",
        8000,
      );
      return [];
    }
    const { original, result, input, differs, hint } = run;
    showProblems(document, result.problems, hint, differs);
    const changed = result.text !== original;
    if (differs && result.problems.length === 0) {
      vscode.window.setStatusBarMessage(
        `sql-dialect-fmt: the command line would read this file as Snowflake, not ${differs} (see Problems)`,
        8000,
      );
    } else if (result.problems.length > 0) {
      // Name the lines of the text the edit leaves: that is what is on screen by then.
      announce(
        result.text,
        changed ? (await formatText(context, result.text, input)).problems : result.problems,
      );
    }
    if (!changed) {
      return [];
    }
    const fullRange = new vscode.Range(
      document.positionAt(0),
      document.positionAt(original.length),
    );
    return [vscode.TextEdit.replace(fullRange, result.text)];
  } catch (error) {
    if (error instanceof ConfigError) {
      problemCollection.delete(document.uri); // Notes from before the file broke are stale.
      reportConfigError(found.project, error);
    } else {
      reportError(error);
    }
    return [];
  }
}

/** Bring the notes of an edited document up to date, without formatting it. */
async function recheck(context, document) {
  if (lspClient || !noted.has(String(document.uri))) {
    return;
  }
  const { version } = document;
  const editor = vscode.window.visibleTextEditors?.find(
    (candidate) => candidate.document === document,
  );
  try {
    const run = await runBundled(context, document, editor?.options ?? {}, undefined, {});
    if (document.version !== version) {
      return; // A newer edit has its own check coming.
    }
    if (run) {
      showProblems(document, run.result.problems, run.hint, run.differs);
    } else {
      problemCollection.delete(document.uri);
    }
  } catch (error) {
    // The next format reports what is wrong; a note that cannot be checked would only mislead.
    problemCollection.delete(document.uri);
    log(`could not check ${document.uri}: ${messageOf(error)}`);
  }
}

async function excludedBy(context, project, uri) {
  if (uri?.scheme !== "file") {
    return false;
  }
  const patterns = await readExclude(context, project.text);
  const relative = path.relative(path.dirname(project.file), uri.fsPath).split(path.sep);
  return patterns.length > 0 && isExcluded(patterns, relative.join("/"));
}

/** For a file nobody named a dialect for, errors may just mean it is not Snowflake. */
function dialectHint(document, config, project) {
  const named = isExplicit(config, "dialect") || /^\s*dialect\s*=/m.test(project?.text ?? "");
  const byDefault = [LANGUAGE_ID, BUILTIN_SQL_ID].includes(document.languageId);
  return byDefault && !named
    ? ' Read as Snowflake; if it is not, set "dialect" in sql-dialect-fmt.toml.'
    : "";
}

/** Underline what was left as written, so that "nothing happened" has a reason. */
function showProblems(document, problems, hint, differs) {
  const diagnostics = [];
  const lines = new Set();
  let wholeFile = false;
  for (const { start, kind, message } of problems) {
    const from = document.positionAt(start);
    // One mistake tends to raise several errors; the first on a line says enough.
    if (lines.has(from.line)) {
      continue;
    }
    lines.add(from.line);
    let text = message.charAt(0).toUpperCase() + message.slice(1);
    if (kind === "syntax") {
      text =
        `Syntax error: ${message}. Nothing in this file was formatted.` +
        (wholeFile
          ? ""
          : ` Fix it, or put the statement between "-- fmt: off" and "-- fmt: on" lines.${hint}`);
      wholeFile = true;
    }
    const diagnostic = new vscode.Diagnostic(
      underline(document, from),
      text,
      vscode.DiagnosticSeverity.Warning,
    );
    diagnostic.source = "sql-dialect-fmt";
    diagnostics.push(diagnostic);
  }
  if (differs) {
    const diagnostic = new vscode.Diagnostic(
      underline(document, new vscode.Position(0, 0)),
      `Formatted as ${differs}, which the command line and CI do not know: they read this file as Snowflake and would change it. Name it with dialect = "${differs}" in the sql-dialect-fmt.toml that covers this file.`,
      vscode.DiagnosticSeverity.Information,
    );
    diagnostic.source = "sql-dialect-fmt";
    diagnostics.push(diagnostic);
  }
  if (diagnostics.length === 0) {
    problemCollection.delete(document.uri);
  } else {
    noted.add(String(document.uri));
    problemCollection.set(document.uri, diagnostics);
  }
}

/** Say in the status bar what a formatting run left. */
function announce(text, problems) {
  const lines = [...new Set(problems.map(({ start }) => text.slice(0, start).split("\n").length))];
  if (lines.length === 0) {
    return;
  }
  const line = lines[0];
  const others = lines.length - 1;
  vscode.window.setStatusBarMessage(
    problems.some(({ kind }) => kind === "syntax")
      ? `sql-dialect-fmt: not formatted, syntax error on line ${line}`
      : `sql-dialect-fmt: line ${line}${others ? ` and ${others} more` : ""} left as written`,
    8000,
  );
}

/**
 * From the place to the end of its line, so that the line and column shown are the right ones:
 * one character is easy to miss, a whole statement too loud.
 */
function underline(document, from) {
  const line = document.lineAt(from.line);
  const indent = line.firstNonWhitespaceCharacterIndex;
  const inside = from.character > indent && from.character < line.range.end.character;
  return new vscode.Range(
    new vscode.Position(from.line, inside ? from.character : indent),
    line.range.end,
  );
}

/** Once per mistake: formatting on save must not pop the same error up every time. */
function reportConfigError(project, error) {
  const name = project ? (vscode.workspace.asRelativePath?.(project.file) ?? project.file) : null;
  const message = name ? `${name}: ${error.message}` : error.message;
  log(message);
  // Mark the line in the file itself, and open it there.
  const line = Math.max(Number(/^line (\d+):/.exec(error.message)?.[1] ?? 1) - 1, 0);
  const range = new vscode.Range(new vscode.Position(line, 0), new vscode.Position(line, 200));
  if (project) {
    const diagnostic = new vscode.Diagnostic(range, error.message, vscode.DiagnosticSeverity.Error);
    diagnostic.source = "sql-dialect-fmt";
    problemCollection.set(vscode.Uri.file(project.file), [diagnostic]);
  }
  if (message === lastConfigError) {
    vscode.window.setStatusBarMessage("sql-dialect-fmt: not formatted (invalid configuration)", 8000);
    return;
  }
  lastConfigError = message;
  const open = "Open File";
  const actions = project ? [open] : [];
  vscode.window.showErrorMessage(`sql-dialect-fmt: ${message}`, ...actions)?.then((choice) => {
    if (choice === open) {
      vscode.commands.executeCommand("vscode.open", vscode.Uri.file(project.file), {
        selection: range,
      });
    }
  });
}

function reportError(error) {
  vscode.window.showErrorMessage(`sql-dialect-fmt: ${messageOf(error)}`);
}

function messageOf(error) {
  return error instanceof Error ? error.message : String(error);
}

module.exports = { activate, deactivate };
