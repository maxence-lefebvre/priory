import { afterEach, test } from "node:test";
import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";

globalThis.localStorage = { getItem: () => null, setItem() {}, removeItem() {} };
globalThis.location = { pathname: "/work/runbooks/flags", origin: "http://localhost" };
const focused = [];
globalThis.document = {
  body: {},
  activeElement: null,
  addEventListener() {},
  querySelector: () => null,
  getElementById: (id) => ({ focus: () => focused.push(JSON.parse(decodeURIComponent(id))), scrollIntoView() {} }),
};
globalThis.requestAnimationFrame = (then) => then();
// What the page posted: the server answers each write with the id of its message.
const posted = [];
globalThis.fetch = async (path, options = {}) => {
  if (options.body) posted.push([path, JSON.parse(options.body)]);
  const body = options.body ? { ok: "sent", message: "00000000-0000-4000-8000-000000000001" } : { revision: 1, runbooks: [], folded: {} };
  return new Response(JSON.stringify(body), { status: 200 });
};
const { cursor, runbooksKey, showRunbook } = await import("./runbookkeys.js");
const { ARMING_MS, edits } = await import("./runbookedits.js");
const { forms } = await import("./runbookform.js");
const { history } = await import("./router.js");

const op = (position, title, status = "to do") => ({ position, id: `s1-${position}`, kind: "operational", operation: "command", title, status, gates: [], entries: [], pull_requests: [] });
const ORDER = [op(1, "Turn the flag on"), op(2, "Run the backfill"), op(3, "Check the totals", "done")];
const STACK = { position: 4, kind: "stack", title: "Enforcement", status: "ready to merge", entries: [], pull_requests: [] };

function show(part = {}) {
  showRunbook({ tabs: ["4", "flags", "invoices"], at: "flags", title: "Flags", batch: false, order: ORDER, steps: ORDER, compact: false, ...part });
}
const press = (key) => runbooksKey({ key });
// A turn of the event loop that the mocked clock does not hold.
const turn = () => new Promise((resolve) => setImmediate(resolve));
const under = () => cursor.get().flags;
const writes = () => posted.map(([path, body]) => `${path.replace("/api/runbooks/flags/", "")} ${JSON.stringify(body)}`);

afterEach(async () => {
  await sleep(0);
  posted.length = 0;
  focused.length = 0;
  cursor.set({});
  edits.set({ ...edits.get(), armed: null, open: null, side: null, pending: [], busy: false, note: null });
  forms.set({ ...forms.get(), drafts: {} });
  showRunbook(null);
});

test("j and k move the cursor over the steps the filter keeps, and stop at either end", () => {
  show({ steps: [ORDER[0], ORDER[2]] });
  assert.equal(press("k"), true);
  assert.equal(under(), "s1-1", "k with no cursor starts at the first step");
  press("j");
  assert.equal(under(), "s1-3", "j skips the step the filter hides");
  press("j");
  assert.equal(under(), "s1-3");
  press("k");
  assert.equal(under(), "s1-1");
});

test("a step picked in its panel is under the cursor, and a stack step takes the cursor by its place", () => {
  show({ order: [...ORDER, STACK], steps: [...ORDER, STACK] });
  edits.set({ ...edits.get(), side: { runbook: "flags", step: "s1-3" } });
  press("j");
  assert.equal(under(), "#4");
  assert.equal(press("e"), false, "a stack step has no id to act on");
  press("a");
  assert.equal(forms.get().drafts.flags.place, "end");
});

test("Shift+J and Shift+K move the step under the cursor one place, and not past either end", async () => {
  show();
  press("j");
  press("K");
  press("J");
  await sleep(0);
  assert.deepEqual(writes(), [`steps/s1-1/move {"after":"s1-2"}`]);
});

test("a adds after the step under the cursor, or at the end with none, and e edits it", () => {
  show();
  press("a");
  assert.equal(forms.get().drafts.flags.place, "end");
  forms.set({ ...forms.get(), drafts: {} });
  press("j");
  press("j");
  press("a");
  assert.equal(forms.get().drafts.flags.place, "s1-2");
  forms.set({ ...forms.get(), drafts: {} });
  press("e");
  assert.equal(forms.get().drafts.flags.step, "s1-2");
});

