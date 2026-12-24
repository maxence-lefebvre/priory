// A person's writes to a runbook from the Runbooks page: the New runbook form with its preview, and
// each row's menu (docs/design/standalone-runbooks.md, Editing in the view).
import { ARM_MS } from "./asks.js";
import { refresh } from "./data.js";
import { plural } from "./desk.js";
import { named } from "./runbooks.js";
import { onSignOut, post, refuse } from "./session.js";
import { store } from "./store.js";

// The New form's draft and its warning live on the device until Start lands, as the Add sheet's do.
const DRAFT_KEY = "priory.runbook.draft";
const BLANK = { title: "", lines: "", repo: "" };
const kept = () => {
  try {
    const { draft, warning } = JSON.parse(localStorage.getItem(DRAFT_KEY) || "{}");
    return draft ? { draft: { ...BLANK, ...draft }, warning: warning ?? null, newing: true } : {};
  } catch {
    return {};
  }
};

// `draft`: the New form's fields, and `warning` what its last Start said. `preview`: what the
// server read of the list, { steps } or { error }, for `previewed`, the lines and repository it
// read. `newing`: the form is open. `open`: the row whose menu is open, and `armed` its Remove after
// the first press, each { runbook, step }. `busy`: a write is in flight. `note`: what the last write
// said, { runbook, text }. `pending`: each write sent that no read has shown yet, oldest first.
const EMPTY = () => ({ draft: BLANK, warning: null, preview: null, previewed: null, newing: false, open: null, armed: null, busy: false, note: null, pending: [] });
export const edits = store({ ...EMPTY(), ...kept() });
const change = (part) => edits.set({ ...edits.get(), ...part });

function keep() {
  const { draft, warning } = edits.get();
  if (!warning && !draft.title && !draft.lines && !draft.repo) localStorage.removeItem(DRAFT_KEY);
  else localStorage.setItem(DRAFT_KEY, JSON.stringify({ draft, warning }));
}

onSignOut(() => {
  disarm();
  stopPreview();
  for (const write of edits.get().pending) clearTimeout(write.timer);
  localStorage.removeItem(DRAFT_KEY);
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

/** What the last write to the runbook at `runbook` said, or null. */
export function noteOf(runbook) {
  const { note } = edits.get();
  return note && note.runbook === runbook ? note.text : null;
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
  if (!draft.lines.trim()) return change({ preview: { steps: [] }, previewed: readOf(draft) });
  timer = setTimeout(() => readPreview(draft), 300);
}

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
    change({ busy: false, warning: writeNote(status, body) });
    keep();
    return refresh();
  }
  const slug = String(body.ok).replace(/^runbook:/, "");
  pend({ runbook: slug, kind: "start", title: state.draft.title.trim() });
  const unchanged = JSON.stringify(edits.get().draft) === JSON.stringify(state.draft);
  change({ busy: false, ...(unchanged ? { draft: BLANK, preview: null, previewed: null, newing: false } : {}) });
  keep();
  if (location.pathname === from) {
    go(`/runbooks/${slug}`);
    holdKeys();
  }
  refresh();
}

/** The start of the runbook at `runbook` that no read has shown yet, or null. */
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

/** `steps` with `write`, a move or a removal, made. A step it names that is gone leaves them as they are. */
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

/** Whether `steps`, as a read holds them, show `write`. */
function shows(steps, write) {
  const at = steps.findIndex((step) => step.id === write.step);
  if (write.kind === "remove") return at < 0;
  const { top, before, after } = write.body;
  if (top) return at === 0;
  const other = steps.findIndex((step) => step.id === (before ?? after));
  return at >= 0 && other >= 0 && at === other + (after ? 1 : -1);
}

/** Runbook `runbook`'s `steps` as the person sees them: each write still pending made, and numbered in that order. */
export function drawnSteps(runbook, steps) {
  const writes = edits.get().pending.filter((write) => write.runbook === runbook && write.kind !== "start");
  if (!writes.length) return steps;
  return writes.reduce(made, steps).map((step, at) => ({ ...step, position: at + 1 }));
}

export const PENDING_MS = 10000;
let writes = 0;
const LATE = {
  move: () => "The list has not caught up with this move after 10 s. Priory took it: check the order before you move a step again.",
  remove: () => "The list has not caught up with this removal after 10 s. Priory took it: check the steps before you remove one again.",
  start: (write) => `${write.title} has not reached the list after 10 s. Priory took it: check the runbooks before you start it again.`,
};

function pend(write) {
  writes += 1;
  const id = writes;
  const timer = setTimeout(() => {
    const late = edits.get().pending.find((each) => each.id === id);
    if (!late) return;
    change({ pending: edits.get().pending.filter((each) => each.id !== id), note: { runbook: late.runbook, text: LATE[late.kind](late) } });
  }, PENDING_MS);
  change({ pending: [...edits.get().pending, { ...write, id, timer }] });
  return id;
}

function settle(gone) {
  if (!gone.length) return;
  for (const write of gone) clearTimeout(write.timer);
  change({ pending: edits.get().pending.filter((write) => !gone.includes(write)) });
}

/**
 * What a read of `runbooks` shows. The log folds a runbook's writes in order, so once a read shows
 * one, it holds every earlier one of that runbook too.
 */
export function seen(runbooks) {
  const { pending } = edits.get();
  const byId = new Map(runbooks.map((runbook) => [named(runbook).id, runbook]));
  const gone = [];
  for (const runbook of new Set(pending.map((write) => write.runbook))) {
    const its = pending.filter((write) => write.runbook === runbook);
    const read = byId.get(runbook);
    const newest = its.findLastIndex((write) => (write.kind === "start" ? Boolean(read) : Boolean(read) && shows(read.steps, write)));
    if (newest >= 0) gone.push(...its.slice(0, newest + 1));
  }
  settle(gone);
}

/** Moves step `id` one place, to the top, or after another, in `steps` as drawn: one place, so a move made elsewhere at once keeps its own. */
export async function moveStep(runbook, steps, id, where) {
  const body = moveBody(steps, id, where);
  if (!body || edits.get().busy) return;
  await write(runbook, { kind: "move", step: id, body }, `/api/runbooks/${encodeURIComponent(runbook)}/steps/${encodeURIComponent(id)}/move`);
}

// A second press this soon after the arming one is the end of a double click, not a choice.
const DOUBLE_MS = 500;

/** Remove arms on its first press and sends on a second within ARM_MS. */
export async function removeStep(runbook, id) {
  const { armed, busy } = edits.get();
  if (busy) return;
  if (!(armed?.runbook === runbook && armed.step === id)) {
    disarm();
    return change({ armed: { runbook, step: id, at: Date.now(), timer: setTimeout(() => change({ armed: null }), ARM_MS) } });
  }
  if (Date.now() - armed.at < DOUBLE_MS) return;
  disarm();
  change({ open: null });
  await write(runbook, { kind: "remove", step: id }, `/api/runbooks/${encodeURIComponent(runbook)}/steps/${encodeURIComponent(id)}/remove`);
}

// The write is drawn as soon as it is sent, and stays drawn until a read shows it, PENDING_MS pass,
// or the server refuses it.
async function write(runbook, change_, path) {
  const id = pend({ runbook, ...change_ });
  change({ busy: true, note: null });
  holdKeys();
  const { status, body } = await send(path, change_.body ?? {});
  if (status === 401) return refuse();
  if (status !== 200) settle(edits.get().pending.filter((each) => each.id === id));
  change({ busy: false, note: status === 200 ? null : { runbook, text: writeNote(status, body) } });
  holdKeys();
  refresh();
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
