import { test } from "node:test";
import assert from "node:assert/strict";
import { EMPTY, folded, isViewed, load, save, viewed } from "./reviewed.js";

function memory() {
  const items = new Map();
  return {
    get length() { return items.size; },
    key: (at) => [...items.keys()][at] ?? null,
    getItem: (key) => items.get(key) ?? null,
    setItem: (key, value) => items.set(key, String(value)),
    removeItem: (key) => items.delete(key),
  };
}

test("a push in the middle of a review clears viewed only for the files it changed", () => {
  const before = [
    { path: "a.rs", status: "modified", new_blob: "a1" },
    { path: "b.rs", status: "modified", new_blob: "b1" },
    { path: "gone.rs", status: "deleted", old_blob: "g1", new_blob: "0000" },
  ];
  let marks = EMPTY;
  for (const file of before) marks = viewed(marks, file, true);
  const storage = memory();
  save(storage, "owner/repo#7", marks);

  const after = [{ ...before[0], new_blob: "a2" }, before[1], before[2], { path: "new.rs", status: "added", new_blob: "n1" }];
  const kept = load(storage, "owner/repo#7");
  assert.deepEqual(after.map((file) => isViewed(kept, file)), [false, true, true, false]);
  assert.equal(isViewed(viewed(kept, after[1], false), after[1]), false);
});

test("folds are kept per pull request, and a broken or missing record reads as none", () => {
  const storage = memory();
  save(storage, "owner/repo#7", folded(EMPTY, ["crates", "docs"], true));
  save(storage, "owner/repo#8", folded(EMPTY, ["web"], true));
  assert.deepEqual(load(storage, "owner/repo#7").folded, ["crates", "docs"]);
  assert.deepEqual(folded(load(storage, "owner/repo#7"), ["docs"], false).folded, ["crates"]);
  storage.setItem("priory.review.owner/repo#9", "{not json");
  assert.equal(load(storage, "owner/repo#9"), EMPTY);
  assert.equal(load(storage, "owner/repo#10"), EMPTY);
});

test("past 50 pull requests the oldest is forgotten, and a refused write keeps the page going", () => {
  const storage = memory();
  for (let n = 1; n <= 51; n += 1) save(storage, `owner/repo#${n}`, EMPTY, n);
  assert.equal(storage.length, 50);
  assert.equal(storage.getItem("priory.review.owner/repo#1"), null);
  const full = { ...memory(), setItem: () => { throw new Error("QuotaExceededError"); } };
  assert.doesNotThrow(() => save(full, "owner/repo#1", EMPTY));
});

test("a change of mode or of the old side makes a viewed file another one, which shows as not viewed", () => {
  const file = { path: "run.sh", status: "modified", old_blob: "o1", new_blob: "n1", old_mode: "100644", new_mode: "100644" };
  const marks = viewed(EMPTY, file, true);
  assert.equal(isViewed(marks, file), true);
  assert.equal(isViewed(marks, { ...file, new_mode: "100755" }), false, "chmod +x on the same lines");
  assert.equal(isViewed(marks, { ...file, old_blob: "o2" }), false, "the base moved under the same new side");
  const twin = { ...file, path: "bad\uFFFD.sh", readable: false };
  const other = { ...twin, old_blob: "o3", new_blob: "n3" };
  assert.deepEqual([isViewed(viewed(EMPTY, twin, true), twin), isViewed(viewed(EMPTY, twin, true), other)], [true, false], "two names that read as one path");
});
