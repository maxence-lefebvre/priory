// A person's writes to a runbook from the Runbooks page: the New runbook form with its preview, each
// row's menu, the step form, Done, notes and Close (docs/daemon/runbooks.md#what-a-write-does, and
// DESIGN.md#runbooks-page). Every write goes through `write` here.
import { ARM_MS } from "./asks.js";
import { refresh } from "./data.js";
import { plural } from "./desk.js";
import { askFolded, readRunbooks } from "./reads/runbooks.js";
import { api, onSignOut, post, refuse } from "./session.js";
import { store } from "./store.js";

// The New form's draft and its warning live on the device until Start lands, as the Add sheet's do.
const DRAFT_KEY = "priory.runbook.draft";
const BLANK = { title: "", lines: "", repo: "" };
const kept = (text) => {
  try {
    const { draft, warning } = JSON.parse(text || "{}");
    return draft ? { draft: { ...BLANK, ...draft }, warning: warning ?? null } : { draft: BLANK, warning: null };
  } catch {
    return { draft: BLANK, warning: null };
  }
};

// `draft`: the New form's fields, and `warning` what its last Start said. `preview`: what the
// server read of the list, { steps } or { error }, for `previewed`, the lines and repository it
// read. `newing`: the form is open. `open`: the row whose menu is open, and `side` the step whose
// panel is open, each { runbook, step }. `armed`: a Remove, Done or Close after its first press,
// { act, runbook, step }. `copied`: the command the panel's Copy copied last, { runbook, step, command }.
// `busy`: a write is in flight. `note`: what the last write said,
// { runbook, text, at, said }, kept on the device until a press clears it. `pending`: each write
// sent that no read has shown yet, oldest first.
const EMPTY = () => ({ draft: BLANK, warning: null, preview: null, previewed: null, newing: false, open: null, side: null, armed: null, copied: null, busy: false, note: null, pending: [] });
// The writes this machine has not folded stay on the device too, so a reload still says a runbook
// is opening, and still waits for each fold.
const PENDING_KEY = "priory.runbook.pending";
export const KEPT_MS = 60 * 60 * 1000;
export const KEPT_MOST = 64;
// `folded`: an add this machine folded, kept until the gates it carries are sent.
const KEPT = ["id", "runbook", "kind", "step", "body", "title", "draft", "made", "then", "unsent", "message", "answered", "unconfirmed", "warning", "late", "lateAt", "folded"];
export const LOST_GATE = "The page stopped waiting for a step added over an hour ago, so its gate was not sent. Check the steps, and add the gate again.";
const keptPending = () => {
  try {
    const pending = JSON.parse(localStorage.getItem(PENDING_KEY) || "[]");
    // The server refuses a read that asks after an id that is not one, so only message ids stay. A
    // write an hour old will not fold now, and the read asks after at most KEPT_MOST.
    const ids = Array.isArray(pending) ? pending.filter((write) => /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(write?.message ?? "")) : [];
    const kept = ids.filter((write) => Date.now() - (write.answered ?? 0) < KEPT_MS).slice(-KEPT_MOST);
    // An add dropped with the gates it carries says so once, under its runbook.
    const lost = ids.filter((write) => !kept.includes(write) && write.then?.length).at(-1);
    return { pending: kept, note: lost ? joined(keptNote(), { runbook: lost.runbook, text: LOST_GATE, at: Date.now(), said: [{ id: partId(), text: LOST_GATE, kinds: ["add", "gate"] }] }) : keptNote() };
  } catch {
    return { pending: [], note: keptNote() };
  }
};
const NOTE_KEY = "priory.runbook.note";
function keptNote() {
  try {
    const note = JSON.parse(localStorage.getItem(NOTE_KEY) || "null");
    return typeof note?.runbook === "string" && typeof note.text === "string" && Array.isArray(note.said) && Date.now() - (note.at ?? 0) < KEPT_MS ? note : null;
  } catch {
    return null;
  }
}
// A note kept from the last page and one this load says, under the same runbook, read as one.
const joined = (older, newer) => (older?.runbook === newer.runbook ? { ...newer, text: `${older.text} ${newer.text}`, said: [...older.said, ...newer.said] } : newer);
// Each part of a note keeps its id over a reload, and when a returned form says it again.
let parts = 0;
export const partId = () => `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}-${(parts += 1)}`;
export const edits = store({ ...EMPTY(), ...kept(localStorage.getItem(DRAFT_KEY)), ...keptPending() });
function change(part) {
  edits.set({ ...edits.get(), ...part });
  if ("note" in part) keepNote(part.note);
  if (!("pending" in part)) return;
  const pending = part.pending.filter((write) => write.message).map((write) => Object.fromEntries(KEPT.filter((field) => field in write).map((field) => [field, write[field]])));
  try {
    if (pending.length) localStorage.setItem(PENDING_KEY, JSON.stringify(pending));
    else localStorage.removeItem(PENDING_KEY);
  } catch {}
}

