import { test } from "node:test";
import assert from "node:assert/strict";
import { closeOnBack } from "./sheets.js";

test("a sheet closes on the person's own Back or Forward, and never on the app's own move", () => {
  const target = new EventTarget();
  let closed = 0;
  const dialog = { open: true, close: () => { closed += 1; } };
  const stop = closeOnBack(dialog, target);
  target.dispatchEvent(new Event("pushstate"));
  target.dispatchEvent(new Event("replacestate"));
  assert.equal(closed, 0, "the Desk landing late or an answer moving on keeps the search open");
  target.dispatchEvent(new Event("popstate"));
  assert.equal(closed, 1);
  dialog.open = false;
  target.dispatchEvent(new Event("popstate"));
  assert.equal(closed, 1, "a closed sheet stays closed");
  stop();
  dialog.open = true;
  target.dispatchEvent(new Event("popstate"));
  assert.equal(closed, 1);
});
