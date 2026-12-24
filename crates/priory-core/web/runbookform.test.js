import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";

const stored = new Map();
globalThis.localStorage = { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value), removeItem: (key) => stored.delete(key) };
globalThis.location = { pathname: "/runbooks/five" };
globalThis.document = { body: {}, activeElement: null, addEventListener() {} };
globalThis.window = { addEventListener() {} };
const { edits, noteOf, PENDING_MS, seen } = await import("./runbookedits.js");
const { boxOf, closeForm, formOf, forms, openForm, openStep, pullKey, saveForm, sendNote, typeForm, typeNote } = await import("./runbookform.js");

const step = (id, at, extra = {}) => ({ id, position: at + 1, kind: "operational", operation: "command", title: id.toUpperCase(), status: "to do", command: null, environment: null, pull_request: null, gates: [], entries: [], pull_requests: [], ...extra });
const STEPS = [step("a", 0), step("b", 1, { command: "make b", environment: "prod" }), step("c", 2, { gates: [{ after: "b", after_position: 2, moment: "start", met: false }] })];

// A server as the daemon is: it checks each write against what it has folded, fills an edit's
// missing fields from there, and folds its log only when a test says so.
let sent;
let server;
function serve() {
  const rows = Object.fromEntries(STEPS.map((each) => [each.id, { title: each.title, command: each.command, kind: "command" }]));
  const state = { rows, log: [], folded: {}, count: 0, answer: null };
  const has = (id) => id in state.rows;
  state.fold = () => {
    for (const write of state.log.splice(0)) {
      const ok = write.kind !== "gate" || (has(write.body.step) && has(write.body.after));
      if (ok && write.kind === "add") state.rows[write.made] = { title: write.body.title ?? "", command: write.body.command ?? null, kind: write.body.kind };
      if (ok && write.kind === "edit") state.rows[write.step] = { ...state.rows[write.step], ...write.body };
      state.folded[write.message] = ok ? "noted" : "refused";
    }
    seen({ runbooks: [], folded: state.folded });
  };
  globalThis.fetch = async (path, options) => {
    if (!options.body) return new Response(JSON.stringify({ revision: 1, runbooks: [], folded: state.folded }), { status: 200 });
    const body = JSON.parse(options.body);
    sent.push([path.replace("/api/runbooks/five", ""), body]);
    const [noun, id, verb] = path.split("/").slice(4);
    const kind = noun === "gates" ? "gate" : noun === "notes" ? "note" : id ? verb : "add";
    const answered = state.answer?.(kind, body);
    if (answered) return new Response(JSON.stringify(answered[1]), { status: answered[0] });
    if (kind === "gate" && !(has(body.step) && has(body.after))) return new Response(JSON.stringify({ error: `runbook:five has no step ${has(body.step) ? body.after : body.step} here` }), { status: 404 });
    let data = body;
    if (kind === "edit") {
      // As the server does: a field left out keeps what it has folded.
      const current = state.rows[id];
      data = { kind: body.kind ?? current.kind, title: body.title === undefined ? current.title : body.title || null, command: body.command === undefined ? current.command : body.command || null };
      if (data.kind !== "pull_request" && !data.title) return new Response(JSON.stringify({ error: "a step needs a title" }), { status: 422 });
    }
    state.count += 1;
    const message = `00000000-0000-4000-8000-${String(state.count).padStart(12, "0")}`;
    const made = kind === "add" ? `s${state.count}` : null;
    state.log.push({ kind, step: id, body: data, message, made });
    return new Response(JSON.stringify({ ok: "sent", message, ...(made ? { id: made } : {}) }), { status: 200 });
  };
  return state;
}
const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  sent = [];
  server = serve();
  edits.set({ ...edits.get(), busy: false, note: null, pending: [] });
  closeForm("five");
  closeForm("six");
});

test("a pull request reads from its link, owner/name#12 or its key, and nothing else", () => {
  assert.equal(pullKey("https://github.com/acme/shop/pull/301"), "github:acme/shop#301");
  assert.equal(pullKey(" acme/shop#302 "), "github:acme/shop#302");
  assert.equal(pullKey("github:acme/shop#303"), "github:acme/shop#303");
  assert.equal(pullKey("#304"), null);
  assert.equal(pullKey("../shop#3"), null);
});