function keepNote(note) {
  try {
    if (note) localStorage.setItem(NOTE_KEY, JSON.stringify(note));
    else localStorage.removeItem(NOTE_KEY);
  } catch {}
}

// A full storage keeps the draft on this page only: typing and the preview go on.
function keep() {
  const { draft, warning } = edits.get();
  try {
    if (!warning && !draft.title && !draft.lines && !draft.repo) localStorage.removeItem(DRAFT_KEY);
    else localStorage.setItem(DRAFT_KEY, JSON.stringify({ draft, warning }));
  } catch {}
}

/** Takes the draft another tab kept, or emptied as it started it, and reads its preview again. */
export function keptElsewhere(text) {
  stopPreview();
  change({ ...kept(text), preview: null, previewed: null });
  readSoon(edits.get().draft);
}
if (typeof window !== "undefined" && window.addEventListener) {
  window.addEventListener("storage", (event) => {
    if (event.key === DRAFT_KEY) keptElsewhere(event.newValue);
  });
}

// The kept list is written once at load, so a write dropped from it stays dropped, and says so once.
change({ pending: edits.get().pending, note: edits.get().note });

onSignOut(() => {
  disarm();
  stopPreview();
  for (const write of edits.get().pending) clearTimeout(write.timer);
  following = [];
  saving = null;
  try {
    localStorage.removeItem(DRAFT_KEY);
    localStorage.removeItem(PENDING_KEY);
    localStorage.removeItem(NOTE_KEY);
  } catch {}
  edits.set(EMPTY());
});

/** The body `POST /api/runbooks` takes for `draft`. */
export const newBody = (draft) => ({ title: draft.title.trim(), lines: draft.lines.split("\n"), ...(draft.repo.trim() && { repo: draft.repo.trim() }) });
const readOf = (draft) => `${draft.lines}\n${draft.repo.trim()}`;

/** The line over the preview: "6 steps: 5 pull requests and 1 command." */
export function previewWords(steps) {
  const pulls = steps.filter((step) => step.kind === "pull_request").length;
  const commands = steps.filter((step) => step.kind === "command" && step.command).length;
  const others = steps.length - pulls - commands;
  const parts = [pulls && plural(pulls, "pull request"), commands && plural(commands, "command"), others && plural(others, "other step")].filter(Boolean);
  const words = parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}` : parts[0];
  return `${plural(steps.length, "step")}: ${words}.`;
}

/** Whether Start runbook sends: a title, and a preview of these very lines and repository that read a step and refused none. */
export const startable = ({ draft, preview, previewed, busy }) => !busy && Boolean(draft.title.trim()) && previewed === readOf(draft) && preview?.steps?.length > 0;

/** `text` quoted for a POSIX shell, so the CLI line never shows it as a command. */
export const shellQuote = (text) => `'${text.replaceAll("'", `'\\''`)}'`;

/** What a write that did not go says. A 504 or a dropped connection may have stored it: the page reads again, and never sends it again by itself. */
export function writeNote(status, body) {
  if (status === 504 || status === 0) return "Priory may have saved this but did not confirm it. The page read the runbooks again: check them before you send it again.";
  if (status === 503) return `Could not send: ${body.error || "the log cannot be reached"}.`;
  return `Not sent: ${body.error || `the server answered ${status}`}.`;
}

async function send(path, body) {
  try {
    return await post(path, body);
  } catch {
    return { status: 0, body: {} };
  }
}

let asked = 0;
let timer = null;
function stopPreview() {
  clearTimeout(timer);
  asked += 1;
}

/** Keeps a change to the New form, and reads the list's preview once typing pauses. */
export function typeDraft(part) {
  const draft = { ...edits.get().draft, ...part };
  change({ draft, warning: null, newing: true });
  keep();
  if (!("lines" in part) && !("repo" in part)) return;
  stopPreview();
  readSoon(draft);
}

function readSoon(draft) {
  if (!draft.lines.trim()) return change({ preview: { steps: [] }, previewed: readOf(draft) });
  timer = setTimeout(() => readPreview(draft), 300);
}

// A draft kept over a reload reads its preview once, so Start can send it.
if (edits.get().draft.lines.trim()) readSoon(edits.get().draft);

