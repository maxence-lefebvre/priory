import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";

const stored = new Map();
globalThis.localStorage = { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value), removeItem: (key) => stored.delete(key) };
globalThis.location = { pathname: "/runbooks/five" };
globalThis.document = { body: {}, activeElement: null, addEventListener() {} };
globalThis.window = { addEventListener() {} };
const { edits } = await import("./runbookedits.js");
const { closeForm, forms, openForm, openStep, pullKey, saveForm, sendNote, typeForm, typeNote } = await import("./runbookform.js");

let sent;
beforeEach(() => {
  sent = [];
  let count = 0;
  globalThis.fetch = async (path, options) => {
    if (!options.body) return new Response(JSON.stringify({ revision: 1, runbooks: [], folded: {} }), { status: 200 });
    count += 1;
    sent.push([path, JSON.parse(options.body)]);
    const message = `00000000-0000-4000-8000-${String(count).padStart(12, "0")}`;
    return new Response(JSON.stringify({ ok: "sent", message, ...(path.endsWith("/steps") ? { id: "s000001" } : {}) }), { status: 200 });
  };
  edits.set({ ...edits.get(), busy: false, note: null, pending: [] });
  closeForm();
});

const step = (id, at, extra = {}) => ({ id, position: at + 1, kind: "operational", operation: "command", title: id.toUpperCase(), status: "to do", command: null, environment: null, pull_request: null, gates: [], entries: [], pull_requests: [], ...extra });
const STEPS = [step("a", 0), step("b", 1, { command: "make b", environment: "prod" }), step("c", 2, { gates: [{ after: "b", after_position: 2, moment: "start", met: false }] })];

test("a pull request reads from its link, owner/name#12 or its key, and nothing else", () => {
  assert.equal(pullKey("https://github.com/acme/shop/pull/301"), "github:acme/shop#301");
  assert.equal(pullKey(" acme/shop#302 "), "github:acme/shop#302");
  assert.equal(pullKey("github:acme/shop#303"), "github:acme/shop#303");
  assert.equal(pullKey("#304"), null);
  assert.equal(pullKey("../shop#3"), null);
});

test("Save step adds after the step picked, then makes the step after it wait on the new one", async () => {
  openForm("five", STEPS, null, "a");
  typeForm({ kind: "command", title: "Backfill", command: "make backfill", waits: true });
  await saveForm(STEPS);
  assert.deepEqual(sent, [
    ["/api/runbooks/five/steps", { kind: "command", title: "Backfill", command: "make backfill", after: "a" }],
    ["/api/runbooks/five/gates", { step: "b", after: "s000001", moment: "start" }],
  ]);
  assert.equal(forms.get().form, null, "the form closes as it sends");
});

test("an edit sends only what changed, clears an emptied field, and takes back the gate it unticked", async () => {
  openForm("five", STEPS, STEPS[1]);
  assert.equal(forms.get().form.waits, true, "step c waits on b");
  typeForm({ title: "Build", environment: "", waits: false });
  await saveForm(STEPS);
  assert.deepEqual(sent.map(([path, body]) => [path.replace("/api/runbooks/five", ""), body]), [
    ["/steps/b/edit", { title: "Build", environment: "" }],
    ["/gates", { step: "c", after: "b", remove: true }],
  ]);
});

test("an edit that moves the step sends its one place, and gates the step that follows it there", async () => {
  openForm("five", STEPS, STEPS[2]);
  typeForm({ place: "top", waits: true });
  await saveForm(STEPS);
  assert.deepEqual(sent.map(([path, body]) => [path.replace("/api/runbooks/five", ""), body]), [
    ["/steps/c/move", { top: true }],
    ["/gates", { step: "a", after: "c", moment: "start" }],
  ]);
});

test("a pull request step needs its pull request, and a command its title, before it sends", async () => {
  openForm("five", STEPS);
  typeForm({ pull_request: "#12" });
  await saveForm(STEPS);
  assert.match(forms.get().form.error, /owner\/name#12/);
  typeForm({ kind: "command", title: " " });
  await saveForm(STEPS);
  assert.equal(forms.get().form.error, "Give the step a title.");
  assert.deepEqual(sent, []);
});

test("the open form and an unsent note are kept on the device, so a reload draws them again", async () => {
  openForm("five", STEPS, STEPS[0]);
  typeForm({ title: "Half typed" });
  typeNote("five", "Note in progress");
  const fresh = await import(`./runbookform.js?reload=${Math.random()}`);
  assert.equal(fresh.forms.get().form.title, "Half typed");
  assert.equal(fresh.forms.get().notes.five, "Note in progress");
  await sendNote("five");
  assert.deepEqual(sent, [["/api/runbooks/five/notes", { text: "Note in progress" }]]);
  assert.equal(forms.get().notes.five, "");
});

test("a row press closes a form left as it opened, and leaves one the person typed in", () => {
  openForm("five", STEPS, STEPS[0]);
  assert.equal(openStep("five", "b"), true);
  assert.equal(forms.get().form, null);
  assert.deepEqual(edits.get().side, { runbook: "five", step: "b" });
  openForm("five", STEPS);
  typeForm({ title: "Typed" });
  assert.equal(openStep("five", "c"), false);
  assert.equal(forms.get().form.title, "Typed");
});
