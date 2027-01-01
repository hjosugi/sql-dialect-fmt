"use strict";

// `exclude` patterns as the command line reads them (Rust's `globset` with its defaults): unlike
// editor globs, `*` and `?` also match `/`.
function globToRegExp(pattern) {
  let source = "";
  let braces = 0;
  for (let index = 0; index < pattern.length; index += 1) {
    const char = pattern[index];
    if (pattern.startsWith("**/", index) && (index === 0 || pattern[index - 1] === "/")) {
      source += "(?:.*/)?";
      index += 2;
    } else if (char === "*") {
      source += ".*";
      index += pattern[index + 1] === "*" ? 1 : 0;
    } else if (char === "?") {
      source += ".";
    } else if (char === "[") {
      const end = pattern.indexOf("]", index + 2);
      if (end < 0) {
        source += "\\[";
        continue;
      }
      const body = pattern.slice(index + 1, end).replace(/^!/, "^").replace(/\\/g, "\\\\");
      source += `[${body}]`;
      index = end;
    } else if (char === "{") {
      braces += 1;
      source += "(?:";
    } else if (char === "}" && braces > 0) {
      braces -= 1;
      source += ")";
    } else if (char === "," && braces > 0) {
      source += "|";
    } else {
      const literal = char === "\\" && index + 1 < pattern.length ? pattern[(index += 1)] : char;
      source += literal.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    }
  }
  return new RegExp(`^${source}$`, "s");
}

/** Whether `relative` (with `/` separators), or a directory above it, matches a pattern. */
function isExcluded(patterns, relative) {
  const matchers = patterns.map(globToRegExp);
  const parts = relative.split("/");
  return parts.some((_part, index) => {
    const prefix = parts.slice(0, index + 1).join("/");
    return matchers.some((matcher) => matcher.test(prefix));
  });
}

module.exports = { isExcluded };