async function readPreview(draft) {
  const at = asked;
  const { status, body } = await send("/api/runbooks", { ...newBody(draft), title: draft.title.trim() || "Preview", preview: true });
  if (at !== asked) return;
  if (status === 401) return refuse();
  change({ preview: status === 200 ? { steps: body.steps } : { error: status === 422 ? body.error : writeNote(status, body) }, previewed: readOf(draft) });
}

/**
 * Sends the New form. On a 200 the runbook is opening until a read holds it, and `go` opens its
 * address, unless the person left the page meanwhile. Words typed while it ran stay as the draft.
 */
export async function startRunbook(go) {
  const state = edits.get();
  if (!startable(state)) return;
  stopPreview();
  const from = location.pathname;
  change({ busy: true, warning: null });
  const { status, body } = await send("/api/runbooks", newBody(state.draft));
  if (status === 401) return refuse();
  if (status !== 200) {
    // The fold of a start the log may hold takes the warning and the draft it sent away.
    if (status === 504 && body.message) pend({ runbook: null, kind: "start", title: state.draft.title.trim(), draft: state.draft, message: body.message, unconfirmed: true });
    change({ busy: false, warning: writeNote(status, body) });
    keep();
    sendFollowing();
    return refresh();
  }
  const slug = String(body.ok).replace(/^runbook:/, "");
  pend({ runbook: slug, kind: "start", title: state.draft.title.trim(), draft: state.draft, message: body.message });
  const unchanged = sameDraft(state.draft);
  change({ busy: false, ...(unchanged ? { draft: BLANK, preview: null, previewed: null, newing: false } : {}) });
  keep();
  if (location.pathname === from) {
    go(`/work/runbooks/${slug}`);
    holdKeys();
  }
  refresh();
  // A gate that waited on its add's fold while Start was in flight goes now.
  sendFollowing();
}

const sameDraft = (draft) => JSON.stringify(edits.get().draft) === JSON.stringify(draft);

/** The start of the runbook at `runbook` that this machine has not folded yet, or null. */
export const opening = (runbook) => edits.get().pending.find((write) => write.kind === "start" && write.runbook === runbook) ?? null;

export const openNew = (newing) => change({ newing, open: null, note: null });

export function disarm() {
  const { armed } = edits.get();
  if (!armed) return;
  clearTimeout(armed.timer);
  change({ armed: null });
}

/** Opens the menu of step `step` of the runbook at `runbook`, its batch id or slug, or closes it. */
export function toggleMenu(runbook, step) {
  disarm();
  const { open } = edits.get();
  change({ open: open?.runbook === runbook && open.step === step ? null : { runbook, step }, note: null });
}

/** Opens the panel of step `step` of the runbook at `runbook`, or closes it with null. */
export function pickStep(runbook, step) {
  disarm();
  change({ side: step ? { runbook, step } : null, open: null });
}

/** Copies `command` of `step` of the runbook at `runbook`, and says so on its Copy until another copy. */
export const copyStep = (runbook, step, command) =>
  navigator.clipboard?.writeText(command).then(() => change({ copied: { runbook, step, command } }), () => change({ copied: null }));

/** Whether Copy copied `command` of `step` of `runbook` last: another step, or another command, reads Copy at its first draw. */
export function copiedFor(runbook, step, command) {
  const { copied } = edits.get();
  return copied?.runbook === runbook && copied.step === step && copied.command === command;
}

/** The press of `act` on `step` of `runbook` that is armed, or null. */
export function armedFor(act, runbook, step = null) {
  const { armed } = edits.get();
  return armed?.act === act && armed.runbook === runbook && armed.step === step ? armed : null;
}

// A press this soon after the one that armed is part of it, as the second tap of a quick pair.
export const ARMING_MS = 300;

/** Whether this press of `act` sends: the first arms it, and a second from ARMING_MS to ARM_MS after it sends. */
function pressed(act, runbook, step) {
  if (edits.get().busy) return false;
  const armed = armedFor(act, runbook, step);
  if (!armed) {
    disarm();
    change({ armed: { act, runbook, step, at: Date.now(), timer: setTimeout(() => change({ armed: null }), ARM_MS) } });
    return false;
  }
  if (Date.now() - armed.at < ARMING_MS) return false;
  disarm();
  return true;
}

/** The body of `move` that puts step `id` of `steps` `where`: "up", "down", or "top" or the id it goes after. Null where it already is. */
export function moveBody(steps, id, where) {
  const at = steps.findIndex((step) => step.id === id);
  if (at < 0) return null;
  if (where === "up") return at > 0 ? { before: steps[at - 1].id } : null;
  if (where === "down") return at < steps.length - 1 ? { after: steps[at + 1].id } : null;
  if (where === "top") return at > 0 ? { top: true } : null;
  return where !== id && steps[at - 1]?.id !== where ? { after: where } : null;
}

