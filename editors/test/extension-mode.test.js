"use strict";

const assert = require("node:assert/strict");
const Module = require("node:module");
const path = require("node:path");
const test = require("node:test");

const vscodeConfig = require("./vscode-config");

const EDITORS_DIR = path.resolve(__dirname, "..");

function harness() {
  const settings = { "lsp.enabled": false, "lsp.path": process.execPath };
  const documentProviders = [];
  const rangeProviders = [];
  const logs = [];
  const warnings = [];
  const clients = [];
  let configurationListener;
  let failNextStart = false;
  let hangNextStart = false;

  class Disposable {
    constructor(dispose = () => {}) {
      this.dispose = dispose;
    }
  }

  function registration(list, provider) {
    list.push(provider);
    return new Disposable(() => {
      const index = list.indexOf(provider);
      if (index >= 0) {
        list.splice(index, 1);
      }
    });
  }

  class LanguageClient {
    constructor(_id, _name, _serverOptions, clientOptions) {
      // The real client throws on its first log line when handed a plain output channel.
      assert.equal(typeof clientOptions.outputChannel.info, "function", "not a log output channel");
      // The library's configuration sync races the shutdown that an `lsp.*` change triggers.
      assert.equal(clientOptions.synchronize, undefined);
      this.clientOptions = clientOptions;
      this.started = false;
      this.disposed = false;
      this.stopped = false;
      clients.push(this);
    }

    async start() {
      if (hangNextStart) {
        hangNextStart = false;
        this.serverProcess = { kill: () => (this.killed = true) };
        await new Promise(() => {}); // Never answers `initialize`.
      }
      if (failNextStart) {
        failNextStart = false;
        throw new Error("synthetic startup failure");
      }
      this.initializationOptions = this.clientOptions.initializationOptions();
      this.started = true;
    }

    async dispose() {
      this.disposed = true;
    }

    async stop() {
      this.stopped = true;
    }
  }

  const vscode = {
    Disposable,
    workspace: {
      getConfiguration() {
        return vscodeConfig(settings);
      },
      onDidChangeConfiguration(listener) {
        configurationListener = listener;
        return new Disposable();
      },
      onDidChangeTextDocument: () => new Disposable(),
      onDidSaveTextDocument: () => new Disposable(),
      onDidCloseTextDocument: () => new Disposable(),
    },
    window: {
      setStatusBarMessage() {},
      showWarningMessage(message) {
        warnings.push(message);
        return Promise.resolve(undefined);
      },
      createOutputChannel(_name, options) {
        const write = (message) => logs.push(message);
        const channel = { appendLine: write, dispose() {} };
        return options?.log
          ? Object.assign(channel, { info: write, warn: write, error: write })
          : channel;
      },
      showErrorMessage(message) {
        throw new Error(`unexpected VS Code error: ${message}`);
      },
    },
    commands: {
      registerCommand() {
        return new Disposable();
      },
      executeCommand() {},
    },
    languages: {
      createDiagnosticCollection: () => ({
        set() {},
        has: () => false,
        delete() {},
        clear() {},
        dispose() {},
      }),
      registerDocumentFormattingEditProvider(_selector, provider) {
        return registration(documentProviders, provider);
      },
      registerDocumentRangeFormattingEditProvider(_selector, provider) {
        return registration(rangeProviders, provider);
      },
    },
  };

  const languageclient = {
    LanguageClient,
    RevealOutputChannelOn: { Never: 0 },
    ErrorAction: { Continue: 1 },
    CloseAction: { Restart: 1, DoNotRestart: 2 },
  };

  return {
    clients,
    documentProviders,
    failStart() {
      failNextStart = true;
    },
    hangStart() {
      hangNextStart = true;
    },
    languageclient,
    logs,
    warnings,
    rangeProviders,
    settings,
    triggerConfigurationChange(key = "lsp.enabled") {
      assert.ok(configurationListener, "extension did not register a configuration listener");
      const changed = `sqlDialectFmt.${key}.`;
      configurationListener({
        affectsConfiguration: (section) => changed.startsWith(`${section}.`),
      });
    },
    vscode,
  };
}

async function waitFor(predicate, message) {
  for (let attempt = 0; attempt < 100; attempt += 1) {
    if (predicate()) {
      return;
    }
    await new Promise((resolve) => setImmediate(resolve));
  }
  assert.fail(message);
}

test("extension serializes Wasm/LSP transitions and falls back after startup failure", async () => {
  const mock = harness();
  const originalLoad = Module._load;
  Module._load = function load(request, parent, isMain) {
    if (request === "vscode") {
      return mock.vscode;
    }
    if (request === "vscode-languageclient/node") {
      return mock.languageclient;
    }
    return originalLoad.call(this, request, parent, isMain);
  };

  let extension;
  try {
    const extensionPath = path.join(EDITORS_DIR, "extension.js");
    delete require.cache[require.resolve(extensionPath)];
    extension = require(extensionPath);

    const context = {
      subscriptions: [],
      asAbsolutePath(relativePath) {
        return path.join(EDITORS_DIR, relativePath);
      },
    };
    extension.activate(context);
    await waitFor(
      () => mock.documentProviders.length === 1 && mock.rangeProviders.length === 1,
      "Wasm providers were not registered",
    );

    mock.settings["lsp.enabled"] = true;
    mock.triggerConfigurationChange();
    await waitFor(
      () => mock.clients.length === 1 && mock.clients[0].started,
      "language client did not start",
    );
    assert.equal(mock.documentProviders.length, 0);
    assert.equal(mock.rangeProviders.length, 0);

    mock.settings["lsp.enabled"] = false;
    mock.triggerConfigurationChange();
    await waitFor(
      () => mock.clients[0].disposed && mock.documentProviders.length === 1,
      "disabling LSP did not restore Wasm",
    );
    assert.equal(mock.rangeProviders.length, 1);

    mock.failStart();
    mock.settings["lsp.enabled"] = true;
    mock.triggerConfigurationChange();
    await waitFor(
      () => mock.clients.length === 2 && mock.clients[1].disposed,
      "failed language client was not disposed",
    );
    assert.equal(mock.documentProviders.length, 1, "Wasm fallback disappeared after LSP failure");
    assert.equal(mock.rangeProviders.length, 1);
    assert.ok(mock.logs.some((line) => line.includes("synthetic startup failure")));

    mock.settings["lsp.enabled"] = false;
    await extension.deactivate();
    for (const subscription of context.subscriptions) {
      subscription.dispose();
    }
  } finally {
    Module._load = originalLoad;
  }
});

