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
globalThis.window = { addEventListener() {} };
// A draft another visit kept: the module reads it, and its preview, as it loads.
stored.set("priory.runbook.draft", JSON.stringify({ draft: { title: "Kept", lines: "$ one", repo: "" }, warning: null }));
// And a start it sent that this machine had not folded, answered more than 10 s ago.
const keptStart = { id: 4, runbook: "kept-start", kind: "start", title: "Kept start", message: "00000000-0000-4000-8000-0000000000c1", answered: Date.now() - 11000, late: false };
// One kept write an hour old, and 65 more, of which the oldest goes: the read asks after at most 64.
const aged = { id: 1, runbook: "five", kind: "move", step: "a", body: { top: true }, message: "00000000-0000-4000-8000-0000000000c0", answered: Date.now() - 3600001 };
const many = Array.from({ length: 64 }, (_, at) => ({ id: 10 + at, runbook: "many", kind: "move", step: "a", body: { top: true }, message: `00000000-0000-4000-8000-${String(1000 + at).padStart(12, "0")}`, answered: Date.now() - 1000 }));
stored.set("priory.runbook.pending", JSON.stringify([aged, { message: "not-an-id", kind: "move" }, keptStart, ...many]));
const loaded = [];
globalThis.fetch = async (path, options) => {
  if (!options.body) {
    loaded.push([path]);
    return new Response(JSON.stringify({ revision: 1, runbooks: [], folded: {} }), { status: 200 });
  }
  loaded.push([path, JSON.parse(options.body)]);
  return new Response(JSON.stringify({ steps: [{ kind: "command", title: "one", command: "one" }] }), { status: 200 });
};
const { ARMING_MS, PENDING_MS, drawnSteps, edits, keptElsewhere, keysHeld, moveBody, moveStep, noteOf, openNew, opening, pickKey, previewWords, removeStep, seen, shellQuote, startRunbook, startable, typeDraft } = await import("./runbookedits.js");
const { runbooksPath } = await import("./reads/runbooks.js");
const afterLoad = { ...edits.get() };
await new Promise((done) => setTimeout(done, 350));
const previewedAtLoad = { ...edits.get() };