const DONE = ["merged", "done"];
// An emptied field of an edit clears it.
const cleared = (text) => (text === "" ? null : text);

/** The step an add draws until its fold: its fields, and the id the server gave it once it answered. */
function added(write) {
  const { kind = "command", title, command, environment, pull_request } = write.body;
  const id = write.made ?? `new-${write.id}`;
  return { id, kind: "operational", operation: kind, title: title ?? String(pull_request ?? "").replace(/^github:/, ""), status: "to do", command: command ?? null, environment: environment ?? null, pull_request: pull_request ?? null, by: "me", entries: [], pull_requests: [], gates: [] };
}

/** `steps` with `write` made. A step it names that is gone leaves them as they are. Made twice, it changes nothing more. */
function made(steps, write) {
  if (write.kind === "add") {
    if (write.made && steps.some((step) => step.id === write.made)) return steps;
    const { top, after } = write.body;
    const other = steps.findIndex((step) => step.id === after);
    const to = top ? 0 : after && other >= 0 ? other + 1 : steps.length;
    return [...steps.slice(0, to), added(write), ...steps.slice(to)];
  }
  if (!["move", "remove", "edit", "done", "gate"].includes(write.kind)) return steps;
  const at = steps.findIndex((step) => step.id === write.step);
  if (at < 0) return steps;
  const step = steps[at];
  const swapped = (next) => steps.map((each, index) => (index === at ? next : each));
  if (write.kind === "edit") {
    const { kind, title, command, environment, pull_request } = write.body;
    const fields = Object.entries({ operation: kind, title: cleared(title), command: cleared(command), environment: cleared(environment), pull_request }).filter(([, value]) => value !== undefined);
    const next = { ...step, ...Object.fromEntries(fields) };
    // A pull request step with no title of its own shows its pull request's, as the list does.
    return swapped(next.title === null ? { ...next, title: step.pull_requests?.[0]?.title ?? String(next.pull_request ?? "").replace(/^github:/, "") } : next);
  }
  if (write.kind === "done") return DONE.includes(step.status) === !write.body.undo || step.status === "merged" ? steps : swapped({ ...step, status: write.body.undo ? "to do" : "done", done_by: write.body.undo ? null : "me" });
  if (write.kind === "gate") {
    const others = step.gates.filter((gate) => gate.after !== write.body.after);
    return swapped({ ...step, gates: write.body.remove ? others : [...others, { after: write.body.after, moment: write.body.moment, met: false }] });
  }
  const rest = steps.filter((_, index) => index !== at);
  if (write.kind === "remove") return rest;
  const { top, before, after } = write.body;
  const other = rest.findIndex((step) => step.id === (before ?? after));
  if (!top && other < 0) return steps;
  const to = top ? 0 : other + (after ? 1 : 0);
  return [...rest.slice(0, to), steps[at], ...rest.slice(to)];
}

// The writes of `runbook` drawn over the list read. One that answered 504 is not: its warning says it
// may be saved. Nor is one 10 s late: the list read is what holds until it folds.
const drawing = (runbook) => edits.get().pending.filter((write) => write.runbook === runbook && write.kind !== "start" && !write.unconfirmed && !write.late);

/**
 * Runbook `runbook`'s `steps` as the person sees them: the list read, with each of their writes
 * this machine has not folded yet made over it, numbered in that order, and each gate placed and
 * met by the steps drawn.
 */
export function drawnSteps(runbook, steps) {
  const writes = drawing(runbook);
  if (!writes.length) return steps;
  const drawn = writes.reduce(made, steps).map((step, at) => ({ ...step, position: at + 1 }));
  const byId = new Map(drawn.map((step) => [step.id, step]));
  const placed = (gate) => ({ ...gate, after_position: byId.get(gate.after).position, met: DONE.includes(byId.get(gate.after).status) });
  return drawn.map((step) => (step.gates?.length ? { ...step, gates: step.gates.filter((gate) => byId.has(gate.after)).map(placed) } : step));
}

/** Runbook `runbook`'s `notes` with the person's notes and removals that have not folded yet. */
export function drawnNotes(runbook, notes) {
  const writes = drawing(runbook).filter((write) => write.kind === "note");
  if (!writes.length) return notes;
  const gone = new Set(writes.map((write) => write.body.remove).filter(Boolean));
  const kept = notes.filter((note) => !gone.has(note.id));
  const ids = new Set(kept.map((note) => note.id));
  const fresh = writes.filter((write) => write.body.text && !ids.has(write.made)).map((write) => ({ id: write.made ?? `new-${write.id}`, text: write.body.text, by: "me", written: null }));
  return [...kept, ...fresh];
}