async function withExtension(run) {
  const mock = harness();
  const originalLoad = Module._load;
  Module._load = function load(request, parent, isMain) {
    if (request === "vscode") {
      return mock.vscode;
    }
    if (request === "vscode-languageclient/node") {
      return mock.languageclient;
    }
    return originalLoad.call(this, request, parent, isMain);
  };
  try {
    const extensionPath = path.join(EDITORS_DIR, "extension.js");
    delete require.cache[require.resolve(extensionPath)];
    const extension = require(extensionPath);
    const context = {
      subscriptions: [],
      asAbsolutePath: (relativePath) => path.join(EDITORS_DIR, relativePath),
    };
    await run(mock, extension, context);
    await extension.deactivate();
    for (const subscription of context.subscriptions) {
      subscription.dispose();
    }
  } finally {
    Module._load = originalLoad;
  }
}

const settle = async () => {
  for (let turn = 0; turn < 20; turn += 1) {
    await new Promise((resolve) => setImmediate(resolve));
  }
};

test("a running server is restarted only when a setting it was given changes", async () => {
  await withExtension(async (mock, extension, context) => {
    mock.settings["lsp.enabled"] = true;
    extension.activate(context);
    await waitFor(() => mock.clients[0]?.started, "language client did not start");
    const unset = { useEditorIndentation: false, preferProjectConfig: true };
    assert.deepEqual(mock.clients[0].initializationOptions, { sqlDialectFmt: unset });

    mock.triggerConfigurationChange("lineWidth"); // Changed event, same effective settings.
    await settle();
    assert.equal(mock.clients.length, 1);

    mock.settings.lineWidth = 120;
    mock.triggerConfigurationChange("lineWidth");
    mock.triggerConfigurationChange("lineWidth");
    await waitFor(() => mock.clients[1]?.started, "new settings did not restart the server");
    await settle();
    assert.equal(mock.clients.length, 2, "the second event had nothing left to apply");
    assert.ok(mock.clients[0].disposed);
    assert.deepEqual(mock.clients[1].initializationOptions, {
      sqlDialectFmt: { ...unset, lineWidth: 120 },
    });
  });
});

test("an unrelated setting does not retry a server that is not running", async () => {
  await withExtension(async (mock, extension, context) => {
    mock.settings["lsp.enabled"] = true;
    mock.failStart();
    extension.activate(context);
    await waitFor(() => mock.clients[0]?.disposed, "failed client was not disposed");
    const logged = mock.logs.length;

    mock.settings.lineWidth = 120;
    mock.triggerConfigurationChange("lineWidth");
    await settle();
    assert.equal(mock.clients.length, 1);
    assert.equal(mock.logs.length, logged);
  });
});

test("deactivating while the server is starting still stops it", async () => {
  await withExtension(async (mock, extension, context) => {
    mock.settings["lsp.enabled"] = true;
    extension.activate(context);
    await extension.deactivate();
    assert.equal(mock.clients.length, 1);
    assert.ok(mock.clients[0].disposed, "the server was left running");
  });
});

test("a server that never answers is killed and formatting falls back", async (t) => {
  // Node's mock timers are still experimental and print a warning, so capture the one timer here.
  const realSetTimeout = global.setTimeout;
  let expire;
  global.setTimeout = (callback, milliseconds) => {
    if (milliseconds === 10_000) {
      expire = callback;
      return undefined;
    }
    return realSetTimeout(callback, milliseconds);
  };
  t.after(() => {
    global.setTimeout = realSetTimeout;
  });
  await withExtension(async (mock, extension, context) => {
    mock.settings["lsp.enabled"] = true;
    mock.hangStart();
    extension.activate(context);
    await settle();
    assert.equal(mock.documentProviders.length, 1, "no formatter while the server is starting");

    // The library reports the failure it is about to see; none of that may reach the user.
    const reported = [];
    mock.clients[0].error = (...args) => reported.push(args);
    expire();
    await waitFor(() => mock.clients[0].disposed, "the hung client was not disposed");
    assert.equal(mock.documentProviders.length, 1);
    assert.ok(mock.clients[0].killed, "the hung server was left running");
    assert.equal(mock.warnings.length, 1);
    assert.ok(mock.warnings[0].includes("no answer within 10 seconds"));

    mock.triggerConfigurationChange("lsp.path");
    await waitFor(() => mock.clients[1]?.started, "later changes are still held up");
  });
});
