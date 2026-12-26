import { test } from "node:test";
import assert from "node:assert/strict";

Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => null, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} } },
  addEventListener() {},
  location: { origin: "http://localhost" },
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { rowClicks } = await import("./Lists.jsx");
const { go, history, hrefOf } = await import("../router.js");

// A node of a drawn list: `closest` finds itself or the row or link it sits in.
const node = (tag, parent = null, href = null) => ({ tag, href, parent, closest(selector) {
  for (let at = this; at; at = at.parent) {
    if (selector === "[data-href]" ? at.href : selector.split(", ").includes(at.tag)) return at.tag === "row" ? { dataset: { href: at.href } } : at;
  }
  return null;
} });
const click = (target) => Object.defineProperty(new Event("click"), "target", { value: target });

test("a click anywhere on a list's row opens its address, and a click on its key link or Move menu does not", () => {
  const list = new EventTarget();
  const stop = rowClicks(list);
  const row = node("row", null, "/tasks/7");
  go("/");
  list.dispatchEvent(click(node("span", row)));
  assert.equal(hrefOf(history.location), "/tasks/7", "the title opens the task");
  go("/");
  list.dispatchEvent(click(node("a", row)));
  list.dispatchEvent(click(node("summary", node("details", row))));
  assert.equal(hrefOf(history.location), "/", "a link or a menu acts on its own");
  stop();
  list.dispatchEvent(click(node("span", row)));
  assert.equal(hrefOf(history.location), "/", "a stopped list opens nothing");
});
