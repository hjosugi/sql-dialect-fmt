"use strict";

const { contributes } = require("../package.json");

// VS Code's `get()` answers with the declared default, or the type's zero value when the manifest
// declares none. A mock that returns `undefined` for unset keys hides exactly those cases.
const TYPE_DEFAULTS = { boolean: false, integer: 0, number: 0, string: "", array: [], object: {} };

function defaultOf(key) {
  const property = contributes.configuration
    .map((section) => section.properties[`sqlDialectFmt.${key}`])
    .find(Boolean);
  if (!property) {
    return undefined;
  }
  return Object.hasOwn(property, "default") ? property.default : TYPE_DEFAULTS[property.type];
}

function vscodeConfig(values = {}) {
  return {
    get(key, fallback) {
      if (Object.hasOwn(values, key)) {
        return values[key];
      }
      const value = defaultOf(key);
      return value === undefined ? fallback : value;
    },
    inspect(key) {
      return Object.hasOwn(values, key)
        ? { defaultValue: defaultOf(key), workspaceValue: values[key] }
        : { defaultValue: defaultOf(key) };
    },
  };
}

module.exports = vscodeConfig;