test("x opens the step's panel and arms Done, and a second x sends it; a step done already arms nothing", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  show();
  press("j");
  press("x");
  assert.deepEqual(edits.get().side, { runbook: "flags", step: "s1-1" });
  assert.equal(edits.get().armed?.act, "done");
  assert.deepEqual(posted, []);
  t.mock.timers.tick(ARMING_MS);
  press("x");
  await turn();
  assert.deepEqual(writes(), ["steps/s1-1/done {}"]);
  cursor.set({ flags: "s1-3" });
  press("x");
  assert.equal(edits.get().armed, null);
});

test("Shift+D arms Close, a second sends it, and a batch's runbook has no Close", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  show();
  press("D");
  assert.equal(edits.get().armed?.act, "close");
  t.mock.timers.tick(ARMING_MS);
  press("D");
  await turn();
  assert.deepEqual(writes(), ["close {}"]);
  show({ at: "4", batch: true });
  press("D");
  assert.equal(edits.get().armed, null);
});

test("m opens the menu of the step under the cursor with the focus on its first item, and Enter opens its panel on Done", () => {
  show();
  press("j");
  press("m");
  assert.deepEqual(edits.get().open, { runbook: "flags", step: "s1-1" });
  assert.deepEqual(focused.pop(), ["runbook", "flags", "s1-1", "edit"]);
  assert.equal(press("Enter"), true);
  assert.deepEqual(edits.get().side, { runbook: "flags", step: "s1-1" });
  assert.deepEqual(focused.pop(), ["runbook", "flags", "s1-1", "done"]);
});

test("[ and ] open the runbook before and after, and stop at either end", () => {
  show();
  press("]");
  assert.equal(history.location.pathname, "/work/runbooks/invoices");
  show({ at: "invoices" });
  press("]");
  assert.equal(history.location.pathname, "/work/runbooks/invoices");
  show({ at: "4" });
  press("[");
  assert.equal(history.location.pathname, "/work/runbooks/invoices");
});

test("away from the Runbooks page no key acts", () => {
  for (const key of ["j", "[", "a", "x", "D"]) assert.equal(press(key), false, key);
});

test("a held x or Shift+D arms once and never sends by itself, and its repeats press no other shortcut", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"] });
  show();
  press("j");
  for (const key of ["x", "D"]) {
    assert.equal(press(key), true);
    t.mock.timers.tick(ARMING_MS);
    for (let at = 0; at < 3; at++) assert.equal(runbooksKey({ key, repeat: true }), true, `${key} held is swallowed`);
    await turn();
    assert.deepEqual(posted, [], `${key} held sends nothing`);
    assert.equal(edits.get().armed?.act, key === "x" ? "done" : "close");
  }
  for (const key of ["J", "K", "a", "e", "m", "Enter"]) assert.equal(runbooksKey({ key, repeat: true }), true, key);
  await turn();
  assert.deepEqual([posted, edits.get().open, forms.get().drafts.flags], [[], null, undefined]);
  runbooksKey({ key: "j", repeat: true });
  assert.equal(under(), "s1-2", "j and k repeat");
});

test("e, a, x and Enter keep the words of a form that came back and waits behind the open one", () => {
  show();
  press("j");
  press("a");
  const back = { runbook: "flags", step: null, kind: "command", title: "Rotate the keys", pull_request: "", command: "bin/rotate", environment: "", place: "end", gated: null, waits: false, was: null, error: null };
  forms.set({ ...forms.get(), returned: { flags: [{ form: back, note: null, at: Date.now() }] } });
  const words = () => [forms.get().drafts.flags, ...(forms.get().returned.flags ?? []).map((each) => each.form)].filter((form) => form?.title === "Rotate the keys").length;
  for (const key of ["e", "a"]) {
    press(key);
    assert.equal(words(), 1, key);
  }
  press("x");
  assert.equal(forms.get().drafts.flags?.title, "Rotate the keys", "x closed the untouched form, so the one that came back opened");
  assert.equal(edits.get().armed, null, "x arms no Done the open form hides");
  for (const key of ["x", "Enter", "e", "a"]) {
    press(key);
    assert.equal(forms.get().drafts.flags?.title, "Rotate the keys", key);
  }
  assert.equal(edits.get().armed, null);
  forms.set({ ...forms.get(), returned: {} });
});