let answers;
let sent;
beforeEach(() => {
  sent = [];
  answers = [];
  globalThis.fetch = async (path, options) => {
    if (!options.body) return new Response(JSON.stringify({ revision: 1, runbooks: [], folded: {} }), { status: 200 });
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

test("Remove arms on its first press and sends on the second", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
  await removeStep("4", "b");
  assert.deepEqual(sent, []);
  assert.equal(edits.get().armed.step, "b");
  t.mock.timers.tick(ARMING_MS);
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
const ids = (steps) => steps.map((step) => step.id).join("");
const flush = () => new Promise((done) => setImmediate(done));

/**
 * This machine's server for runbook `five`: it checks a write against what it folded, publishes it
 * on a log with a message id, folds the log one message at a time, and answers reads with the
 * steps and which asked ids it folded.
 */
function server(order) {
  const state = { steps: [...order], log: [], folded: {}, count: 0, answer: null };
  const has = (id) => state.steps.includes(id);
  const valid = (write) => has(write.step) && (write.kind === "remove" || write.body.top || [write.body.before, write.body.after].some((other) => other && other !== write.step && has(other)));
  const publish = (write) => {
    state.count += 1;
    const message = `00000000-0000-4000-8000-${String(state.count).padStart(12, "0")}`;
    state.log.push({ ...write, message });
    return message;
  };
  const apply = (steps, write) => {
    const rest = steps.filter((id) => id !== write.step);
    if (write.kind === "remove") return rest;
    const { top, before, after } = write.body;
    const to = top ? 0 : rest.indexOf(before ?? after) + (after ? 1 : 0);
    return [...rest.slice(0, to), write.step, ...rest.slice(to)];
  };
  const sim = {
    state,
    other: (write) => valid(write) && publish(write),
    fold() {
      const write = state.log.shift();
      if (!write) return false;
      const ok = valid(write);
      if (ok) state.steps = apply(state.steps, write);
      state.folded[write.message] = ok ? "noted" : "refused";
      return true;
    },
    read(path = runbooksPath()) {
      const asked = new URL(path, "http://here").searchParams.get("folded")?.split(",") ?? [];
      const folded = Object.fromEntries(asked.filter((id) => state.folded[id]).map((id) => [id, state.folded[id]]));
      return { revision: state.count, runbooks: [{ runbook: { key: "runbook:five", title: "Five" }, steps: state.steps.map((id, at) => ({ id, position: at + 1 })) }], folded };
    },
    shown: () => drawnSteps("five", sim.read().runbooks[0].steps),
  };
  globalThis.fetch = async (path, options) => {
    if (!options.body) return new Response(JSON.stringify(sim.read(path)), { status: 200 });
    const body = JSON.parse(options.body);
    sent.push([path, body]);
    const [step, verb] = path.split("/").slice(5).map(decodeURIComponent);
    const write = { kind: verb, step, body };
    const [status, said] = state.answer?.(write) ?? (valid(write) ? [200, { ok: "sent", message: publish(write) }] : [404, { error: `runbook:five has no step ${step} here` }]);
    return new Response(JSON.stringify(said), { status });
  };
  return sim;
}

test("three quick presses of Move down each move the step one place further, from the order drawn after the last", async () => {
  const sim = server("abcde");
  for (let press = 0; press < 3; press++) await moveStep("five", sim.shown(), "b", "down");
  assert.deepEqual(sent.map(([, body]) => body), [{ after: "c" }, { after: "d" }, { after: "e" }]);
  assert.equal(ids(sim.shown()), "acdeb");
  assert.deepEqual(sim.shown().map((step) => step.position), [1, 2, 3, 4, 5]);
});

test("a read that settles nothing keeps every move drawn: C to the top, then A, then B down goes after D", async () => {
  const sim = server("abcde");
  await moveStep("five", sim.shown(), "c", "top");
  await moveStep("five", sim.shown(), "a", "top");
  seen(sim.read());
  assert.equal(ids(sim.shown()), "acbde", "A was first already, and C still waits for its fold");
  await moveStep("five", sim.shown(), "b", "down");
  assert.deepEqual(sent.at(-1)[1], { after: "d" });
  while (sim.fold());
  seen(sim.read());
  assert.deepEqual(edits.get().pending, []);
  assert.equal(ids(sim.shown()), "acdbe");
});

test("once another person's move of my neighbour and mine fold, the page draws the server's order and moves from it", async () => {
  const sim = server("abcde");
  await moveStep("five", sim.shown(), "b", "down");
  sim.other({ kind: "move", step: "c", body: { after: "e" } });
  while (sim.fold());
  seen(sim.read());
  assert.equal(ids(sim.shown()), "abdec");
  await moveStep("five", sim.shown(), "d", "up");
  assert.deepEqual(sent.at(-1)[1], { before: "b" });
});

test("a write the fold refused leaves the drawing and says so under its runbook", async () => {
  const sim = server("abcde");
  await moveStep("five", sim.shown(), "b", "down");
  sim.state.log.unshift({ kind: "remove", step: "c", message: "00000000-0000-4000-8000-0000000000ff" });
  while (sim.fold());
  seen(sim.read());
  assert.equal(ids(sim.shown()), "abde");
  assert.equal(noteOf("five"), "Priory did not make this move: the list changed before it was applied. Check the order.");
  assert.equal(noteOf("other"), null, "a note belongs to its runbook");
});

test("the 10 s start at the answer: a 422 that comes after 11 s says why, and never that Priory took it", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
  globalThis.fetch = async (path, options) => {
    sent.push([path, JSON.parse(options.body)]);
    await new Promise((done) => setTimeout(done, 11000));
    return new Response(JSON.stringify({ error: "runbook:five has no step b here" }), { status: 422 });
  };
  const moving = moveStep("five", FIVE, "b", "down");
  await flush();
  t.mock.timers.tick(PENDING_MS + 1);
  await flush();
  assert.equal(noteOf("five"), null, "no answer yet: nothing to say");
  t.mock.timers.tick(1000);
  await moving;
  assert.equal(noteOf("five"), "Not sent: runbook:five has no step b here.");
  assert.equal(ids(drawnSteps("five", FIVE)), "abcde");
});

test("10 s after the answer the page reads once more, says the list has not caught up, and takes that back when the fold lands", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
  const sim = server("abcde");
  await moveStep("five", sim.shown(), "b", "down");
  t.mock.timers.tick(PENDING_MS - 1);
  await flush();
  assert.equal(noteOf("five"), null);
  sim.fold();
  t.mock.timers.tick(1);
  await flush();
  assert.equal(noteOf("five"), null, "the read at 10 s found the fold");
  assert.deepEqual(edits.get().pending, []);

  await moveStep("five", sim.shown(), "b", "up");
  t.mock.timers.tick(PENDING_MS);
  await flush();
  assert.equal(noteOf("five"), "The list has not caught up with this move after 10 s. Priory took it: check the order before you move a step again.");
  assert.equal(sent.length, 2, "nothing is sent again");
  sim.fold();
  seen(sim.read());
  assert.equal(noteOf("five"), null);
  assert.equal(ids(sim.shown()), "abcde");
});

test("a move that answers 504 with its message keeps its warning, is not drawn, and settles on its fold", async () => {
  const sim = server("abcde");
  sim.state.answer = (write) => [504, { error: "the log may hold it", message: sim.other(write) }];
  await moveStep("five", sim.shown(), "b", "down");
  assert.match(noteOf("five"), /^Priory may have saved this but did not confirm it/);
  assert.equal(ids(sim.shown()), "abcde");
  seen(sim.read());
  assert.match(noteOf("five"), /may have saved this/);
  sim.fold();
  seen(sim.read());
  assert.equal(noteOf("five"), null);
  assert.equal(ids(sim.shown()), "acbde");
});

test("any mix of my writes and another person's, with folds and reads at any point, ends on the server's order", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
  let seed = 7;
  const random = () => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return seed / 2147483648;
  };
  const any = (list) => list[Math.floor(random() * list.length)];
  for (let run = 0; run < 300; run++) {
    sent = [];
    edits.set({ ...edits.get(), armed: null, busy: false, note: null, pending: [] });
    const sim = server("abcdefg");
    for (let op = 0; op < 30; op++) {
      const roll = random();
      const shown = sim.shown();
      if (roll < 0.3) {
        const step = any(shown).id;
        const where = any(["up", "down", "top", any(shown).id]);
        const body = moveBody(shown, step, where);
        const before = sent.length;
        await moveStep("five", shown, step, where);
        if (body) assert.deepEqual(sent.at(-1)?.[1], body, "each move is computed from the order on the screen");
        else assert.equal(sent.length, before);
      } else if (roll < 0.37 && shown.length > 3) {
        const step = any(shown).id;
        await removeStep("five", step);
        t.mock.timers.tick(ARMING_MS);
        await removeStep("five", step);
        assert.equal(ids(sim.shown()).includes(step), false, "a removed row goes at once");
      } else if (roll < 0.52) {
        const steps = sim.state.steps;
        sim.other({ kind: "move", step: any(steps), body: any([{ top: true }, { after: any(steps) }, { before: any(steps) }]) });
      } else if (roll < 0.56 && sim.state.steps.length > 3) sim.other({ kind: "remove", step: any(sim.state.steps) });
      else if (roll < 0.82) sim.fold();
      else seen(sim.read());
      const left = edits.get().pending;
      assert.ok(left.every((write) => !write.message || !sim.read().folded[write.message] || roll < 0.82), "a read settles every write it says this machine folded");
    }
    while (sim.fold());
    seen(sim.read());
    assert.deepEqual(edits.get().pending, [], `run ${run}`);
    assert.equal(ids(sim.shown()), sim.state.steps.join(""), `run ${run}`);
  }
});

