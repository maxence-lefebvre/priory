import { test } from "node:test";
import assert from "node:assert/strict";
import { shortcut } from "./shortcuts.js";

const rows = [{ href: "/asks/1" }, { href: "/asks/2", current: true }, { href: "/asks/3" }];
// A key pressed on the page's body, or in `field`, the selector of the element it was typed in.
function press(key, part = {}, field = null) {
  const done = [];
  const target = { closest: (selector) => (field && selector.split(", ").includes(field) ? {} : null) };
  const event = { key, target, preventDefault: () => done.push("prevented") };
  shortcut(event, { at: { ask: "2", listUrl: "/?view=needs" }, rows, onBody: true, go: (href) => done.push(href), add: () => done.push("add"), find: () => done.push("find") > 0, keys: () => false, ...part });
  return done;
}

test("J and K move along the rows, and stop at each end", () => {
  assert.deepEqual([press("j"), press("k")], [["/asks/3"], ["/asks/1"]]);
  assert.deepEqual(press("j", { rows: [{ href: "/asks/9", current: true }] }), ["/asks/9"]);
  assert.deepEqual(press("j", { rows: [] }), []);
});

test("Enter opens the current row only when no control has the focus", () => {
  assert.deepEqual(press("Enter"), ["/asks/2"]);
  assert.deepEqual(press("Enter", { onBody: false }), []);
});

test("Esc goes back to the list the ask came from, and does nothing without one", () => {
  assert.deepEqual(press("Escape"), ["/?view=needs"]);
  assert.deepEqual(press("Escape", { at: { ask: null, listUrl: "/" } }), []);
});

test("N adds, and a page's own keys come before the moves", () => {
  assert.deepEqual([press("n"), press("N")], [["prevented", "add"], ["prevented", "add"]]);
  assert.deepEqual(press("Escape", { keys: () => true }), []);
});

test("/ goes to the list's search box, and types a slash where there is none", () => {
  assert.deepEqual(press("/"), ["find", "prevented"]);
  assert.deepEqual(press("/", { find: () => false }), []);
});

test("no key is a shortcut while the person types in a field, such as the Say box", () => {
  for (const field of ["textarea", "input", "select", "[contenteditable]"]) {
    assert.deepEqual([press("/", {}, field), press("n", {}, field), press("j", {}, field)], [[], [], []], field);
  }
});
