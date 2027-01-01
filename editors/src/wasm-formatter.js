"use strict";

const fs = require("fs");
const path = require("path");

let wasmInstancePromise = null;

/** A `sql-dialect-fmt.toml` (or settings) layer the formatter cannot read. */
class ConfigError extends Error {}

/**
 * Format `source` under the configuration `layers` (`{ base, project, user }`, TOML text). With
 * `range` (UTF-16 offsets `{ start, end }`), reformat only the statements it touches.
 *
 * Returns the whole document and, in UTF-16 offsets, what was left as written: `kind` is `syntax`
 * (nothing was formatted) or `kept` (only that part).
 */
async function formatText(context, source, layers, range) {
  const instance = await loadWasm(context);
  const api = instance.exports;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  const input = encoder.encode(source);
  const config = encoder.encode([layers.base, layers.project, layers.user].join("\0"));
  // The formatter counts bytes.
  const byteOffset = (offset) => encoder.encode(source.slice(0, offset)).length;
  const textOffset = (offset) => decoder.decode(input.subarray(0, offset)).length;

  const buffers = [input, config].map((bytes) => {
    const ptr = api.sql_dialect_fmt_alloc(bytes.length);
    return { ptr, bytes };
  });
  try {
    // Copy after both allocations: growing the memory detaches earlier views.
    for (const { ptr, bytes } of buffers) {
      new Uint8Array(api.memory.buffer, ptr, bytes.length).set(bytes);
    }
    const status = api.sql_dialect_fmt_format_project_v1(
      buffers[0].ptr,
      input.length,
      buffers[1].ptr,
      config.length,
      range ? byteOffset(range.start) : 0xffffffff,
      range ? byteOffset(range.end) : 0xffffffff,
    );
    const read = (ptr, len) => decoder.decode(new Uint8Array(api.memory.buffer, ptr, len));
    const result = () =>
      read(api.sql_dialect_fmt_result_ptr(), api.sql_dialect_fmt_result_len());
    if (status === 2) {
      throw new ConfigError(result().trim());
    }
    if (status !== 0) {
      throw new Error(`formatter returned status ${status}`);
    }
    const problems = read(api.sql_dialect_fmt_notes_ptr(), api.sql_dialect_fmt_notes_len())
      .split("\n")
      .filter(Boolean)
      .slice(0, 100)
      .map((line) => {
        const [start, end, kind, ...message] = line.split("\t");
        return {
          start: textOffset(Number(start)),
          end: textOffset(Number(end)),
          kind,
          message: message.join("\t"),
        };
      });
    return { text: result(), problems };
  } finally {
    for (const { ptr, bytes } of buffers) {
      api.sql_dialect_fmt_dealloc(ptr, bytes.length);
    }
    api.sql_dialect_fmt_clear_result();
  }
}

/** The `exclude` patterns of a `sql-dialect-fmt.toml` document. */
async function readExclude(context, project) {
  const api = (await loadWasm(context)).exports;
  const input = new TextEncoder().encode(project);
  const ptr = api.sql_dialect_fmt_alloc(input.length);
  try {
    new Uint8Array(api.memory.buffer, ptr, input.length).set(input);
    const status = api.sql_dialect_fmt_exclude_v1(ptr, input.length);
    const result = new TextDecoder().decode(
      new Uint8Array(
        api.memory.buffer,
        api.sql_dialect_fmt_result_ptr(),
        api.sql_dialect_fmt_result_len(),
      ),
    );
    if (status !== 0) {
      throw new ConfigError(result.trim());
    }
    return result.split("\n").filter(Boolean);
  } finally {
    api.sql_dialect_fmt_dealloc(ptr, input.length);
    api.sql_dialect_fmt_clear_result();
  }
}

function loadWasm(context) {
  if (!wasmInstancePromise) {
    wasmInstancePromise = (async () => {
      const wasmPath = context.asAbsolutePath(path.join("vendor", "sql_dialect_fmt_wasm.wasm"));
      let bytes;
      try {
        bytes = await fs.promises.readFile(wasmPath);
      } catch (error) {
        throw new Error(`could not read the bundled formatter at ${wasmPath}: ${messageOf(error)}`);
      }
      const module = await WebAssembly.compile(bytes);
      const instance = await WebAssembly.instantiate(module, wasmImportsFor(module));
      validateApi(instance.exports);
      return instance;
    })().catch((error) => {
      wasmInstancePromise = null;
      throw error;
    });
  }
  return wasmInstancePromise;
}

function validateApi(api) {
  if (!(api.memory instanceof WebAssembly.Memory)) {
    throw new Error("bundled formatter does not export WebAssembly memory");
  }
  for (const name of [
    "sql_dialect_fmt_alloc",
    "sql_dialect_fmt_dealloc",
    "sql_dialect_fmt_format_project_v1",
    "sql_dialect_fmt_exclude_v1",
    "sql_dialect_fmt_result_ptr",
    "sql_dialect_fmt_result_len",
    "sql_dialect_fmt_notes_ptr",
    "sql_dialect_fmt_notes_len",
    "sql_dialect_fmt_clear_result",
  ]) {
    if (typeof api[name] !== "function") {
      throw new Error(`bundled formatter is missing required export ${name}`);
    }
  }
}

function resetWasm() {
  wasmInstancePromise = null;
}

function wasmImportsFor(module) {
  const imports = {};
  for (const item of WebAssembly.Module.imports(module)) {
    imports[item.module] ||= {};
    if (item.kind !== "function") {
      throw new Error(`unsupported WASM import ${item.module}.${item.name}`);
    }
    if (item.module === "__wbindgen_placeholder__" && item.name === "__wbindgen_describe") {
      imports[item.module][item.name] = () => {};
    } else if (
      item.module === "__wbindgen_placeholder__" &&
      item.name.startsWith("__wbg___wbindgen_throw_")
    ) {
      imports[item.module][item.name] = (ptr, len) => {
        throw new Error(`wasm-bindgen throw at ${ptr}:${len}`);
      };
    } else if (
      item.module === "__wbindgen_externref_xform__" &&
      item.name === "__wbindgen_externref_table_set_null"
    ) {
      imports[item.module][item.name] = () => {};
    } else if (
      item.module === "__wbindgen_externref_xform__" &&
      item.name === "__wbindgen_externref_table_grow"
    ) {
      imports[item.module][item.name] = () => -1;
    } else {
      throw new Error(`unsupported WASM import ${item.module}.${item.name}`);
    }
  }
  return imports;
}

function messageOf(error) {
  return error instanceof Error ? error.message : String(error);
}

module.exports = { ConfigError, formatText, readExclude, resetWasm };