/** Whether the person closed runbook `runbook` and this machine has not folded it yet. */
export const closing = (runbook) => drawing(runbook).some((write) => write.kind === "close");

// A write waits this long from the server's answer for this machine's fold, then reads once more
// before it says the list has not caught up.
export const PENDING_MS = 10000;
let writes = Math.max(0, ...edits.get().pending.map((write) => write.id));
const LATE = {
  move: () => "The list has not caught up with this move after 10 s. Priory took it: check the order before you move a step again.",
  remove: () => "The list has not caught up with this removal after 10 s. Priory took it: check the steps before you remove one again.",
  start: (write) => `${write.title} has not reached the list after 10 s. Priory took it: check the runbooks before you start it again.`,
  add: (write) => `The list has not caught up with this new step after 10 s. Priory took it: check the steps before you add it again.${write.then?.length ? " Its gate goes once the list holds the step." : ""}`,
  edit: () => "The list has not caught up with this edit after 10 s. Priory took it: check the step before you edit it again.",
  done: (write) => `The list has not caught up with ${write.body.undo ? "this step back to do" : "this Done"} after 10 s. Priory took it: check the step before you press it again.`,
  gate: () => "The list has not caught up with this gate after 10 s. Priory took it: check the step before you change its gate again.",
  note: (write) => `The list has not caught up with this ${write.body.remove ? "removal" : "note"} after 10 s. Priory took it: check the notes before you write it again.`,
  close: (write) => `${write.title} has not closed after 10 s. Priory took it: check the runbooks before you close it again.`,
};
const REFUSED = {
  move: () => "Priory did not make this move: the list changed before it was applied. Check the order.",
  remove: () => "Priory did not remove this step: the list changed before it was applied. Check the steps.",
  start: (write) => `Priory did not open ${write.title}: another opening of its key came first. Start it again under another title.`,
  add: () => "Priory did not add this step: the list changed before it was applied.",
  edit: () => "Priory did not save this edit: the step changed before it was applied.",
  done: (write) => `Priory did not ${write.body.undo ? "put this step back to do" : "mark this step done"}: it changed before it was applied. Check the step.`,
  gate: () => "Priory did not change this gate: the steps changed before it was applied. Check the gates.",
  note: (write) => (write.body.remove ? "Priory did not remove this note: it was gone before it was applied." : "Priory did not save this note: the runbook changed before it was applied."),
  close: (write) => `Priory did not close ${write.title}: it changed before it was applied. Check the runbook.`,
};

// What the page says of a write that did not go: why, then what was to follow it and was not sent.
const saying = (text, write) => (write?.unsent ? `${text} ${write.unsent}` : text);

// Where a refused write's words went, as `giveBack` answers: the open form, the form once the one
// open closes, the note field, or nowhere since the field holds other words.
const BACK = {
  form: () => "Its words are back in the form.",
  queued: () => "Its words come back in the form once you save or close the one open.",
  field: () => "Its words are back in the field.",
  kept: (write) => `The field holds other words, so its words are here: "${write.draft}".`,
};
const backSaying = (text, write, where) => saying(BACK[where] ? `${text} ${BACK[where](write)}` : text, write);

// Gives a refused write's words back to the field they came from, and answers where they went.
// `note` is what a returned form says once it opens.
let giveBack = () => null;
export const refusedTo = (back) => {
  giveBack = back;
};

/** Says why `write` did not go with `text`, gives its words back, and says where they went. */
function refused(write, text) {
  const id = partId();
  const where = write.draft ? giveBack(write, { id, kinds: [write.kind], text: backSaying(text, write, "form") }) : null;
  say(write.runbook, backSaying(text, write, where), write.kind, id);
}

// The ids of the messages the page waits for, which each read of the runbooks asks after.
askFolded(() => edits.get().pending.filter((write) => write.message && !write.folded).map((write) => write.message));
// A write kept over a reload waits out what is left of its 10 s.
for (const write of edits.get().pending) if (!write.late && !write.folded) sentAs(write.id, write.message, write.answered ?? Date.now());

/** Adds `write`, and once its message is known, starts its wait. Returns its id. */
function pend(write) {
  writes += 1;
  const id = writes;
  change({ pending: [...edits.get().pending, { ...write, id, late: false, timer: null }] });
  if (write.message) sentAs(id, write.message);
  return id;
}

