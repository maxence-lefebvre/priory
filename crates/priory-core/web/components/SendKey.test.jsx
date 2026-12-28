import { test } from "node:test";
import assert from "node:assert/strict";
import { sendKey } from "./SendKey.jsx";

// A page of two forms, each a box and maybe a Send: `closest` finds the box's own form, as the DOM does.
function page({ ownSend = true } = {}) {
  const clicks = { own: 0, other: 0 };
  const send = (name) => ({ click: () => { clicks[name] += 1; } });
  const body = { parentElement: null, querySelector: () => send("other") };
  const own = { parentElement: body, querySelector: (selector) => (selector === "[data-sendkey]" && ownSend ? send("own") : null) };
  const box = { parentElement: own, closest: (selector) => (selector.startsWith("form") ? own : null) };
  return { box, clicks };
}

function pressed(init, options) {
  const { box, clicks } = page(options);
  let stopped = false;
  const event = { key: "Enter", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, repeat: false, keyCode: 13, nativeEvent: { isComposing: false }, currentTarget: box, preventDefault: () => { stopped = true; }, ...init };
  return { handled: sendKey(event), ...clicks, stopped };
}

test("Ctrl Enter and Cmd Enter press the box's own Send once", () => {
  assert.deepEqual(pressed({ ctrlKey: true }), { handled: true, own: 1, other: 0, stopped: true });
  assert.deepEqual(pressed({ metaKey: true }), { handled: true, own: 1, other: 0, stopped: true });
});

test("a box whose form has no Send presses nothing, though another form on the page has one", () => {
  assert.deepEqual(pressed({ ctrlKey: true }, { ownSend: false }), { handled: true, own: 0, other: 0, stopped: true });
});

test("a held key presses nothing again, and still keeps the key from the box", () => {
  assert.deepEqual(pressed({ ctrlKey: true, repeat: true }), { handled: true, own: 0, other: 0, stopped: true });
});

test("an input method's Enter, plain Enter, and Enter with Shift or Alt are the box's own", () => {
  for (const init of [{ ctrlKey: true, nativeEvent: { isComposing: true } }, { ctrlKey: true, keyCode: 229 }, {}, { ctrlKey: true, shiftKey: true }, { ctrlKey: true, altKey: true }, { ctrlKey: true, key: "a" }]) {
    assert.deepEqual(pressed(init), { handled: false, own: 0, other: 0, stopped: false }, JSON.stringify(init));
  }
});
