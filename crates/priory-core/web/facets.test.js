import { test } from "node:test";
import assert from "node:assert/strict";
import { pickEdge } from "./facets.js";

const panel = { left: 16, right: 784 };

test("a menu opens under its chip, from the chip's left edge, while it fits the panel", () => {
  assert.equal(pickEdge({ left: 300, right: 380 }, 160, panel), "start");
  assert.equal(pickEdge({ left: 624, right: 700 }, 160, panel), "start");
});

test("a menu that would cross the panel's right edge lines up with its chip's right edge", () => {
  assert.equal(pickEdge({ left: 680, right: 760 }, 160, panel), "end");
});

test("a menu wider than the room on both sides opens to the side with more room", () => {
  const phone = { left: 16, right: 344 };
  assert.equal(pickEdge({ left: 40, right: 110 }, 400, phone), "start");
  assert.equal(pickEdge({ left: 250, right: 330 }, 400, phone), "end");
});