/** Write `id` published message `message`: its wait starts now. */
function sentAs(id, message, answered = Date.now()) {
  const timer = setTimeout(() => lateCheck(id), Math.max(0, answered + PENDING_MS - Date.now()));
  change({ pending: edits.get().pending.map((write) => (write.id === id ? { ...write, message, answered, timer } : write)) });
}

// It reads once more, whether or not the page is open, before it says anything.
async function lateCheck(id) {
  const waiting = () => edits.get().pending.find((write) => write.id === id);
  if (!waiting()) return;
  try {
    seen(await readRunbooks(api));
  } catch {}
  const write = waiting();
  if (!write) return;
  // A write the log may not hold leaves the wait: its warning stays as an ordinary note.
  if (write.unconfirmed) {
    clearTimeout(write.timer);
    // Its words go back to their field: the page cannot tell whether Priory holds them.
    change({ pending: edits.get().pending.filter((each) => each.id !== id) });
    return refused(write, writeNote(504, {}));
  }
  change({ pending: edits.get().pending.map((each) => (each.id === id ? { ...each, late: true, lateAt: Date.now() } : each)) });
}

function settle(gone, notes = []) {
  if (!gone.length) return;
  for (const write of gone) clearTimeout(write.timer);
  change({ pending: edits.get().pending.filter((write) => !gone.includes(write)) });
  for (const note of notes) {
    if (note.write) refused(note.write, note.text);
    else say(note.runbook, note.text, note.kind);
  }
}

// What the page says under a runbook's header. Words said within JOIN_MS of the last note of the same
// runbook join it, as the writes of one read or one moment do, so none is lost behind another.
// `said` keeps each part, with the kinds of write it is about.
const JOIN_MS = 1000;
function say(runbook, text, kind = null, id = partId()) {
  sayPart(runbook, { id, text, kinds: kind ? [kind] : [] });
}

/** Says `part`, `{ id, text, kinds }`, under runbook `runbook`. After a `press`, it is said alone. */
export function sayPart(runbook, part, press = false) {
  const { note } = edits.get();
  const at = Date.now();
  const said = [...(!press && note?.runbook === runbook && at - (note.at ?? 0) < JOIN_MS ? note.said ?? [{ id: partId(), text: note.text, kinds: [] }] : []), part];
  change({ note: { runbook, text: said.map((part) => part.text).join(" "), at, said } });
}

/**
 * What a read of the runbooks, `{ runbooks, folded }`, says of the person's writes: each whose
 * message this machine folded is settled, and the list read holds it. One the fold refused says so.
 */
export function seen(read) {
  const folded = read?.folded ?? {};
  const gone = [];
  const notes = [];
  const leading = [];
  for (const write of edits.get().pending) {
    const outcome = !write.folded && write.message && folded[write.message];
    if (!outcome) continue;
    // An add with the id the server gave it stays kept until its gates are sent.
    if (outcome === "noted" && write.then?.length && write.made) {
      leading.push(write);
      continue;
    }
    gone.push(write);
    if (write.kind === "start" && write.unconfirmed) {
      // A start that answered 504 takes the draft it sent once it opened, and says it did not.
      if (sameDraft(write.draft)) change(outcome === "noted" ? { warning: null, draft: BLANK, preview: null, previewed: null } : { warning: REFUSED.start(write) });
      keep();
    } else if (outcome === "noted") {
      // One Priory did not confirm sent nothing after it, and an add with no id has no gate to send:
      // what was held back stays said.
      if (write.unsent && (write.unconfirmed || write.then?.length)) notes.push({ runbook: write.runbook, text: `Priory saved this ${WHAT[write.kind] ?? "change"} after all. ${write.unsent}`, kind: null });
    } else if (outcome === "refused") {
      notes.push({ runbook: write.runbook, text: REFUSED[write.kind](write), write });
      // A start emptied the form at its 200: the refused one gives its draft back, unless the
      // person typed another.
      if (write.kind === "start" && write.draft && sameDraft(BLANK)) {
        change({ draft: write.draft });
        keep();
        readSoon(write.draft);
      }
    }
  }
  settle(gone, notes);
  if (!leading.length) return;
  for (const write of leading) clearTimeout(write.timer);
  const ids = new Set(leading.map((write) => write.id));
  change({ pending: edits.get().pending.map((write) => (ids.has(write.id) ? { ...write, folded: true, timer: null } : write)) });
  for (const write of leading) follow(write);
}

const WHAT = { add: "new step", edit: "edit", move: "move" };