test("Remove draws its row gone as soon as it is sent, and a failed one brings it back with why", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
  await removeStep("five", "b");
  t.mock.timers.tick(ARMING_MS);
  answers.push({ status: 200, body: { ok: "sent", message: "00000000-0000-4000-8000-000000000001" } });
  const removing = removeStep("five", "b");
  assert.equal(ids(drawnSteps("five", FIVE)), "acde");
  await removing;
  assert.equal(ids(drawnSteps("five", FIVE)), "acde");
  answers.push({ status: 422, body: { error: "step c is a stack step" } });
  await removeStep("five", "c");
  t.mock.timers.tick(ARMING_MS);
  await removeStep("five", "c");
  assert.equal(ids(drawnSteps("five", FIVE)), "acde");
  assert.equal(noteOf("five"), "Not sent: step c is a stack step.");
});

test("an armed Remove ignores a press within 300 ms of arming, and takes two taps 350 ms apart", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
  await removeStep("five", "b");
  t.mock.timers.tick(ARMING_MS - 1);
  await removeStep("five", "b");
  assert.deepEqual(sent, [], "part of the press that armed it");
  assert.equal(edits.get().armed.step, "b");
  t.mock.timers.tick(351 - ARMING_MS);
  await removeStep("five", "b");
  assert.deepEqual(sent, [["/api/runbooks/five/steps/b/remove", {}]]);
});

