import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";

const kept = new Map();
globalThis.localStorage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), removeItem: (key) => kept.delete(key) };
const { keepDrafts, keptDrafts } = await import("./keptdrafts.js");
const { store } = await import("./store.js");

beforeEach(() => kept.clear());

test("words typed survive a reload, and a sent or emptied box keeps nothing", () => {
  const page = store({ drafts: new Map() });
  keepDrafts("answers", page, (value) => value.drafts);
  page.set({ drafts: new Map([[3, "use staging-c"], ["laptop:4", "  "]]) });
  // A reload reads the same browser's words again: the empty box is not kept.
  assert.deepEqual([...keptDrafts("answers")], [[3, "use staging-c"]]);
  page.set({ drafts: new Map() });
  assert.equal(kept.has("priory.drafts.answers"), false);
  assert.deepEqual([...keptDrafts("answers")], []);
});

test("a change of the store's other parts writes nothing", () => {
  const drafts = new Map([[3, "words"]]);
  const page = store({ drafts, pending: null });
  keepDrafts("answers", page, (value) => value.drafts);
  page.set({ drafts, pending: { id: 3 } });
  assert.equal(kept.has("priory.drafts.answers"), false);
});

test("a broken or foreign entry reads as no draft", () => {
  kept.set("priory.drafts.talk", "{not json");
  assert.deepEqual([...keptDrafts("talk")], []);
  assert.equal(kept.has("priory.drafts.talk"), false);
  kept.set("priory.drafts.talk", JSON.stringify([["bonjour", 7], ["lookout", "hello"], "x"]));
  assert.deepEqual([...keptDrafts("talk")], [["lookout", "hello"]]);
});

test("at most 50 boxes are kept, the newest", () => {
  const page = store({ drafts: new Map() });
  keepDrafts("answers", page, (value) => value.drafts);
  page.set({ drafts: new Map(Array.from({ length: 60 }, (_, at) => [at, `words ${at}`])) });
  const back = keptDrafts("answers");
  assert.equal(back.size, 50);
  assert.equal(back.has(10), true);
  assert.equal(back.has(9), false);
});
