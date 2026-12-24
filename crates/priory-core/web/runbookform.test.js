import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";

const stored = new Map();
globalThis.localStorage = { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value), removeItem: (key) => stored.delete(key) };
globalThis.location = { pathname: "/runbooks/five" };
globalThis.document = { body: {}, activeElement: null, addEventListener() {} };
globalThis.window = { addEventListener() {} };
const { BUSY, drawnSteps, edits, gateStep, KEPT_MOST, KEPT_MS, LOST_GATE, noteOf, PENDING_MS, seen, startRunbook } = await import("./runbookedits.js");
const { boxOf, closeForm, formOf, forms, openForm, openStep, pullKey, saveForm, sendNote, typeForm, typeNote } = await import("./runbookform.js");

const step = (id, at, extra = {}) => ({ id, position: at + 1, kind: "operational", operation: "command", title: id.toUpperCase(), status: "to do", command: null, environment: null, pull_request: null, gates: [], entries: [], pull_requests: [], ...extra });
const STEPS = [step("a", 0), step("b", 1, { command: "make b", environment: "prod" }), step("c", 2, { gates: [{ after: "b", after_position: 2, moment: "start", met: false }] })];

// A server as the daemon is: it checks each write against what it has folded, fills an edit's
// missing fields from there, and folds its log only when a test says so. `wait` holds a request
// open, and `timeout` answers 504 to one it has logged.
let sent;
let server;
function serve() {
  const rows = Object.fromEntries(STEPS.map((each) => [each.id, { title: each.title, command: each.command, kind: "command" }]));
  const state = { rows, log: [], folded: {}, count: 0, answer: null, wait: null, timeout: null, drop: null };
  const has = (id) => id in state.rows;
  state.fold = () => {
    for (const write of state.log.splice(0)) {
      const ok = write.kind === "gate" ? has(write.body.step) && has(write.body.after) : !write.step || has(write.step);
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
    await state.wait?.(kind);
    if (state.drop?.(kind)) throw new TypeError("Failed to fetch");
    const answered = state.answer?.(kind, body);
    if (answered) return new Response(JSON.stringify(answered[1]), { status: answered[0] });
    if (kind === "gate" && !(has(body.step) && has(body.after))) return new Response(JSON.stringify({ error: `runbook:five has no step ${has(body.step) ? body.after : body.step} here` }), { status: 404 });
    let data = body;
    if (kind === "edit") {
      // As the server does: a field left out keeps what it has folded.
      const current = state.rows[id];
      data = { kind: body.kind ?? current.kind, title: body.title === undefined ? current.title : body.title || null, command: body.command === undefined ? current.command : body.command || null, pull_request: body.pull_request === undefined ? current.pull_request ?? null : body.pull_request };
      if (data.kind !== "pull_request" && data.pull_request) return new Response(JSON.stringify({ error: "only a pull_request step names a pull request" }), { status: 422 });
      if (data.kind !== "pull_request" && !data.title) return new Response(JSON.stringify({ error: "a step needs a title" }), { status: 422 });
    }
    state.count += 1;
    const message = `00000000-0000-4000-8000-${String(state.count).padStart(12, "0")}`;
    const made = kind === "add" ? `s${state.count}` : null;
    state.log.push({ kind, step: id, body: data, message, made });
    if (state.timeout?.(kind)) return new Response(JSON.stringify({ error: "timed out", message }), { status: 504 });
    return new Response(JSON.stringify({ ok: "sent", message, ...(made ? { id: made } : {}) }), { status: 200 });
  };
  return state;
}
const settled = async () => {
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setTimeout(resolve, 0));
};
const gated = (path, body) => (path === "/gates" ? `${path} ${body.step}<${body.after}` : path);
const kept = () => JSON.parse(stored.get("priory.runbook.pending") ?? "[]");
// Adds a command after step a, with its box "Step 2, B, waits on this step" ticked.
async function addGated() {
  openForm("five", STEPS, null, "a");
  typeForm("five", { kind: "command", title: "Backfill", ...boxOf(formOf("five"), STEPS), waits: true });
  await saveForm("five", STEPS);
}

