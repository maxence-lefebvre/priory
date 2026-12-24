import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";

const stored = new Map();
globalThis.localStorage = { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value), removeItem: (key) => stored.delete(key) };
globalThis.location = { pathname: "/runbooks" };
// The page's focus and the listeners a write leaves for the person's next press.
const listeners = new Map();
globalThis.document = {
  body: { id: "body" },
  activeElement: null,
  addEventListener: (type, listener) => listeners.set(type, listener),
};
const { PENDING_MS, drawnSteps, edits, keysHeld, moveBody, moveStep, noteOf, openNew, opening, pickKey, previewWords, removeStep, seen, shellQuote, startRunbook, startable, typeDraft } = await import("./runbookedits.js");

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
  edits.set({ ...edits.get(), draft: { title: "", lines: "", repo: "" }, warning: null, preview: null, previewed: null, newing: false, open: null, armed: null, busy: false, note: null, pending: [] });
  document.activeElement = document.body;
  location.pathname = "/runbooks";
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
  const read = { draft, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\nacme/shop", busy: false };
  assert.equal(startable(read), true);
  assert.equal(startable({ ...read, draft: { ...draft, title: " " } }), false);
  assert.equal(startable({ ...read, preview: { error: "Line 2 names acme/shop#1 again, after line 1." } }), false);
  assert.equal(startable({ ...read, preview: { steps: [] } }), false);
  assert.equal(startable({ ...read, previewed: "#2\nacme/shop" }), false);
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
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "acme/shop" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\nacme/shop" });
  answers.push({ status: 504, body: { error: "the log may hold it" } });
  const opened = [];
  await startRunbook((href) => opened.push(href));
  await new Promise((done) => setTimeout(done, 50));
  assert.equal(sent.length, 1);
  assert.deepEqual(opened, []);
  assert.match(edits.get().warning, /^Priory may have saved this but did not confirm it\. The page read the runbooks again/);
  assert.equal(edits.get().draft.title, "Review");
});

test("a start that lands opens the new runbook and empties the form", async () => {
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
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

const FIVE = ["a", "b", "c", "d", "e"].map((id, at) => ({ id, position: at + 1, title: id.toUpperCase() }));
const listed = (ids) => [{ runbook: { key: "runbook:five", title: "Five" }, steps: ids.map((id, at) => ({ id, position: at + 1, title: id.toUpperCase() })) }];
const ids = (steps) => steps.map((step) => step.id).join("");

test("three quick presses of Move down each move the step one place further, from the order drawn after the last", async () => {
  for (let press = 0; press < 3; press++) await moveStep("five", drawnSteps("five", FIVE), "b", "down");
  assert.deepEqual(sent.map(([, body]) => body), [{ after: "c" }, { after: "d" }, { after: "e" }]);
  assert.equal(ids(drawnSteps("five", FIVE)), "acdeb");
  assert.deepEqual(drawnSteps("five", FIVE).map((step) => step.position), [1, 2, 3, 4, 5]);
});

test("a read that shows the newest write settles it and every earlier one of its runbook", async () => {
  await moveStep("five", drawnSteps("five", FIVE), "b", "down");
  await moveStep("five", drawnSteps("five", FIVE), "b", "down");
  seen(listed(["a", "c", "b", "d", "e"]));
  assert.equal(edits.get().pending.length, 1, "the first move shows, the second not yet");
  seen(listed(["a", "c", "d", "b", "e"]));
  assert.deepEqual(edits.get().pending, []);
  assert.equal(ids(drawnSteps("five", listed(["a", "c", "d", "b", "e"])[0].steps)), "acdbe");
});

test("a write the list never shows says after 10 s that the list has not caught up, and sends nothing more", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  await moveStep("five", drawnSteps("five", FIVE), "b", "down");
  t.mock.timers.tick(PENDING_MS - 1);
  assert.equal(edits.get().pending.length, 1);
  t.mock.timers.tick(1);
  assert.deepEqual(edits.get().pending, []);
  assert.equal(noteOf("five"), "The list has not caught up with this move after 10 s. Priory took it: check the order before you move a step again.");
  assert.equal(ids(drawnSteps("five", FIVE)), "abcde");
  assert.equal(sent.length, 1);
});

test("Remove draws its row gone as soon as it is sent, and a failed one brings it back with why", async () => {
  await removeStep("five", "b");
  const removing = removeStep("five", "b");
  assert.equal(ids(drawnSteps("five", FIVE)), "acde");
  await removing;
  assert.equal(ids(drawnSteps("five", FIVE)), "acde");
  answers.push({ status: 422, body: { error: "step c is a stack step" } });
  await removeStep("five", "c");
  await removeStep("five", "c");
  assert.equal(ids(drawnSteps("five", FIVE)), "acde");
  assert.equal(noteOf("five"), "Not sent: step c is a stack step.");
  assert.equal(noteOf("other"), null, "a note belongs to its runbook");
});

test("an armed Remove ignores the second click of a double click, and takes a key press at once", async () => {
  await removeStep("five", "b");
  await removeStep("five", "b", 2);
  assert.deepEqual(sent, []);
  assert.equal(edits.get().armed.step, "b");
  await removeStep("five", "b", 0);
  assert.equal(sent.length, 1);
});

test("a double click on Remove only arms it", async () => {
  await removeStep("five", "b", 1);
  await removeStep("five", "b", 2);
  assert.deepEqual(sent, []);
  assert.equal(edits.get().armed.step, "b");
});

test("a started runbook shows as opening until a read holds it, and says so if none does in 10 s", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
  answers.push({ status: 200, body: { ok: "runbook:review" } });
  await startRunbook(() => {});
  assert.equal(opening("review").title, "Review");
  seen([]);
  assert.equal(opening("review").title, "Review");
  t.mock.timers.tick(PENDING_MS);
  assert.equal(opening("review"), null);
  assert.equal(noteOf("review"), "Review has not reached the list after 10 s. Priory took it: check the runbooks before you start it again.");
});

