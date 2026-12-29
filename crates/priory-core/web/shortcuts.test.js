import { test } from "node:test";
import assert from "node:assert/strict";
import { rowsOf, shortcut } from "./shortcuts.js";

const rows = [{ href: "/asks/1" }, { href: "/asks/2", current: true }, { href: "/asks/3" }];
// A key pressed on the page's body, or in `field`, the selector of the element it was typed in.
function press(key, part = {}, field = null) {
  const done = [];
  const target = { closest: (selector) => (field && selector.split(", ").includes(field) ? {} : null) };
  const event = { key, target, preventDefault: () => done.push("prevented") };
  shortcut(event, { at: { ask: "2", listUrl: "/?view=needs" }, rows, onBody: true, go: (href) => done.push(href), add: () => done.push("add"), find: () => done.push("find") > 0, help: () => done.push("help"), keys: () => false, now: clock, ...part });
  return done;
}
// Each press is a minute after the last, unless a test moves the clock less.
let clock = 0;
const later = (ms = 60_000) => (clock += ms);

test("? opens the shortcuts sheet", () => {
  later();
  assert.deepEqual(press("?"), ["prevented", "help"]);
});

test("G then a letter opens its panel, and G then any other key acts as that key", () => {
  for (const [letter, href] of [["d", "/"], ["a", "/history?kind=asks"], ["w", "/work"], ["h", "/history"], ["b", "/work/runbooks"]]) {
    later();
    assert.deepEqual([press("g"), (later(200), press(letter))], [[], ["prevented", href]], letter);
  }
  later();
  assert.deepEqual([press("g"), (later(200), press("x")), (later(200), press("t"))], [[], [], []]);
  later();
  assert.deepEqual([press("g"), (later(200), press("r"))], [[], []], "Runs has no chord: a run opens from its task");
  for (const [key, done] of [["Escape", ["/?view=needs"]], ["Enter", ["/asks/2"]], ["N", ["prevented", "add"]], ["j", ["/asks/3"]]]) {
    later();
    assert.deepEqual([press("g"), (later(200), press(key))], [[], done], key);
  }
});

test("G then N opens the card of the ask that ranks first, or the Desk with no open ask", () => {
  for (const [next, href] of [["laptop:4", "/?card=ask%3Alaptop%3A4"], [7, "/?card=ask%3A7"], [null, "/"], [undefined, "/"]]) {
    later();
    assert.deepEqual([press("g", { next }), (later(200), press("n", { next }))], [[], ["prevented", href]], String(next));
  }
});

test("G waits 1.5 s for its letter, then the letter is its own key again", () => {
  later();
  assert.deepEqual([press("g"), (later(1500), press("j"))], [[], ["/asks/3"]]);
});

test("with single-key shortcuts off, no character key acts, and Enter and Esc still do", () => {
  const off = { on: false, keys: () => assert.fail("a page key ran") };
  for (const key of ["j", "k", "n", "/", "?", "g", "1", "s"]) {
    later();
    assert.deepEqual(press(key, off), [], key);
  }
  later();
  assert.deepEqual([press("g", off), (later(200), press("t", off))], [[], []]);
  assert.deepEqual([press("g", { ...off, next: 7 }), (later(200), press("n", { ...off, next: 7 }))], [[], []]);
  assert.deepEqual([press("Escape", { on: false }), press("Enter", { on: false })], [["/?view=needs"], ["/asks/2"]]);
});

test("J and K move along the rows, and stop at each end", () => {
  assert.deepEqual([press("j"), press("k")], [["/asks/3"], ["/asks/1"]]);
  assert.deepEqual(press("j", { rows: [{ href: "/asks/9", current: true }] }), ["/asks/9"]);
  assert.deepEqual(press("j", { rows: [] }), []);
});

test("J and K leave a page whose rows none is open, such as History's, alone; the Desk's turns open their first", () => {
  const links = [{ href: "/asks/41" }, { href: "/asks/40" }];
  assert.deepEqual([press("j", { rows: links }), press("k", { rows: links })], [[], []]);
  assert.deepEqual(press("j", { rows: [{ href: "/?card=ask%3A4" }, { href: "/?card=ask%3A5" }] }), ["/?card=ask%3A4"]);
});

test("Enter opens the current row only when no control has the focus", () => {
  assert.deepEqual(press("Enter"), ["/asks/2"]);
  assert.deepEqual(press("Enter", { onBody: false }), []);
});

test("Esc goes back to the list the ask came from, and does nothing without one", () => {
  assert.deepEqual(press("Escape"), ["/?view=needs"]);
  assert.deepEqual(press("Escape", { at: { ask: null, listUrl: "/" } }), []);
});

test("N adds, also with an open ask, and a page's own keys come before the moves", () => {
  later();
  assert.deepEqual([press("n", { next: 7 }), press("N")], [["prevented", "add"], ["prevented", "add"]]);
  assert.deepEqual(press("Escape", { keys: () => true }), []);
});

test("/ goes to the list's search box, and types a slash where there is none", () => {
  assert.deepEqual(press("/"), ["find", "prevented"]);
  assert.deepEqual(press("/", { find: () => false }), []);
});

test("no key is a shortcut while the person types in a field, such as the Say box", () => {
  for (const field of ["textarea", "input", "select", "[contenteditable]"]) {
    later();
    assert.deepEqual([press("/", {}, field), press("n", {}, field), press("j", {}, field), press("?", {}, field), press("g", {}, field), press("t", {}, field)], [[], [], [], [], [], []], field);
  }
});

// A wide ask row as the page draws it: the row, then the question's link inside it.
function wideRow(id, current) {
  const row = { getAttribute: (name) => (name === "aria-current" ? String(current) : null), dataset: { href: `/asks/${id}` } };
  row.closest = (selector) => (selector.startsWith("tr") ? row : null);
  const link = { getAttribute: (name) => (name === "href" ? `/asks/${id}` : null), dataset: {}, closest: row.closest };
  return [row, link];
}

test("J and K move between wide ask rows whose question is a link", () => {
  later();
  const rows = rowsOf([...wideRow(3, true), ...wideRow(5, false)]);
  assert.deepEqual(rows, [{ href: "/asks/3", current: true }, { href: "/asks/5", current: false }]);
  assert.deepEqual(press("j", { rows }), ["/asks/5"]);
  const back = rowsOf([...wideRow(3, false), ...wideRow(5, true)]);
  assert.deepEqual([press("j", { rows: back }), press("k", { rows: back })], [["/asks/5"], ["/asks/3"]]);
});