beforeEach(() => {
  sent = [];
  server = serve();
  edits.set({ ...edits.get(), busy: false, note: null, pending: [] });
  forms.set({ ...forms.get(), returned: {} });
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

test("an add's gate waits for the whole of a save in flight, so the save's move and gate still go", async () => {
  await addGated();
  let release;
  server.wait = (kind) => (kind === "edit" ? new Promise((resolve) => (release = resolve)) : null);
  openForm("five", STEPS, STEPS[2]);
  typeForm("five", { title: "Show", place: "top" });
  typeForm("five", { ...boxOf(formOf("five"), STEPS), waits: true });
  const saving = saveForm("five", STEPS);
  await settled();
  server.fold(); // the add's fold is read while the edit is in flight
  assert.ok(kept().some((write) => write.kind === "add" && write.then.length), "the add stays kept until its gate is sent");
  assert.equal((await gateStep("five", "a", "b")).status, 409, "no other write goes in the meantime");
  assert.equal(noteOf("five"), BUSY, "and that says so");
  server.wait = null;
  release();
  await saving;
  await settled();
  assert.deepEqual(sent.map(([path, body]) => gated(path, body)), ["/steps", "/steps/c/edit", "/steps/c/move", "/gates a<c", "/gates b<s1"]);
  assert.equal(noteOf("five"), BUSY, "what the refused press said stays until the next press");
  assert.deepEqual(kept().filter((write) => write.kind === "add"), [], "the add leaves once its gate is sent");
});

test("Save step while another write is in flight keeps the form and says why", async () => {
  let release;
  server.wait = () => new Promise((resolve) => (release = resolve));
  typeNote("five", "First");
  const noting = sendNote("five");
  await settled();
  openForm("five", STEPS, STEPS[0]);
  typeForm("five", { title: "Renamed" });
  await saveForm("five", STEPS);
  assert.match(formOf("five").error, /still being sent/);
  server.wait = null;
  release();
  await noting;
});

test("an edit Priory did not confirm that folds after all still says its move was not sent", async () => {
  server.timeout = (kind) => kind === "edit";
  openForm("five", STEPS, STEPS[0]);
  typeForm("five", { title: "Renamed", place: "b" });
  await saveForm("five", STEPS);
  server.fold();
  assert.equal(noteOf("five"), "Priory saved this edit after all. Its move was not sent.");
  assert.deepEqual(sent.map(([path]) => path), ["/steps/a/edit"]);
});

test("an add Priory did not confirm sends no gate without the step's id, and says so once it folds", async () => {
  server.timeout = (kind) => kind === "add";
  await addGated();
  server.fold();
  await settled();
  assert.deepEqual(sent.map(([path]) => path), ["/steps"]);
  assert.equal(noteOf("five"), "Priory saved this new step after all. Its gate was not sent.");
});

test("two writes one read settles each say what they did not send, in one note", async () => {
  server.timeout = (kind) => kind === "edit";
  for (const [at, place] of [[0, "b"], [3, "top"]]) {
    const steps = [...STEPS, step("d", 3)];
    server.rows.d = { title: "D", command: null, kind: "command" };
    openForm("five", steps, steps[at]);
    typeForm("five", { title: `Renamed ${at}`, place });
    await saveForm("five", steps);
  }
  server.fold();
  assert.equal(noteOf("five"), "Priory saved this edit after all. Its move was not sent. Priory saved this edit after all. Its move was not sent.");
});

test("a command turned into a pull request and back before a fold sends no pull request", async () => {
  openForm("five", STEPS, STEPS[1]);
  typeForm("five", { kind: "pull_request", pull_request: "acme/shop#9" });
  await saveForm("five", STEPS);
  const drawn = drawnSteps("five", STEPS);
  openForm("five", drawn, drawn[1]);
  typeForm("five", { kind: "command" });
  await saveForm("five", drawn);
  assert.equal("pull_request" in sent.at(-1)[1], false);
  assert.equal(noteOf("five"), null, "the server took it");
  server.fold();
  assert.deepEqual([server.rows.b.kind, server.rows.b.pull_request], ["command", null]);
});

test("a move whose connection drops sends no gate, and says the gate was not sent", async () => {
  server.drop = (kind) => kind === "move";
  openForm("five", STEPS, STEPS[0]);
  typeForm("five", { title: "Renamed", place: "b" });
  typeForm("five", { ...boxOf(formOf("five"), STEPS), waits: true });
  await saveForm("five", STEPS);
  assert.deepEqual(sent.map(([path]) => path), ["/steps/a/edit", "/steps/a/move"]);
  assert.match(noteOf("five"), /did not confirm it.*Its gate was not sent\.$/);
});

test("a gate that waited on its add's fold keeps the note the write before it left", async () => {
  await addGated();
  let release;
  server.wait = (kind) => (kind === "note" ? new Promise((resolve) => (release = resolve)) : null);
  server.answer = (kind) => (kind === "note" ? [503, { error: "the log cannot be reached" }] : null);
  typeNote("five", "First");
  const noting = sendNote("five");
  await settled();
  server.fold();
  server.wait = null;
  release();
  await noting;
  await settled();
  assert.equal(sent.at(-1)[0], "/gates", "the gate went");
  assert.equal(noteOf("five"), "Could not send: the log cannot be reached. Its words are back in the field.");
});

test("a gate that waited on its add's fold while Start runbook was in flight goes once Start ends", async () => {
  await addGated();
  let release;
  server.wait = (kind) => (kind === "add" ? new Promise((resolve) => (release = resolve)) : null);
  const draft = { title: "Next", lines: "acme/shop#1", repo: "" };
  edits.set({ ...edits.get(), draft, preview: { steps: [{}] }, previewed: `${draft.lines}\n` });
  const starting = startRunbook(() => {});
  await settled();
  server.fold();
  server.wait = null;
  release();
  await starting;
  await settled();
  assert.deepEqual(sent.at(-1), ["/gates", { step: "b", after: "s1", moment: "start" }]);
});

test("a later write of a save keeps a refusal that a read brought while the save was in flight", async () => {
  openForm("five", STEPS, STEPS[2]);
  typeForm("five", { title: "Gone soon" });
  await saveForm("five", STEPS);
  delete server.rows.c; // another person removes step c, so the fold refuses that edit
  let release;
  server.wait = (kind) => (kind === "edit" ? new Promise((resolve) => (release = resolve)) : null);
  openForm("five", STEPS, STEPS[0]);
  typeForm("five", { title: "Renamed", place: "b" });
  const saving = saveForm("five", STEPS);
  await settled();
  server.fold();
  server.wait = null;
  release();
  await saving;
  assert.deepEqual(sent.map(([path]) => path), ["/steps/c/edit", "/steps/a/edit", "/steps/a/move"]);
  assert.match(noteOf("five"), /did not save this edit/);
});

test("forms refused while another is open wait behind it, oldest first, and each opens with its note", async () => {
  openForm("five", STEPS, STEPS[2]);
  typeForm("five", { title: "First" });
  await saveForm("five", STEPS);
  openForm("five", STEPS, STEPS[1]);
  typeForm("five", { title: "Second" });
  await saveForm("five", STEPS);
  openForm("five", STEPS);
  typeForm("five", { kind: "command", title: "Typing" });
  delete server.rows.b; // another person removes steps b and c, so the fold refuses both edits
  delete server.rows.c;
  server.fold();
  assert.equal(formOf("five").title, "Typing", "the open form stays");
  assert.doesNotMatch(noteOf("five"), /are back in the form/);
  assert.equal(noteOf("five").match(/Its words come back in the form once you save or close the one open\./g).length, 2);
  await saveForm("five", STEPS);
  assert.equal(formOf("five").title, "First", "saving the open form opens the oldest");
  assert.equal(noteOf("five"), "Priory did not save this edit: the step changed before it was applied. Its words are back in the form.");
  closeForm("five");
  assert.equal(formOf("five").title, "Second", "closing it opens the next");
  closeForm("five");
  assert.equal(formOf("five"), null);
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

test("an add whose fold was read before its gate went sends the gate after a reload", async () => {
  await addGated();
  server.wait = () => new Promise(() => {}); // the page closes before the gate is answered
  server.fold();
  await settled();
  server.wait = null;
  sent = [];
  const fresh = await import(`./runbookedits.js?gate=${Math.random()}`);
  await settled();
  assert.deepEqual(sent.map(([path, body]) => gated(path, body)), ["/gates b<s1"]);
  assert.equal(fresh.edits.get().pending.some((write) => write.kind === "add"), false);
});

test("an add dropped after an hour with its gate says so when the page next opens", async () => {
  const old = { id: 1, runbook: "five", kind: "add", body: { title: "Old" }, then: [{ kind: "gate", step: "b", remove: false }], message: "00000000-0000-4000-8000-000000000077", answered: Date.now() - 2 * 60 * 60 * 1000 };
  stored.set("priory.runbook.pending", JSON.stringify([old]));
  const fresh = await import(`./runbookedits.js?lost=${Math.random()}`);
  assert.equal(fresh.noteOf("five"), LOST_GATE);
  assert.deepEqual(fresh.edits.get().pending, []);
  const again = await import(`./runbookedits.js?again=${Math.random()}`);
  assert.equal(again.noteOf("five"), LOST_GATE, "the note stays over a reload");
  again.toggleMenu("five", "a");
  const pressed = await import(`./runbookedits.js?pressed=${Math.random()}`);
  assert.equal(pressed.noteOf("five"), null, "a press cleared it");
});

test("forms that came back wait over a reload, as long and as many as the writes the page waits for", async () => {
  const back = (title, at) => ({ form: { runbook: "eight", step: null, kind: "command", title, pull_request: "", command: "", environment: "", place: "end", gated: null, waits: false, was: null, error: null }, note: { id: title, text: `${title} came back.`, kinds: ["add"] }, at });
  const fresh = Array.from({ length: KEPT_MOST + 1 }, (_, at) => back(`T${at}`, Date.now() - 1000 + at));
  stored.set("priory.runbook.form", JSON.stringify({ drafts: {}, notes: {}, returned: { eight: [back("Aged", Date.now() - KEPT_MS), ...fresh] } }));
  const page = await import(`./runbookform.js?returned=${Math.random()}`);
  const titles = [];
  while (page.formOf("eight")) {
    titles.push(page.formOf("eight").title);
    page.closeForm("eight");
  }
  assert.deepEqual(titles, fresh.slice(1).map((each) => each.form.title), "the hour-old one and the oldest over 64 are gone");
  assert.equal(noteOf("eight"), `T${KEPT_MOST} came back.`);
});

test("a form an older page kept opens as its runbook's", async () => {
  stored.set("priory.runbook.form", JSON.stringify({ form: { runbook: "seven", step: null, title: "Old" }, notes: {} }));
  const fresh = await import(`./runbookform.js?older=${Math.random()}`);
  assert.equal(fresh.formOf("seven").title, "Old");
  stored.delete("priory.runbook.form");
});