test("a started runbook is opening until this machine folds its message, and says so 10 s on", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
  const message = "00000000-0000-4000-8000-0000000000aa";
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
  answers.push({ status: 200, body: { ok: "runbook:review", message } });
  await startRunbook(() => {});
  assert.equal(opening("review").title, "Review");
  assert.equal(runbooksPath(), `/api/runbooks?folded=${message}`);
  seen({ runbooks: [], folded: {} });
  t.mock.timers.tick(PENDING_MS);
  await flush();
  assert.equal(opening("review").title, "Review");
  assert.equal(noteOf("review"), "Review has not reached the list after 10 s. Priory took it: check the runbooks before you start it again.");
  seen({ runbooks: [], folded: { [message]: "noted" } });
  assert.equal(opening("review"), null);
  assert.equal(noteOf("review"), null);
});

test("a start the fold refused says so at its address", async () => {
  const message = "00000000-0000-4000-8000-0000000000ab";
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
  answers.push({ status: 200, body: { ok: "runbook:review", message } });
  await startRunbook(() => {});
  seen({ runbooks: [], folded: { [message]: "refused" } });
  assert.equal(opening("review"), null);
  assert.equal(noteOf("review"), "Priory did not open Review: another opening of its key came first. Start it again under another title.");
});

test("a start that answered 504 with its message takes the warning and the draft it sent once it folds", async () => {
  const message = "00000000-0000-4000-8000-0000000000ac";
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
  answers.push({ status: 504, body: { error: "the log may hold it", message } });
  await startRunbook(() => {});
  assert.match(edits.get().warning, /may have saved this/);
  seen({ runbooks: [], folded: { [message]: "noted" } });
  assert.equal(edits.get().warning, null);
  assert.equal(edits.get().draft.title, "");
});

test("a draft kept over a reload reads its preview as the page loads, so Start can send it, and does not open the form by itself", () => {
  assert.equal(afterLoad.draft.title, "Kept");
  assert.equal(afterLoad.newing, false);
  assert.deepEqual(loaded.filter((call) => call[1]), [["/api/runbooks", { title: "Kept", lines: ["$ one"], preview: true }]]);
  assert.equal(startable(previewedAtLoad), true);
});

test("a reload drops a kept write an hour old, and the oldest over 64", () => {
  assert.equal(afterLoad.pending.length, 64, "the write an hour old and the oldest over 64 are dropped");
  assert.equal(afterLoad.pending.some((write) => write.message === aged.message || write.message === keptStart.message), false);
  assert.equal(afterLoad.pending[0].message, many[0].message);
});

test("typing and the preview go on when the device's storage is full", async () => {
  const setItem = localStorage.setItem;
  localStorage.setItem = () => {
    throw new Error("QuotaExceededError");
  };
  try {
    typeDraft({ title: "Full", lines: "$ one" });
    await new Promise((done) => setTimeout(done, 350));
    assert.equal(edits.get().draft.title, "Full");
    assert.equal(sent.length, 1);
  } finally {
    localStorage.setItem = setItem;
  }
});

test("a draft another tab started cannot be started again here", () => {
  edits.set({ ...edits.get(), draft: { title: "Shared", lines: "$ one", repo: "" }, preview: { steps: [{ kind: "command" }] }, previewed: "$ one\n" });
  assert.equal(startable(edits.get()), true);
  keptElsewhere(null);
  assert.equal(edits.get().draft.title, "");
  assert.equal(startable(edits.get()), false);
});

