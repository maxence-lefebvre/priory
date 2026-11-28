import { test } from "node:test";
import assert from "node:assert/strict";
import { bodyText, counts, keepWords, summary, usage, writer } from "./journals.js";

test("a summary is the body's summary string, else its first line", () => {
  assert.equal(summary({ summary: "Sent the report\nand more", run: 1 }), "Sent the report");
  assert.equal(summary({ run: 1 }), '{"run":1}');
  assert.equal(summary("\n# Notes\nkept"), "# Notes");
  assert.equal(summary({ summary: 7, run: 2 }), '{"summary":7,"run":2}', "a summary that is no string is not one");
  assert.equal(summary(null), "null");
});

test("the bar turns ochre over 80 % and says how much of the limit is used", () => {
  const limit = 8 * 1048576;
  assert.deepEqual(usage(0.8 * limit, limit), { pct: "80%", near: false, label: "6.4 MB of 8 MB used", short: "6.4 MB of 8 MB" });
  assert.equal(usage(765, limit).short, "1 KB of 8 MB");
  assert.equal(usage(0.81 * limit, limit).near, true);
  assert.equal(usage(2 * limit, limit).pct, "100%");
});

test("keep, counts, writers and bodies read as words", () => {
  assert.equal(keepWords(500), "Keeps its newest 500 entries.");
  assert.equal(keepWords("7776000s"), "Keeps 90 days of entries.");
  assert.equal(keepWords("7200s"), "Keeps 2 hours of entries.");
  assert.equal(counts({ entries: 1, documents: 0 }), "1 entry");
  assert.equal(counts({ entries: 214, documents: 2 }), "214 entries, 2 documents");
  assert.equal(writer({ task: "github:o/r#1" }), "task github:o/r#1");
  assert.equal(writer({ task: "" }), "imported by a person");
  assert.equal(bodyText({ a: 1 }), '{\n  "a": 1\n}');
  assert.equal(bodyText("# kept as written"), "# kept as written");
});
