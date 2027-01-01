"use strict";

const assert = require("node:assert/strict");
const test = require("node:test");

const { isExcluded } = require("../src/exclude");

test("exclude patterns match as they do on the command line", () => {
  const cases = [
    [["vendor"], "vendor/a.sql", true],
    [["vendor/**"], "vendor/deep/a.sql", true],
    [["vendor/**"], "src/vendor/a.sql", false],
    [["**/vendor/**"], "src/vendor/a.sql", true],
    [["*.gen.sql"], "models/a.gen.sql", true],
    [["models/*.sql"], "models/a.sql", true],
    [["{legacy,tmp}/**"], "tmp/a.sql", true],
    [["a?.sql"], "a1.sql", true],
    [["[!a].sql"], "a.sql", false],
    [["a.sql"], "aXsql", false],
    [[], "a.sql", false],
  ];
  for (const [patterns, relative, expected] of cases) {
    assert.equal(isExcluded(patterns, relative), expected, `${patterns} ${relative}`);
  }
});
