import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";

globalThis.localStorage = { getItem: () => null, setItem() {}, removeItem() {} };
// The page's focus and the listeners a write leaves for the person's next press.
const listeners = new Map();
globalThis.document = {
  body: { id: "body" },
  activeElement: null,
  addEventListener: (type, listener) => listeners.set(type, listener),
};
const { edits, keysHeld, moveBody, moveStep, previewWords, removeStep, startRunbook, startable, typeDraft } = await import("./runbookedits.js");

let answers;
let sent;
beforeEach(() => {
  sent = [];
  answers = [];
  globalThis.fetch = async (path, options) => {
    sent.push([path, JSON.parse(options.body)]);
    const { status, body } = answers.shift() ?? { status: 200, body: { ok: "done" } };
    return new Response(JSON.stringify(body), { status });
  };
  edits.set({ ...edits.get(), draft: { title: "", lines: "", repo: "" }, preview: null, previewed: null, open: null, armed: null, busy: false, note: null });
  document.activeElement = document.body;
});

const STEPS = [{ id: "a", position: 1 }, { id: "b", position: 2 }, { id: "c", position: 3 }];

test("the preview counts each kind of step it lists", () => {
  const pull = (n) => ({ kind: "pull_request", pull_request: `github:acme/shop#${n}`, title: null });
  const six = [pull(301), pull(302), pull(303), { kind: "command", title: "make backfill", command: "make backfill" }, pull(304), pull(305)];
  assert.equal(previewWords(six), "6 steps: 5 pull requests and 1 command.");
  assert.equal(previewWords([pull(1), { kind: "command", title: "Check the totals" }]), "2 steps: 1 pull request and 1 other step.");
  assert.equal(previewWords([pull(1), { kind: "command", title: "x", command: "x" }, { kind: "command", title: "y" }]), "3 steps: 1 pull request, 1 command and 1 other step.");
});

test("Start runbook stays off without a title, with a refused line, an empty list or a preview of an older list", () => {
  const draft = { title: "Review", lines: "#1", repo: "acme/shop" };
  const read = { draft, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1", busy: false };
  assert.equal(startable(read), true);
  assert.equal(startable({ ...read, draft: { ...draft, title: " " } }), false);
  assert.equal(startable({ ...read, preview: { error: "Line 2 names acme/shop#1 again, after line 1." } }), false);
  assert.equal(startable({ ...read, preview: { steps: [] } }), false);
  assert.equal(startable({ ...read, previewed: "#2" }), false);
  assert.equal(startable({ ...read, busy: true }), false);
});

test("the preview reads the list once typing pauses, and a refused line keeps its words", async () => {
  answers.push({ status: 422, body: { error: "Line 2 names acme/shop#1 again, after line 1." } });
  typeDraft({ title: "Review", repo: "acme/shop" });
  typeDraft({ lines: "#1\n#1" });
  await new Promise((done) => setTimeout(done, 400));
  assert.deepEqual(sent, [["/api/runbooks", { title: "Review", lines: ["#1", "#1"], repo: "acme/shop", preview: true }]]);
  assert.deepEqual(edits.get().preview, { error: "Line 2 names acme/shop#1 again, after line 1." });
  assert.equal(startable(edits.get()), false);
});

test("a move sends one place, and none from where the step already is", () => {
  assert.deepEqual(moveBody(STEPS, "b", "up"), { before: "a" });
  assert.deepEqual(moveBody(STEPS, "b", "down"), { after: "c" });
  assert.deepEqual(moveBody(STEPS, "c", "top"), { top: true });
  assert.deepEqual(moveBody(STEPS, "a", "c"), { after: "c" });
  assert.equal(moveBody(STEPS, "a", "up"), null);
  assert.equal(moveBody(STEPS, "c", "down"), null);
  assert.equal(moveBody(STEPS, "a", "top"), null);
  assert.equal(moveBody(STEPS, "c", "b"), null, "c already follows b");
});

test("Move up posts the one move to the step's endpoint", async () => {
  await moveStep("invoice-review", STEPS, "b", "up");
  assert.deepEqual(sent, [["/api/runbooks/invoice-review/steps/b/move", { before: "a" }]]);
});

test("Remove arms on its first press and sends on the second", async () => {
  await removeStep("4", "b");
  assert.deepEqual(sent, []);
  assert.equal(edits.get().armed.step, "b");
  await removeStep("4", "b");
  assert.deepEqual(sent, [["/api/runbooks/4/steps/b/remove", {}]]);
  assert.equal(edits.get().armed, null);
});

test("a start that answers 504 says it may be saved, keeps the form and never sends again by itself", async () => {
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "acme/shop" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1" });
  answers.push({ status: 504, body: { error: "the log may hold it" } });
  const opened = [];
  await startRunbook((href) => opened.push(href));
  await new Promise((done) => setTimeout(done, 50));
  assert.equal(sent.length, 1);
  assert.deepEqual(opened, []);
  assert.match(edits.get().note, /^Priory may have saved this but did not confirm it\. The page read the runbooks again/);
  assert.equal(edits.get().draft.title, "Review");
});

test("a start that lands opens the new runbook and empties the form", async () => {
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1" });
  answers.push({ status: 200, body: { ok: "runbook:review" } });
  const opened = [];
  await startRunbook((href) => opened.push(href));
  assert.deepEqual(sent, [["/api/runbooks", { title: "Review", lines: ["#1"] }]]);
  assert.deepEqual(opened, ["/runbooks/review"]);
  assert.equal(edits.get().draft.title, "");
});

test("keys typed after a write took the focused control away press no shortcut until the person presses or focuses something", async () => {
  await moveStep("4", STEPS, "b", "down");
  assert.equal(keysHeld(), true);
  document.activeElement = { id: "menu" };
  assert.equal(keysHeld(), false, "a control has the focus: its keys are its own");
  document.activeElement = document.body;
  listeners.get("pointerdown")();
  assert.equal(keysHeld(), false);
});
