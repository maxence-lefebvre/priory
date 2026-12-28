import { test } from "node:test";
import assert from "node:assert/strict";
import { arrive, bodyText, counts, keepWords, summary, usage, writer } from "./journals.js";

test("a summary is the body's summary string, else its first line", () => {
  assert.equal(summary({ summary: "Sent the report\nand more", run: 1 }), "Sent the report");
  assert.equal(summary({ run: 1 }), '{"run":1}');
  assert.equal(summary("\n# Notes\nkept"), "Notes");
  assert.equal(summary({ summary: 7, run: 2 }), '{"summary":7,"run":2}', "a summary that is no string is not one");
  assert.equal(summary(null), "null");
  assert.equal(summary("**40 lines** of `retry.rs` read, see [the PR](https://example.com/1)\nmore"), "40 lines of retry.rs read, see the PR", "a preview shows the words, not their Markdown");
  assert.equal(summary({ summary: "- _Bumped_ 12 packages" }), "Bumped 12 packages");
});

test("the bar turns ochre over 80 % and says how much of the limit is used", () => {
  const limit = 8 * 1048576;
  assert.deepEqual(usage(0.8 * limit, limit), { pct: "80%", near: false, label: "6.4 MB of 8 MB used", short: "6.4 MB of 8 MB" });
  assert.equal(usage(765, limit).short, "1 KB of 8 MB");
  assert.equal(usage(0.81 * limit, limit).near, true);
  assert.equal(usage(2 * limit, limit).pct, "100%");
});

test("keep, counts, writers and bodies read as words", () => {
  assert.equal(keepWords(500), ", keeps its newest 500 entries");
  assert.equal(keepWords("7776000s"), ", keeps 90 days");
  assert.equal(keepWords("7200s"), ", keeps 2 hours");
  assert.equal(counts({ entries: 1, documents: 0 }), "1 entry");
  assert.equal(counts({ entries: 214, documents: 2 }), "214 entries, 2 documents");
  assert.equal(writer({ task: "github:o/r#1" }), "task github:o/r#1");
  assert.equal(writer({ task: "" }), "imported by a person");
  assert.equal(bodyText({ a: 1 }), '{\n  "a": 1\n}');
  assert.equal(bodyText("# kept as written"), "# kept as written");
});

test("a new entry fades in, an older page does not, and the pill counts only arrivals while scrolled", () => {
  let seen = arrive(null, [], null, true);
  assert.equal(arrive(seen, [], null, true), seen, "nothing read yet changes nothing, so a render settles");
  seen = arrive(seen, ["e3", "e2"], null, true);
  assert.deepEqual([...seen.fresh], [], "the first read fades nothing");
  assert.equal(arrive(seen, ["e3", "e2"], null, true), seen, "the same ids keep the same state");
  const older = arrive(seen, ["e3", "e2", "e1"], null, false);
  assert.deepEqual([older.fresh.size, older.above, older.unseen], [0, 0, 0], "an older page appends below and counts for nothing");
  const arrived = arrive(older, ["e5", "e4", "e3", "e2", "e1"], null, false);
  assert.deepEqual([...arrived.fresh], ["e5", "e4"]);
  assert.deepEqual([arrived.above, arrived.unseen], [2, 2], "two rows went above a scrolled place");
  const atTop = arrive(arrived, ["e5", "e4", "e3", "e2", "e1"], null, true);
  assert.equal(atTop.unseen, 0, "back at the top, the pill goes");
  assert.deepEqual([...arrive(atTop, ["e6", "e5", "e4", "e3", "e2", "e1"], null, true).fresh], ["e5", "e4", "e6"]);
  const kind = arrive(arrived, ["e2"], "note", false);
  assert.deepEqual([kind.fresh.size, kind.unseen], [0, 0], "another kind seeds the list again");
});