test("an added step's gate goes once the add has folded, since the server knows the new step only then", async () => {
  openForm("five", STEPS, null, "a");
  typeForm("five", { kind: "command", title: "Backfill", command: "make backfill", ...boxOf(formOf("five"), STEPS), waits: true });
  await saveForm("five", STEPS);
  assert.deepEqual(sent, [["/steps", { kind: "command", title: "Backfill", command: "make backfill", after: "a" }]], "the gate waits for the add's fold");
  assert.equal(formOf("five"), null, "the form closes as it sends");
  server.fold();
  await settled();
  assert.deepEqual(sent.at(-1), ["/gates", { step: "b", after: "s1", moment: "start" }]);
  server.fold();
  assert.equal(Object.values(server.folded).at(-1), "noted", "the server took the gate");
  assert.equal(noteOf("five"), null);
});

test("an add refused at its fold says its gate was not sent, and gives the form back", async () => {
  openForm("five", STEPS, null, "a");
  typeForm("five", { kind: "command", title: "Backfill", ...boxOf(formOf("five"), STEPS), waits: true });
  await saveForm("five", STEPS);
  server.log[0].kind = "gate"; // the fold refuses it
  server.log[0].body = { step: "gone", after: "a" };
  server.fold();
  await settled();
  assert.equal(sent.length, 1);
  assert.match(noteOf("five"), /did not add this step.*Its gate was not sent\.$/);
  assert.equal(formOf("five").title, "Backfill");
});

test("an edit sends only what changed, clears an emptied field, and takes back the gate it unticked", async () => {
  openForm("five", STEPS, STEPS[1]);
  assert.deepEqual(boxOf(formOf("five"), STEPS), { gated: "c", waits: true }, "step c waits on b");
  typeForm("five", { title: "Build", environment: "", gated: "c", waits: false });
  await saveForm("five", STEPS);
  assert.deepEqual(sent, [
    ["/steps/b/edit", { title: "Build", environment: "" }],
    ["/gates", { step: "c", after: "b", remove: true }],
  ]);
});

test("moving a step whose box is ticked resets the box for its new neighbour, and gates nothing", async () => {
  openForm("five", STEPS, STEPS[1]);
  typeForm("five", { place: "top" });
  assert.deepEqual(boxOf(formOf("five"), STEPS), { gated: "a", waits: false });
  await saveForm("five", STEPS);
  assert.deepEqual(sent, [["/steps/b/move", { top: true }]]);
});

test("the box names the step it was ticked for: a step put there meanwhile resets it, and is not gated", async () => {
  openForm("five", STEPS, null, "a");
  typeForm("five", { kind: "command", title: "Backfill", ...boxOf(formOf("five"), STEPS), waits: true });
  const moved = [STEPS[0], step("n", 1), ...STEPS.slice(1)];
  assert.deepEqual(boxOf(formOf("five"), moved), { gated: "n", waits: false });
  await saveForm("five", moved);
  server.fold();
  await settled();
  assert.deepEqual(sent.map(([path]) => path), ["/steps"]);
});

test("a pull request step needs its pull request, and a command its title, before it sends", async () => {
  openForm("five", STEPS);
  typeForm("five", { pull_request: "#12" });
  await saveForm("five", STEPS);
  assert.match(formOf("five").error, /owner\/name#12/);
  typeForm("five", { kind: "command", title: " " });
  await saveForm("five", STEPS);
  assert.equal(formOf("five").error, "Give the step a title.");
  assert.deepEqual(sent, []);
});

test("Add step, Add after and Edit keep a form the person typed in, of this runbook or another", () => {
  openForm("five", STEPS);
  typeForm("five", { title: "Half typed" });
  openForm("six", STEPS, STEPS[0]);
  assert.equal(openForm("five", STEPS, null, "a"), false);
  assert.equal(openForm("five", STEPS, STEPS[1]), false);
  assert.equal(formOf("five").title, "Half typed");
  assert.equal(formOf("six").step, "a", "each runbook keeps its own form");
  assert.equal(openForm("six", STEPS, STEPS[1]), true, "one left as it opened gives way");
  assert.equal(formOf("six").step, "b");
});

test("a row press closes a form left as it opened, and leaves one the person typed in", () => {
  openForm("five", STEPS, STEPS[0]);
  assert.equal(openStep("five", "b"), true);
  assert.equal(formOf("five"), null);
  assert.deepEqual(edits.get().side, { runbook: "five", step: "b" });
  openForm("five", STEPS);
  typeForm("five", { title: "Typed" });
  assert.equal(openStep("five", "c"), false);
  assert.equal(formOf("five").title, "Typed");
});

test("an edit Priory does not confirm says its move was not sent, and gives the words back once its wait ends", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  server.answer = (kind) => (kind === "edit" ? [504, { error: "timed out", message: "00000000-0000-4000-8000-000000000099" }] : null);
  openForm("five", STEPS, STEPS[0]);
  typeForm("five", { title: "Renamed", place: "b" });
  await saveForm("five", STEPS);
  assert.deepEqual(sent.map(([path]) => path), ["/steps/a/edit"], "the move waits on the edit");
  assert.match(noteOf("five"), /did not confirm it.*Its move was not sent\.$/);
  assert.equal(formOf("five"), null);
  t.mock.timers.tick(PENDING_MS);
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setImmediate(resolve));
  assert.equal(formOf("five").title, "Renamed", "the words are back in the form");
});

