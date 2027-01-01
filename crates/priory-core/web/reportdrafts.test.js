import { test } from "node:test";
import assert from "node:assert/strict";
import { MOST, REMOTE_BYTES, commentOf, draftsOf, keepDraft, partsOf, placeDrafts, placeOf, stoppedWords, storedOf, unsureOf } from "./reportdrafts.js";

const rowPart = (section, index, target, quote) => ({ id: JSON.stringify([section, target ?? index]), kind: "row", target, section, index, quote, anchor: { kind: "row", section, index } });
const withId = rowPart("sentry", 1, "eng-2413", "ENG-2413 Private fonts show");
const bare = rowPart("reading", 0, null, "OpenTelemetry GenAI");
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

test("a draft on a row without an id follows its quote when a rewrite moves the row, and is gone when no one row reads as it", () => {
  const added = rowPart("reading", 0, null, "A new link");
  const shifted = { ...rowPart("reading", 1, null, bare.quote) };
  const after = new Map([withId, added, shifted].map((row) => [row.id, row]));
  const drafts = [{ row: withId.id, quote: withId.quote, text: "Why?" }, { row: bare.id, quote: bare.quote, text: "Read it" }];
  const placed = placeDrafts(drafts, after);
  assert.deepEqual(placed.map((draft) => draft.row), [withId.id, shifted.id]);
  assert.deepEqual(commentOf(placed[1], after), { anchor: { kind: "row", section: "reading", index: 1 }, text: "Read it" });
  assert.equal(placeDrafts(placed, after), placed, "drafts already on their rows stay the same list");
  // Two rows read as the quote: the draft cannot tell which, so it is gone.
  const twice = new Map([added, shifted, rowPart("reading", 2, null, bare.quote)].map((row) => [row.id, row]));
  const gone = placeOf(drafts[1], twice);
  assert.equal(twice.has(gone), false);
  assert.equal(commentOf({ ...drafts[1], row: gone }, twice).anchor.kind, "headline");
  // A row with an id keeps its draft by the id, whatever it reads now.
  assert.equal(placeOf({ row: withId.id, quote: "What it read before" }, after), withId.id);
  // A row another draft sits on is not taken.
  assert.equal(placeOf(drafts[1], after, new Set([shifted.id])), '["reading",null,0]');
});

test("an unconfirmed send keeps its body as it went, call id included, or is nothing", () => {
  const body = { report: "21", revision: 3, comments: [{ row: "eng-2413", text: "Why?" }], call: "c1" };
  assert.deepEqual(unsureOf({ body, drafts: [{ row: withId.id, quote: withId.quote, text: "Why?" }] }), { body, drafts: [{ row: withId.id, quote: withId.quote, text: "Why?" }] });
  assert.equal(unsureOf({ body: { ...body, call: undefined } }), null);
  assert.equal(unsureOf(null), null);
});

const blockPart = (kind, section, key, quote) => ({ id: JSON.stringify([kind, section, key]), kind, target: null, section, index: typeof key === "number" ? key : null, quote,
  anchor: { kind, section, ...(typeof key === "number" ? { index: key } : { label: key }) } });

test("a draft on a number or a chart point follows its label, and one on a paragraph or a table row its quote", () => {
  const stat = blockPart("stat", "numbers", "Orders", "Orders: 41 (was 35)");
  const paragraph = blockPart("prose", "notes", 0, "Thursday was the last day.");
  const cells = blockPart("table", "stock", 0, "Mug · 4");
  const drafts = [stat, paragraph, cells].map((part) => ({ row: part.id, quote: part.quote, text: "Why?" }));
  // The agent wrote again: the number reads 44, a paragraph came first, and the table lost its row.
  const after = new Map([
    { ...stat, quote: "Orders: 44 (was 35)" }, blockPart("prose", "notes", 0, "A new first paragraph."), blockPart("prose", "notes", 1, paragraph.quote), blockPart("table", "stock", 0, "Bowl · 18"),
  ].map((part) => [part.id, part]));
  const placed = placeDrafts(drafts, after);
  assert.deepEqual(placed.map((draft) => draft.row), [stat.id, '["prose","notes",1]', '["table","stock",null,0]']);
  assert.deepEqual(placed.map((draft) => commentOf(draft, after)), [
    { anchor: { kind: "stat", section: "numbers", label: "Orders" }, text: "Why?" },
    { anchor: { kind: "prose", section: "notes", index: 1 }, text: "Why?" },
    { anchor: { kind: "headline" }, text: "On “Mug · 4”, which this report no longer shows:\nWhy?" },
  ]);
  // A number whose label is gone keeps its id, and comes back with its label.
  assert.equal(placeOf(drafts[0], new Map()), stat.id);
});