/** Moves step `id` one place, to the top, or after another, in `steps` as drawn: one place, so a move made elsewhere at once keeps its own. */
export async function moveStep(runbook, steps, id, where, unsent = null, save = null) {
  const body = moveBody(steps, id, where);
  if (!body) return null;
  return write(runbook, { kind: "move", step: id, body, unsent }, `/api/runbooks/${encodeURIComponent(runbook)}/steps/${encodeURIComponent(id)}/move`, save);
}

const endpoint = (runbook, ...parts) => ["/api/runbooks", runbook, ...parts].map((part, index) => (index ? encodeURIComponent(part) : part)).join("/");

/** Remove arms on its first press and sends on a second, from ARMING_MS to ARM_MS after it. */
export async function removeStep(runbook, id) {
  if (!pressed("remove", runbook, id)) return;
  change({ open: null });
  await write(runbook, { kind: "remove", step: id }, endpoint(runbook, "steps", id, "remove"));
}

/**
 * Adds a step with `body`, its fields and place; `draft` is the form it came from. `then` holds the
 * gates that name the new step, `{ kind: "gate", step, remove }`, sent once this machine folds the
 * add, and `unsent` says so if it never does. Resolves to the new step's id, or null.
 */
export async function addStep(runbook, body, draft, then = [], unsent = null, save = null) {
  const { status, body: said } = await write(runbook, { kind: "add", body, draft, then, unsent }, endpoint(runbook, "steps"), save);
  return status === 200 ? said.id ?? null : null;
}

/**
 * Changes the fields `body` names of step `step`; `draft` is the form they came from. The server
 * fills a field left out from what it has folded, so an edit of this machine it has not folded yet
 * would be undone: its fields go again, less those its last kind does not have.
 */
export function editStep(runbook, step, body, draft, unsent = null, save = null) {
  const earlier = edits.get().pending.filter((write) => write.kind === "edit" && write.runbook === runbook && write.step === step);
  const merged = Object.assign({}, ...earlier.map((write) => write.body), body);
  const lacks = merged.kind === "pull_request" ? ["command", "environment"] : merged.kind ? ["pull_request"] : [];
  for (const field of lacks) delete merged[field];
  return write(runbook, { kind: "edit", step, body: merged, draft, unsent }, endpoint(runbook, "steps", step, "edit"), save);
}

/** The Done of step `step` that this machine has not folded yet, or null: Undo waits for it. */
export const doneFolding = (runbook, step) => edits.get().pending.find((write) => write.kind === "done" && write.runbook === runbook && write.step === step && !write.body.undo && !write.late && !write.unconfirmed) ?? null;

/** Done arms first, as Remove does. Undo puts a step back to do on one press, once its Done has folded. */
export async function doneStep(runbook, step, undo = false) {
  if (undo && doneFolding(runbook, step)) return null;
  if (!undo && !pressed("done", runbook, step)) return null;
  return write(runbook, { kind: "done", step, body: undo ? { undo: true } : {} }, endpoint(runbook, "steps", step, "done"));
}

/** Makes step `step` wait on the start of step `after`, or, with `remove`, stop waiting on it. */
export const gateStep = (runbook, step, after, remove = false, save = null) => write(runbook, { kind: "gate", step, body: remove ? { step, after, remove: true } : { step, after, moment: "start" } }, endpoint(runbook, "gates"), save);

/** Writes note `text` under runbook `runbook`. */
export const addNote = (runbook, text) => write(runbook, { kind: "note", body: { text }, draft: text }, endpoint(runbook, "notes"));

/** Removing a note arms first. */
export async function removeNote(runbook, note) {
  if (!pressed("unnote", runbook, note)) return;
  await write(runbook, { kind: "note", body: { remove: note } }, endpoint(runbook, "notes"));
}

/** Close arms first. Once it is sent, `go` leaves the runbook's address, unless the person left it meanwhile. */
export async function closeRunbook(runbook, title, go) {
  if (!pressed("close", runbook, null)) return;
  const from = location.pathname;
  const { status } = await write(runbook, { kind: "close", title, body: {} }, endpoint(runbook, "close"));
  if (status === 200 && location.pathname === from) go("/work/runbooks");
}