test("a 504 whose message never folds leaves the wait at 10 s as an ordinary note, and a later 422 shows over it", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
  const sim = server("abcde");
  sim.state.answer = () => [504, { error: "the log may hold it", message: "00000000-0000-4000-8000-0000000000dd" }];
  await moveStep("five", sim.shown(), "b", "down");
  t.mock.timers.tick(PENDING_MS);
  await flush();
  assert.deepEqual(edits.get().pending, []);
  assert.match(noteOf("five"), /may have saved this/);
  t.mock.timers.tick(1);
  sim.state.answer = () => [422, { error: "runbook:five is closed" }];
  await moveStep("five", sim.shown(), "c", "down");
  assert.equal(noteOf("five"), "Not sent: runbook:five is closed.");
});

test("a 504 still waiting does not hide a newer refusal", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1000 });
  const sim = server("abcde");
  sim.state.answer = () => [504, { error: "the log may hold it", message: "00000000-0000-4000-8000-0000000000de" }];
  await moveStep("five", sim.shown(), "b", "down");
  t.mock.timers.tick(10);
  sim.state.answer = () => [422, { error: "runbook:five is closed" }];
  await moveStep("five", sim.shown(), "c", "down");
  assert.equal(noteOf("five"), "Not sent: runbook:five is closed.");
});

test("a start the fold refuses after its 200 gives its draft back, unless the person typed another", async () => {
  const draft = { title: "Review", lines: "#1", repo: "" };
  for (const typed of [null, { title: "Other", lines: "", repo: "" }]) {
    edits.set({ ...edits.get(), pending: [], draft, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
    const message = `00000000-0000-4000-8000-0000000000${typed ? "e2" : "e1"}`;
    answers.push({ status: 200, body: { ok: "runbook:review", message } });
    await startRunbook(() => {});
    assert.equal(edits.get().draft.title, "");
    if (typed) edits.set({ ...edits.get(), draft: typed });
    seen({ runbooks: [], folded: { [message]: "refused" } });
    assert.deepEqual(edits.get().draft, typed ?? draft);
    assert.match(noteOf("review"), /^Priory did not open Review/);
  }
});

test("a start that answered 504 and is then refused says so with its draft", async () => {
  const message = "00000000-0000-4000-8000-0000000000e3";
  edits.set({ ...edits.get(), draft: { title: "Review", lines: "#1", repo: "" }, preview: { steps: [{ kind: "pull_request" }] }, previewed: "#1\n" });
  answers.push({ status: 504, body: { error: "the log may hold it", message } });
  await startRunbook(() => {});
  seen({ runbooks: [], folded: { [message]: "refused" } });
  assert.equal(edits.get().draft.title, "Review");
  assert.equal(edits.get().warning, "Priory did not open Review: another opening of its key came first. Start it again under another title.");
});

test("a read that answers 400 to the ids it asks after is made once more without them", async () => {
  const { readRunbooks } = await import("./reads/runbooks.js");
  edits.set({ ...edits.get(), pending: [{ id: 1, runbook: "five", kind: "move", step: "a", body: { top: true }, message: "00000000-0000-4000-8000-0000000000f1" }] });
  const asked = [];
  const api = async (path) => {
    asked.push(path);
    if (path.includes("folded")) throw Object.assign(new Error("400"), { status: 400 });
    return { revision: 1, runbooks: [] };
  };
  assert.deepEqual(await readRunbooks(api), { revision: 1, runbooks: [] });
  assert.deepEqual(asked, ["/api/runbooks?folded=00000000-0000-4000-8000-0000000000f1", "/api/runbooks"]);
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
  await moveStep("five", FIVE, "b", "down");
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

// Last: the copy it loads asks after its own writes from then on.
test("a 200 that never folds is drawn until its late note, then the page draws the server's order, also after a reload", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: Date.now() });
  const sim = server("abcde");
  await moveStep("five", sim.shown(), "b", "down");
  sim.state.log = [];
  assert.equal(ids(sim.shown()), "acbde");
  t.mock.timers.tick(PENDING_MS);
  await flush();
  assert.match(noteOf("five"), /has not caught up/);
  assert.equal(ids(sim.shown()), "abcde");
  const fresh = await import(`./runbookedits.js?reload=${Math.random()}`);
  assert.equal(fresh.edits.get().pending.length, 1);
  assert.equal(ids(fresh.drawnSteps("five", FIVE)), "abcde");
  assert.match(fresh.noteOf("five"), /has not caught up/);
});
