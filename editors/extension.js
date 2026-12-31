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

const { isExplicit, readExplicitSettings, readFormatterOptions } = require("./src/config");
const { formatText, resetWasm } = require("./src/wasm-formatter");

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
// Any scheme on purpose (files, untitled, diffs, virtual workspaces); VS Code logs a notice for a
// selector that leaves it out.
const DOCUMENT_SELECTOR = Object.freeze(
  FORMATTER_LANGUAGES.map((language) => Object.freeze({ scheme: "*", language })),
);
const CONFIG_SECTION = "sqlDialectFmt";
const SERVER_BINARY_NAME = "sql-dialect-fmt-lsp";
const SERVER_START_TIMEOUT_MS = 10_000;

// Client-mode state: either the WebAssembly formatter providers are registered, or the language
// server client is running — never both. Transitions are serialized through `modeTransition`.
let outputChannel = null;
let lspClient = null;
let wasmProviderRegistrations = [];
let modeTransition = Promise.resolve();
let serverSettings = ""; // What the running server was started with.

function activate(context) {
  // vscode-languageclient logs through `info`/`warn`/`error`, which only a log channel has.
  outputChannel = vscode.window.createOutputChannel("sql-dialect-fmt", { log: true });
  context.subscriptions.push(
    outputChannel,
    new vscode.Disposable(disposeWasmProviders),
    vscode.commands.registerCommand("sqlDialectFmt.openSettings", () =>
      vscode.commands.executeCommand(
        "workbench.action.openSettings",
        "@ext:sql-dialect-fmt.snowflake-sql-sql-dialect-fmt",
      ),
    ),
    vscode.commands.registerCommand("sqlDialectFmt.restartLanguageServer", () =>
      scheduleModeSync(context),
    ),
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
  if (command && (await startLspClient(context, command))) {
    disposeWasmProviders();
    return;
  }
  ensureWasmProviders(context);
}

/** Resolve the server executable, logging (never popping up) why the LSP stays off. */
function resolveServerCommand(config) {
  const configured = String(config.get("lsp.path", "") || "").trim();
  if (configured) {
    const candidate = expandHomePath(configured);
    if (isExecutableFile(candidate)) {
      return candidate;
    }
    log(
      `sqlDialectFmt.lsp.path is set to "${configured}" but no executable exists there; ` +
        "falling back to the bundled WebAssembly formatter.",
    );
    return null;
  }
  const found = findOnPath(SERVER_BINARY_NAME);
  if (!found) {
    log(
      `sqlDialectFmt.lsp.enabled is on but "${SERVER_BINARY_NAME}" was not found on PATH; ` +
        "falling back to the bundled WebAssembly formatter. " +
        "Install the server with `cargo install sql-dialect-fmt-lsp` " +
        "or point sqlDialectFmt.lsp.path at the binary.",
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
    log(
      `the vscode-languageclient module could not be loaded (${messageOf(error)}); ` +
        "falling back to the bundled WebAssembly formatter.",
    );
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

  try {
    await startWithin(client, SERVER_START_TIMEOUT_MS);
    health.initialized = true;
  } catch (error) {
    health.abandoned = true;
    log(
      `could not start "${command}" (${messageOf(error)}); ` +
        "falling back to the bundled WebAssembly formatter.",
    );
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
  log(`language server started: ${command}`);
  return true;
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
    log(`${reason}; falling back to the bundled WebAssembly formatter.`);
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
        return giveUp("the language server exited before finishing the initialize handshake");
      }
      crashTimes.push(Date.now());
      crashTimes = crashTimes.filter((time) => Date.now() - time <= 3 * 60 * 1000);
      if (crashTimes.length <= 4) {
        log("the language server connection closed; restarting it.");
        return { action: languageclient.CloseAction.Restart, handled: true };
      }
      return giveUp("the language server keeps crashing; giving up on it");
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
  return readExplicitSettings(vscode.workspace.getConfiguration(CONFIG_SECTION));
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
        return formatDocument(context, document, options);
      },
    }),
    vscode.languages.registerDocumentRangeFormattingEditProvider(selector, {
      provideDocumentRangeFormattingEdits(document, range, options) {
        return formatRange(context, document, range, options);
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

function log(message) {
  if (outputChannel) {
    outputChannel.appendLine(message);
  }
}

/** Format the whole document and return a single replacement edit (or nothing when unchanged). */
async function formatDocument(context, document, editorOptions) {
  try {
    const original = document.getText();
    const formatted = await formatText(
      context,
      original,
      readOptions(editorOptions, document.languageId),
    );
    if (formatted === original) {
      return [];
    }
    const fullRange = new vscode.Range(
      document.positionAt(0),
      document.positionAt(original.length),
    );
    return [vscode.TextEdit.replace(fullRange, formatted)];
  } catch (error) {
    reportError(error);
    return [];
  }
}

/** Format the selected range. Unparseable fragments pass through unchanged (the format is lossless). */
async function formatRange(context, document, range, editorOptions) {
  try {
    const original = document.getText(range);
    let formatted = await formatText(
      context,
      original,
      readOptions(editorOptions, document.languageId),
    );
    // The formatter always emits a trailing newline. When the selection is an inline fragment that
    // did not end with one, dropping it keeps a "Format Selection" from splicing a stray newline in.
    if (!original.endsWith("\n") && formatted.endsWith("\n")) {
      formatted = formatted.replace(/\r?\n$/, "");
    }
    if (formatted === original) {
      return [];
    }
    return [vscode.TextEdit.replace(range, formatted)];
  } catch (error) {
    reportError(error);
    return [];
  }
}

/** Resolve formatter options from the `sqlDialectFmt.*` workspace settings.
 *
 * When `dialect` is not explicitly set, a dialect-specific document language id wins (for example
 * `sql-postgresql` formats as PostgreSQL). */
function readOptions(editorOptions, languageId) {
  const config = vscode.workspace.getConfiguration(CONFIG_SECTION);
  const options = readFormatterOptions(config, editorOptions);
  if (!isExplicit(config, "dialect") && languageId) {
    const dialect = DIALECT_BY_LANGUAGE[languageId];
    if (dialect) {
      options.dialect = dialect;
    }
  }
  return options;
}

function reportError(error) {
  vscode.window.showErrorMessage(`sql-dialect-fmt: ${messageOf(error)}`);
}

function messageOf(error) {
  return error instanceof Error ? error.message : String(error);
}

module.exports = { activate, deactivate };
