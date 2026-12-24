import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";

globalThis.localStorage = { getItem: () => null, setItem() {}, removeItem() {} };
const { keepDraft, keepOpen, planDrafts, sent } = await import("./plandrafts.js");

const KEY = "3\n/w/3/.priory/plan.md";
beforeEach(() => planDrafts.set(new Map()));

test("a stored comment clears its draft only while the text is what was sent", () => {
  keepDraft(KEY, { text: "Why a bump?", selected: { from: 3, to: 3 }, quote: "- a bump", revision: 2 });
  keepDraft(KEY, { text: "Why a bump? And a ramp?" });
  sent(KEY, "Why a bump?");
  assert.equal(planDrafts.get().get(KEY).text, "Why a bump? And a ramp?", "text typed while the send was in flight stays");
  sent(KEY, "Why a bump? And a ramp?");
  assert.equal(planDrafts.get().has(KEY), false, "a send with no newer text drops the entry");
  keepDraft(KEY, { text: "x", raw: true });
  sent(KEY, "x");
  assert.deepEqual(planDrafts.get().get(KEY)?.raw, true, "Source lines, when picked, stay picked");
  assert.equal(planDrafts.get().get(KEY).text, "");
});

test("a draft goes once its ask is no longer open, and an open one stays", () => {
  keepDraft(KEY, { text: "a" });
  keepDraft("laptop:4\n/w/5/.priory/plan.md", { text: "b" });
  keepDraft("7\n", { text: "c" });
  keepOpen([{ id: 3, state: "open" }, { id: "laptop:4", state: "open" }, { id: 7, state: "answered" }]);
  assert.deepEqual([...planDrafts.get().keys()], [KEY, "laptop:4\n/w/5/.priory/plan.md"]);
  keepOpen([{ id: 7, state: "answered" }]);
  assert.equal(planDrafts.get().size, 0, "an ask the list no longer holds open is closed");
});
