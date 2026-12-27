import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { answerCobalt, offersCobalt, pick } from "./appearance.js";

let kept;
beforeEach(() => {
  kept = new Map();
  globalThis.localStorage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, String(value)) };
  globalThis.document = { documentElement: { dataset: { theme: "cobalt", mode: "system" } } };
});

test("a device that never picked a theme gets Cobalt with no offer, and one that picked Cobalt none either", () => {
  assert.equal(offersCobalt(), false);
  pick("theme", "cobalt");
  assert.equal(offersCobalt(), false);
});

test("pinning the mode keeps no theme, so it never stands for a pick", () => {
  pick("mode", "dark");
  assert.deepEqual([...kept], [["priory.mode", "dark"]]);
  assert.equal(offersCobalt(), false);
});

test("a picked theme gets the offer once: Try switches to Cobalt, Close keeps the theme, and neither offers again", () => {
  for (const [tried, theme] of [[true, "cobalt"], [false, "graphite"]]) {
    kept.clear();
    pick("theme", "graphite");
    assert.equal(offersCobalt(), true);
    answerCobalt(tried);
    assert.equal(document.documentElement.dataset.theme, theme);
    assert.equal(kept.get("priory.theme"), theme);
    assert.equal(offersCobalt(), false);
  }
});