test("a start whose runbook a read holds is no longer opening", async () => {
  edits.set({ ...edits.get(), draft: { title: "Five", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
  answers.push({ status: 200, body: { ok: "runbook:five" } });
  await startRunbook(() => {});
  seen(listed(["a"]));
  assert.equal(opening("five"), null);
});

test("Start is off over a preview of another repository", () => {
  typeDraft({ title: "Review", lines: "#12", repo: "acme/shop" });
  edits.set({ ...edits.get(), preview: { steps: [{ kind: "pull_request" }] }, previewed: "#12\nacme/shop" });
  assert.equal(startable(edits.get()), true);
  typeDraft({ repo: "acme/shop-api" });
  edits.set({ ...edits.get(), preview: { steps: [{ kind: "pull_request" }] } });
  assert.equal(startable(edits.get()), false);
});

test("after a 504 on Start the warning stays with the draft, through New runbook again, until it is edited", async () => {
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
  answers.push({ status: 504, body: {} });
  await startRunbook(() => {});
  openNew(false);
  openNew(true);
  assert.match(edits.get().warning, /may have saved this/);
  typeDraft({ title: "Review 2" });
  assert.equal(edits.get().warning, null);
});

test("words typed while Start runs stay, and a person who left the page is not taken back", async () => {
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
  let answer;
  globalThis.fetch = async (path, options) => {
    sent.push([path, JSON.parse(options.body)]);
    await new Promise((done) => { answer = done; });
    return new Response(JSON.stringify({ ok: "runbook:review" }), { status: 200 });
  };
  const opened = [];
  const starting = startRunbook((href) => opened.push(href));
  await new Promise((done) => setTimeout(done, 10));
  typeDraft({ lines: "#1\n#2" });
  location.pathname = "/tasks";
  answer();
  await starting;
  assert.equal(edits.get().draft.lines, "#1\n#2");
  assert.deepEqual(opened, []);
});

test("the draft is kept on the device, and a reload reads it back", () => {
  typeDraft({ title: "Kept" });
  assert.equal(JSON.parse(stored.get("priory.runbook.draft")).draft.title, "Kept");
});

test("the hold on keys starts again when a slow answer lands", async () => {
  globalThis.fetch = async (path, options) => {
    sent.push([path, JSON.parse(options.body)]);
    await new Promise((done) => setTimeout(done, 1100));
    return new Response(JSON.stringify({ ok: "moved" }), { status: 200 });
  };
  await moveStep("five", drawnSteps("five", FIVE), "b", "down");
  assert.equal(keysHeld(), true);
});

test("a closed list's arrow, letter or page key picks a place without sending it; Enter and the opening keys do not", () => {
  for (const key of ["ArrowDown", "ArrowUp", "a", "Home", "End", "PageDown"]) assert.equal(pickKey({ key }), true, key);
  for (const key of ["Enter", " ", "Tab", "Escape", "F4"]) assert.equal(pickKey({ key }), false, key);
  assert.equal(pickKey({ key: "ArrowDown", altKey: true }), false, "Alt+Down opens the list");
});

test("the CLI line quotes the title for the shell", () => {
  assert.equal(shellQuote('a"; rm -rf ~; "'), `'a"; rm -rf ~; "'`);
  assert.equal(shellQuote("it's"), `'it'\\''s'`);
});
