// A person's writes to a runbook from the Runbooks page: the New runbook form with its preview, and
// each row's menu (docs/design/standalone-runbooks.md, Editing in the view).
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
// read. `newing`: the form is open. `open`: the row whose menu is open, and `armed` its Remove after
// the first press, each { runbook, step }. `busy`: a write is in flight. `note`: what the last write
// said, { runbook, text }. `pending`: each write sent that no read has shown yet, oldest first.
const EMPTY = () => ({ draft: BLANK, warning: null, preview: null, previewed: null, newing: false, open: null, armed: null, busy: false, note: null, pending: [] });
// The writes this machine has not folded stay on the device too, so a reload still says a runbook
// is opening, and still waits for each fold.
const PENDING_KEY = "priory.runbook.pending";
export const KEPT_MS = 60 * 60 * 1000;
export const KEPT_MOST = 64;
const KEPT = ["id", "runbook", "kind", "step", "body", "title", "draft", "message", "answered", "unconfirmed", "warning", "late", "lateAt"];
const keptPending = () => {
  try {
    const pending = JSON.parse(localStorage.getItem(PENDING_KEY) || "[]");
    // The server refuses a read that asks after an id that is not one, so only message ids stay. A
    // write an hour old will not fold now, and the read asks after at most KEPT_MOST.
    const ids = Array.isArray(pending) ? pending.filter((write) => /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(write?.message ?? "")) : [];
    return ids.filter((write) => Date.now() - (write.answered ?? 0) < KEPT_MS).slice(-KEPT_MOST);
  } catch {
    return [];
  }
};
export const edits = store({ ...EMPTY(), ...kept(localStorage.getItem(DRAFT_KEY)), pending: keptPending() });
function change(part) {
  edits.set({ ...edits.get(), ...part });
  if (!("pending" in part)) return;
  const pending = part.pending.filter((write) => write.message).map((write) => Object.fromEntries(KEPT.filter((field) => field in write).map((field) => [field, write[field]])));
  try {
    if (pending.length) localStorage.setItem(PENDING_KEY, JSON.stringify(pending));
    else localStorage.removeItem(PENDING_KEY);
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

onSignOut(() => {
  disarm();
  stopPreview();
  for (const write of edits.get().pending) clearTimeout(write.timer);
  try {
    localStorage.removeItem(DRAFT_KEY);
    localStorage.removeItem(PENDING_KEY);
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
    return refresh();
  }
  const slug = String(body.ok).replace(/^runbook:/, "");
  pend({ runbook: slug, kind: "start", title: state.draft.title.trim(), draft: state.draft, message: body.message });
  const unchanged = sameDraft(state.draft);
  change({ busy: false, ...(unchanged ? { draft: BLANK, preview: null, previewed: null, newing: false } : {}) });
  keep();
  if (location.pathname === from) {
    go(`/runbooks/${slug}`);
    holdKeys();
  }
  refresh();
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

/** The body of `move` that puts step `id` of `steps` `where`: "up", "down", or "top" or the id it goes after. Null where it already is. */
export function moveBody(steps, id, where) {
  const at = steps.findIndex((step) => step.id === id);
  if (at < 0) return null;
  if (where === "up") return at > 0 ? { before: steps[at - 1].id } : null;
  if (where === "down") return at < steps.length - 1 ? { after: steps[at + 1].id } : null;
  if (where === "top") return at > 0 ? { top: true } : null;
  return where !== id && steps[at - 1]?.id !== where ? { after: where } : null;
}

/** `steps` with `write`, a move or a removal, made. A step it names that is gone leaves them as they are. Made twice, it changes nothing more. */
function made(steps, write) {
  const at = steps.findIndex((step) => step.id === write.step);
  if (at < 0) return steps;
  const rest = steps.filter((_, index) => index !== at);
  if (write.kind === "remove") return rest;
  const { top, before, after } = write.body;
  const other = rest.findIndex((step) => step.id === (before ?? after));
  if (!top && other < 0) return steps;
  const to = top ? 0 : other + (after ? 1 : 0);
  return [...rest.slice(0, to), steps[at], ...rest.slice(to)];
}

/**
 * Runbook `runbook`'s `steps` as the person sees them: the list read, with each of their writes
 * this machine has not folded yet made over it, and numbered in that order. A write that answered
 * 504 is not drawn: its warning says it may be saved. Nor is one 10 s late: the list read is the
 * order that holds until it folds.
 */
export function drawnSteps(runbook, steps) {
  const writes = edits.get().pending.filter((write) => write.runbook === runbook && write.kind !== "start" && !write.unconfirmed && !write.late);
  if (!writes.length) return steps;
  return writes.reduce(made, steps).map((step, at) => ({ ...step, position: at + 1 }));
}

// A write waits this long from the server's answer for this machine's fold, then reads once more
// before it says the list has not caught up.
export const PENDING_MS = 10000;
let writes = Math.max(0, ...edits.get().pending.map((write) => write.id));
const LATE = {
  move: () => "The list has not caught up with this move after 10 s. Priory took it: check the order before you move a step again.",
  remove: () => "The list has not caught up with this removal after 10 s. Priory took it: check the steps before you remove one again.",
  start: (write) => `${write.title} has not reached the list after 10 s. Priory took it: check the runbooks before you start it again.`,
};
const REFUSED = {
  move: () => "Priory did not make this move: the list changed before it was applied. Check the order.",
  remove: () => "Priory did not remove this step: the list changed before it was applied. Check the steps.",
  start: (write) => `Priory did not open ${write.title}: another opening of its key came first. Start it again under another title.`,
};

// The ids of the messages the page waits for, which each read of the runbooks asks after.
askFolded(() => edits.get().pending.filter((write) => write.message).map((write) => write.message));
// A write kept over a reload waits out what is left of its 10 s.
for (const write of edits.get().pending) if (!write.late) sentAs(write.id, write.message, write.answered ?? Date.now());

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
    return change({ pending: edits.get().pending.filter((each) => each.id !== id), ...(write.warning ? { note: { runbook: write.runbook, text: write.warning, at: Date.now() } } : {}) });
  }
  change({ pending: edits.get().pending.map((each) => (each.id === id ? { ...each, late: true, lateAt: Date.now() } : each)) });
}

function settle(gone, notes = []) {
  if (!gone.length) return;
  for (const write of gone) clearTimeout(write.timer);
  const pending = edits.get().pending.filter((write) => !gone.includes(write));
  change({ pending, ...(notes.length ? { note: { ...notes.at(-1), at: Date.now() } } : {}) });
}

/**
 * What a read of the runbooks, `{ runbooks, folded }`, says of the person's writes: each whose
 * message this machine folded is settled, and the list read holds it. One the fold refused says so.
 */
export function seen(read) {
  const folded = read?.folded ?? {};
  const gone = [];
  const notes = [];
  for (const write of edits.get().pending) {
    const outcome = write.message && folded[write.message];
    if (!outcome) continue;
    gone.push(write);
    if (write.kind === "start" && write.unconfirmed) {
      // A start that answered 504 takes the draft it sent once it opened, and says it did not.
      if (sameDraft(write.draft)) change(outcome === "noted" ? { warning: null, draft: BLANK, preview: null, previewed: null } : { warning: REFUSED.start(write) });
      keep();
    } else if (outcome === "refused") {
      notes.push({ runbook: write.runbook, text: REFUSED[write.kind](write) });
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
}

/** Moves step `id` one place, to the top, or after another, in `steps` as drawn: one place, so a move made elsewhere at once keeps its own. */
export async function moveStep(runbook, steps, id, where) {
  const body = moveBody(steps, id, where);
  if (!body || edits.get().busy) return;
  await write(runbook, { kind: "move", step: id, body }, `/api/runbooks/${encodeURIComponent(runbook)}/steps/${encodeURIComponent(id)}/move`);
}

// A press this soon after the one that armed Remove is part of it, as the second tap of a quick pair.
export const ARMING_MS = 300;

/** Remove arms on its first press and sends on a second, from ARMING_MS to ARM_MS after it. */
export async function removeStep(runbook, id) {
  const { armed, busy } = edits.get();
  if (busy) return;
  if (!(armed?.runbook === runbook && armed.step === id)) {
    disarm();
    return change({ armed: { runbook, step: id, at: Date.now(), timer: setTimeout(() => change({ armed: null }), ARM_MS) } });
  }
  if (Date.now() - armed.at < ARMING_MS) return;
  disarm();
  change({ open: null });
  await write(runbook, { kind: "remove", step: id }, `/api/runbooks/${encodeURIComponent(runbook)}/steps/${encodeURIComponent(id)}/remove`);
}

// The write is drawn as soon as it is sent, and stays drawn until this machine folds its message,
// or the server refuses it.
async function write(runbook, change_, path) {
  const id = pend({ runbook, ...change_ });
  change({ busy: true, note: null });
  holdKeys();
  const { status, body } = await send(path, change_.body ?? {});
  if (status === 401) return refuse();
  const mine = () => edits.get().pending.filter((each) => each.id === id);
  if (status === 200 && body.message) sentAs(id, body.message);
  else if (status === 504 && body.message) {
    sentAs(id, body.message);
    change({ pending: edits.get().pending.map((each) => (each.id === id ? { ...each, unconfirmed: true, warning: writeNote(status, body), answered: Date.now() } : each)) });
  } else if (status !== 200) {
    settle(mine());
    change({ note: { runbook, text: writeNote(status, body), at: Date.now() } });
  }
  else settle(mine());
  change({ busy: false });
  holdKeys();
  refresh();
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
