import { test } from "node:test";
import assert from "node:assert/strict";
import { faceIndex, faces } from "./faces.js";

test("a folder name draws the same face on every machine and after a restart", () => {
  assert.equal(faceIndex("builder"), faceIndex("builder"));
  assert.deepEqual(["builder", "scout", "scribe", "porter"].map(faceIndex), [8, 5, 3, 9], "FNV-1a pinned: a change here repaints every agent");
});

test("a name whose face an earlier name took takes the next free face, in sort order", () => {
  const [a, b] = clash();
  const found = faces([b, a, a]);
  assert.equal(found.get(a), faceIndex(a), "the first in sort order keeps its own");
  assert.equal(found.get(b), (faceIndex(a) + 1) % 12);
  assert.deepEqual(faces([a, b]), found, "the order names arrive in changes nothing");
});

test("12 agents get 12 faces, and a 13th shares its own", () => {
  const names = Array.from({ length: 13 }, (_, at) => `agent-${at}`).sort();
  const found = faces(names);
  assert.equal(new Set(names.slice(0, 12).map((name) => found.get(name))).size, 12);
  assert.equal(found.get("agent-9"), faceIndex("agent-9"), "the 13th in sort order, past every free face");
});

// Two names that hash to one face.
function clash() {
  const seen = new Map();
  for (let at = 0; ; at += 1) {
    const name = `agent-${at}`;
    const face = faceIndex(name);
    if (seen.has(face)) return [seen.get(face), name].sort();
    seen.set(face, name);
  }
}
