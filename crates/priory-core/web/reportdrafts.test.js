import { test } from "node:test";
import assert from "node:assert/strict";
import { MOST, REMOTE_BYTES, commentOf, draftsOf, keepDraft, partsOf, stoppedWords, storedOf } from "./reportdrafts.js";

const withId = { id: '["sentry","eng-2413"]', target: "eng-2413", section: "sentry", index: 1, quote: "ENG-2413 Private fonts show" };
const bare = { id: '["reading",0]', target: null, section: "reading", index: 0, quote: "OpenTelemetry GenAI" };
const rows = new Map([withId, bare].map((row) => [row.id, row]));

test("a draft is kept per row, added last, edited in place, and dropped once blank", () => {
  const one = keepDraft([], withId, "Check the release branch");
  const two = keepDraft(one, bare, "Worth reading?");
  assert.deepEqual(two.map((draft) => draft.row), [withId.id, bare.id]);
  assert.equal(keepDraft(two, withId, "Edited")[0].text, "Edited");
  assert.deepEqual(keepDraft(two, withId, "  ").map((draft) => draft.row), [bare.id]);
  assert.equal(keepDraft(two, { ...bare, id: '["reading",1]' }, " "), two, "a blank new draft changes nothing");
});

test("kept drafts that do not parse as drafts are dropped", () => {
  assert.deepEqual(draftsOf([{ row: "a", quote: "q", text: "t" }, { row: 3, text: "t" }, { row: "b", text: "" }, null]), [{ row: "a", quote: "q", text: "t" }]);
  assert.deepEqual(draftsOf("not a list"), []);
});

test("a row with an id is named by it, one without by its section and place, and a gone row's draft goes on the report with its quote", () => {
  assert.deepEqual(commentOf({ row: withId.id, quote: withId.quote, text: "Why?" }, rows), { row: "eng-2413", text: "Why?" });
  assert.deepEqual(commentOf({ row: bare.id, quote: bare.quote, text: "Read it" }, rows), { anchor: { kind: "row", section: "reading", index: 0 }, text: "Read it" });
  assert.deepEqual(commentOf({ row: '["sentry","eng-1"]', quote: "ENG-1 Old row", text: "Still?" }, rows), { anchor: { kind: "headline" }, text: "On “ENG-1 Old row”, which this report no longer shows:\nStill?" });
});

test("a send goes in parts of at most 20, and on another runner's report under its byte limit too", () => {
  const small = Array.from({ length: 45 }, (_, at) => ({ row: `r${at}`, text: "x" }));
  assert.deepEqual(partsOf(small, { remote: false }).map((part) => part.length), [MOST, MOST, 5]);
  const big = Array.from({ length: 20 }, (_, at) => ({ row: `r${at}`, text: "y".repeat(4096) }));
  assert.deepEqual(partsOf(big, { remote: false }).map((part) => part.length), [20], "this machine's daemon takes 20 of 4 KB at once");
  const remote = partsOf(big, { remote: true });
  assert.deepEqual(remote.map((part) => part.length), [14, 6]);
  assert.ok(remote.every((part) => JSON.stringify(part.map((index) => big[index])).length <= REMOTE_BYTES));
  assert.deepEqual(remote.flat(), big.map((_, at) => at), "the parts keep the drafts' order");
});

test("a stored send names its threads and the report's new revision", () => {
  assert.deepEqual(storedOf("comments 7, 8 on task 1's report at revision 5"), { threads: [7, 8], revision: 5 });
  assert.deepEqual(storedOf("comment 9 on task 1's report at revision 6"), { threads: [9], revision: 6 });
  assert.equal(storedOf(undefined), null);
});

test("a stopped send says how many went and that the rest are kept", () => {
  assert.equal(stoppedWords(0, 3, "The report changed."), "Not sent. Your 3 drafts are kept, as you wrote them. The report changed.");
  assert.equal(stoppedWords(20, 25, "The connection dropped."), "20 of 25 sent. The other 5 are kept as drafts. The connection dropped.");
  assert.equal(stoppedWords(20, 21, "x"), "20 of 21 sent. The other 1 is kept as a draft. x");
});
