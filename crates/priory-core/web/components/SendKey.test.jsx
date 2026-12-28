import { test } from "node:test";
import assert from "node:assert/strict";
import { sendKey } from "./SendKey.jsx";

// A box inside a group inside a form whose Send carries the mark: the key climbs to it.
function pressed(init) {
  let clicks = 0;
  let stopped = false;
  const button = { click: () => { clicks += 1; } };
  const form = { parentElement: null, querySelector: () => button };
  const group = { parentElement: form, querySelector: () => null };
  const event = { key: "Enter", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, repeat: false, keyCode: 13, nativeEvent: { isComposing: false }, currentTarget: { parentElement: group }, preventDefault: () => { stopped = true; }, ...init };
  return { handled: sendKey(event), clicks, stopped };
}

test("Ctrl Enter and Cmd Enter press the box's Send once", () => {
  assert.deepEqual(pressed({ ctrlKey: true }), { handled: true, clicks: 1, stopped: true });
  assert.deepEqual(pressed({ metaKey: true }), { handled: true, clicks: 1, stopped: true });
});

test("a held key presses nothing again, and still keeps the key from the box", () => {
  assert.deepEqual(pressed({ ctrlKey: true, repeat: true }), { handled: true, clicks: 0, stopped: true });
});

test("an input method's Enter, plain Enter, and Enter with Shift or Alt are the box's own", () => {
  for (const init of [{ ctrlKey: true, nativeEvent: { isComposing: true } }, { ctrlKey: true, keyCode: 229 }, {}, { ctrlKey: true, shiftKey: true }, { ctrlKey: true, altKey: true }, { ctrlKey: true, key: "a" }]) {
    assert.deepEqual(pressed(init), { handled: false, clicks: 0, stopped: false }, JSON.stringify(init));
  }
});