test("a note Priory does not confirm gets its words back once its wait ends", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  server.answer = () => [504, { error: "timed out", message: "00000000-0000-4000-8000-000000000098" }];
  typeNote("five", "Check the totals");
  await sendNote("five");
  assert.equal(forms.get().notes.five, "");
  t.mock.timers.tick(PENDING_MS);
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setImmediate(resolve));
  assert.equal(forms.get().notes.five, "Check the totals");
});

test("two edits of one step before a fold keep both: the second sends the first's fields again", async () => {
  openForm("five", STEPS, STEPS[1]);
  typeForm("five", { title: "Renamed" });
  await saveForm("five", STEPS);
  openForm("five", STEPS, { ...STEPS[1], title: "Renamed" });
  typeForm("five", { command: "make new" });
  await saveForm("five", STEPS);
  assert.deepEqual(sent.at(-1), ["/steps/b/edit", { title: "Renamed", command: "make new" }]);
  server.fold();
  assert.equal(server.rows.b.title, "Renamed");
  assert.equal(server.rows.b.command, "make new");
});

test("a pull request step turned into a command sends the title it shows, and an emptied title of its own clears it", async () => {
  const pr = step("p", 0, { operation: "pull_request", title: "Page the history", pull_request: "github:acme/shop#4", pull_requests: [{ title: "Page the history" }] });
  server.rows.p = { title: null, command: null, kind: "pull_request" };
  openForm("five", [pr]);
  closeForm("five");
  openForm("five", [pr], pr);
  typeForm("five", { kind: "command" });
  await saveForm("five", [pr]);
  assert.deepEqual(sent.at(-1), ["/steps/p/edit", { kind: "command", title: "Page the history" }]);
  assert.equal(noteOf("five"), null, "the server took it");

  server.fold();
  const own = { ...pr, title: "Own words" };
  openForm("five", [own], own);
  typeForm("five", { title: "" });
  await saveForm("five", [own]);
  assert.deepEqual(sent.at(-1), ["/steps/p/edit", { title: "" }]);
});

// These import the module again, which then takes the refusals: they run last.
test("the open forms and an unsent note are kept on the device, so a reload draws them again", async () => {
  openForm("five", STEPS, STEPS[0]);
  typeForm("five", { title: "Half typed" });
  typeNote("five", "Note in progress");
  const fresh = await import(`./runbookform.js?reload=${Math.random()}`);
  assert.equal(fresh.formOf("five").title, "Half typed");
  assert.equal(fresh.forms.get().notes.five, "Note in progress");
  await sendNote("five");
  assert.deepEqual(sent, [["/notes", { text: "Note in progress" }]]);
  assert.equal(forms.get().notes.five, "");
});

test("a form an older page kept opens as its runbook's", async () => {
  stored.set("priory.runbook.form", JSON.stringify({ form: { runbook: "seven", step: null, title: "Old" }, notes: {} }));
  const fresh = await import(`./runbookform.js?older=${Math.random()}`);
  assert.equal(fresh.formOf("seven").title, "Old");
  stored.delete("priory.runbook.form");
});