// The write is drawn as soon as it is sent, and stays drawn until this machine folds its message,
// or the server refuses it. A refused one gives its words back to their field. While a save holds
// the page's writes, only that save's go: one refused for that says so.
export const BUSY = "Not sent: another change on this page was still being sent. Try it again.";
async function write(runbook, change_, path, save = null) {
  if (edits.get().busy || (saving && save !== saving)) {
    say(runbook, saying(BUSY, change_), change_.kind);
    return { status: 409, body: {} };
  }
  const id = pend({ runbook, ...change_ });
  // A press clears what the last write said. A gate that waited on its add's fold is no press, and
  // nor is a save's second or third write: the note they would clear may be one the person has not
  // read, such as a refusal a read brought while the save was in flight.
  const press = !change_.held && !save?.sent;
  if (save) save.sent = true;
  change({ busy: true, ...(press ? { note: null } : {}) });
  holdKeys();
  const { status, body } = await send(path, change_.body ?? {});
  if (status === 401) {
    refuse();
    return { status, body };
  }
  const mine = () => edits.get().pending.filter((each) => each.id === id);
  if (status === 200 && body.message) {
    if (body.id) change({ pending: edits.get().pending.map((each) => (each.id === id ? { ...each, made: body.id } : each)) });
    sentAs(id, body.message);
  } else if (status === 504 && body.message) {
    sentAs(id, body.message);
    change({ pending: edits.get().pending.map((each) => (each.id === id ? { ...each, unconfirmed: true, warning: saying(writeNote(status, body), change_), answered: Date.now() } : each)) });
  } else if (status !== 200) {
    const [lost] = mine();
    settle(mine());
    if (lost) refused(lost, writeNote(status, body));
    else say(runbook, saying(writeNote(status, body), change_), change_.kind);
  }
  else settle(mine());
  change({ busy: false });
  holdKeys();
  refresh();
  sendFollowing();
  return { status, body };
}

// A save holds the page's writes from its first to its last, so nothing goes in between.
let saving = null;
/** Takes the page's writes for one save, or null while another write is in flight. */
export function holdSave() {
  if (saving || edits.get().busy) return null;
  saving = {};
  return saving;
}
/** Gives the writes back once save `save` sent its last, and sends what waited on it. */
export function endSave(save) {
  if (saving !== save) return;
  saving = null;
  sendFollowing();
}

// The gates that wait on their add's fold, oldest first: each goes once no write is in flight, and
// the add stays kept on the device until its last gate is sent.
let following = [];
function follow(write) {
  write.then.forEach((next, index) => following.push({ runbook: write.runbook, step: next.step, remove: next.remove, after: write.made, add: index === write.then.length - 1 ? write.id : null }));
  sendFollowing();
}
async function sendFollowing() {
  if (edits.get().busy || saving || !following.length) return;
  const { runbook, step, after, remove, add } = following.shift();
  await write(runbook, { kind: "gate", step, held: true, body: remove ? { step, after, remove: true } : { step, after, moment: "start" } }, endpoint(runbook, "gates"));
  if (add) settle(edits.get().pending.filter((write) => write.id === add));
}

/**
 * What the page says under runbook `runbook`'s header, or at its address: the newest of a write
 * that answered 504, one this machine has not folded 10 s on, and what the last write said.
 */
export function noteOf(runbook) {
  const { note, pending } = edits.get();
  const said = [];
  for (const write of pending.filter((each) => each.runbook === runbook)) {
    if (write.unconfirmed && write.warning) said.push({ at: write.answered ?? 0, text: write.warning });
    else if (write.late) said.push({ at: write.lateAt ?? 0, text: LATE[write.kind](write) });
  }
  if (note && note.runbook === runbook) said.push({ at: note.at ?? 0, text: note.text });
  // The newest first: a later refusal is never hidden behind an older warning.
  return said.reduce((newest, each) => (!newest || each.at >= newest.at ? each : newest), null)?.text ?? null;
}

/** Whether a key on a closed list of places changes its value without opening it, as an arrow or a letter does in Chrome on Linux. */
export const pickKey = (event) => !event.altKey && (event.key.length === 1 ? event.key !== " " : ["ArrowDown", "ArrowUp", "Home", "End", "PageDown", "PageUp"].includes(event.key));

// A control that a write takes away leaves the focus on the page's body, and a key the person typed
// meant for it would press a shortcut. From the send, and again from the answer, until they press
// or focus something or HOLD_MS pass, the page's keys are held.
export const HOLD_MS = 1000;
let heldAt = -Infinity;
const release = () => {
  heldAt = -Infinity;
};
function holdKeys() {
  if (typeof document === "undefined") return;
  for (const event of ["pointerdown", "focusin"]) document.addEventListener(event, release, { once: true, capture: true });
  heldAt = Date.now();
}

/** Whether a key typed now belongs to a control a write took away. */
export const keysHeld = () => Date.now() - heldAt < HOLD_MS && (!document.activeElement || document.activeElement === document.body);

// An add kept over a reload that had folded sends its gates again, once the module has loaded.
for (const write of edits.get().pending) if (write.folded && write.then?.length) follow(write);
