import { test } from "node:test";
import assert from "node:assert/strict";
import { countView } from "./count.js";
import { clock } from "./times.js";

const NOW = Date.parse("2027-01-21T14:17:00Z");
const count = {
  unit: "operation", units: "operations", started: "2027-01-21T14:05:00Z", commit: "3f2a1c9d".padEnd(40, "0"), branch: "main",
  total: 256, merged: 131, in_pull_request: 41, left: 83, set_aside: 1, failed: null,
};

test("the answer leaves out the units set aside, and the key names every part in words", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: NOW });
  const view = countView(count);

  assert.deepEqual(view.answer, { merged: 131, rest: "of 255 operations merged" });
  assert.deepEqual(view.parts.map((part) => part.words), ["131 merged", "41 in a pull request", "83 left", "1 set aside"]);
  assert.equal(`${view.counted}${view.commit}, ${view.ago}.`, `Counted at ${clock(count.started)} on main 3f2a1c9, 12 min ago.`);
  assert.equal(countView({ ...count, set_aside: 0 }).parts.length, 3, "no unit set aside, no part for it");
  assert.equal(countView({ ...count, total: 1, merged: 1, in_pull_request: 0, left: 0, set_aside: 0 }).answer.rest, "of 1 operation merged");
});

test("a failed newest run says so over the old numbers, with their time, and no Counted at", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: NOW + 2 * 3600_000 });
  const failed = { started: "2027-01-21T16:05:00Z", reason: "It timed out after 120 s." };
  const view = countView({ ...count, failed });

  assert.equal(view.counted, null);
  assert.deepEqual(view.failed, {
    head: `The count at ${clock(failed.started)} failed.`,
    why: `It timed out after 120 s. These numbers are from ${clock(count.started)}, 2 h ago.`,
  });
  assert.equal(countView({ unit: null, units: null, failed }).failed.why, "It timed out after 120 s. No count has worked yet.");
  assert.equal(countView({ unit: null, units: null, failed }).answer, null);
  assert.equal(countView(undefined), null);
});
