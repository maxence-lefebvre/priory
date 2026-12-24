// A person's writes to a runbook from the Runbooks page: the New runbook form with its preview, and
// each row's menu (docs/design/standalone-runbooks.md, Editing in the view).
import { ARM_MS } from "./asks.js";
import { refresh } from "./data.js";
import { plural } from "./desk.js";
import { onSignOut, post, refuse } from "./session.js";
import { store } from "./store.js";

// `draft`: the New form's fields, which outlive the page. `preview`: what the server read of the
// list, { steps } or { error }, for `previewed`, the list it read. `newing`: the form is open over a
// runbook. `open`: the row whose menu is open, and `armed` its Remove after the first tap, each
// { runbook, step }. `busy`: a write is in flight. `note`: what the last write said.
const EMPTY = () => ({ draft: { title: "", lines: "", repo: "" }, preview: null, previewed: null, newing: false, open: null, armed: null, busy: false, note: null });
export const edits = store(EMPTY());
const change = (part) => edits.set({ ...edits.get(), ...part });
onSignOut(() => {
  disarm();
  edits.set(EMPTY());
});

/** The body `POST /api/runbooks` takes for `draft`. */
export const newBody = (draft) => ({ title: draft.title.trim(), lines: draft.lines.split("\n"), ...(draft.repo.trim() && { repo: draft.repo.trim() }) });

/** The line over the preview: "6 steps: 5 pull requests and 1 command." */
export function previewWords(steps) {
  const pulls = steps.filter((step) => step.kind === "pull_request").length;
  const commands = steps.filter((step) => step.kind === "command" && step.command).length;
  const others = steps.length - pulls - commands;
  const parts = [pulls && plural(pulls, "pull request"), commands && plural(commands, "command"), others && plural(others, "other step")].filter(Boolean);
  const words = parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}` : parts[0];
  return `${plural(steps.length, "step")}: ${words}.`;
}

/** Whether Start runbook sends: a title, and a preview of this very list that read a step and refused none. */
export const startable = ({ draft, preview, previewed, busy }) => !busy && Boolean(draft.title.trim()) && previewed === draft.lines && preview?.steps?.length > 0;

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
/** Keeps a change to the New form, and reads the list's preview once typing pauses. */
export function typeDraft(part) {
  const draft = { ...edits.get().draft, ...part };
  change({ draft });
  if (!("lines" in part) && !("repo" in part)) return;
  clearTimeout(timer);
  asked += 1;
  if (!draft.lines.trim()) return change({ preview: { steps: [] }, previewed: draft.lines });
  timer = setTimeout(() => readPreview(draft), 300);
}

async function readPreview(draft) {
  const at = asked;
  const { status, body } = await send("/api/runbooks", { ...newBody(draft), title: draft.title.trim() || "Preview", preview: true });
  if (at !== asked) return;
  if (status === 401) return refuse();
  change({ preview: status === 200 ? { steps: body.steps } : { error: status === 422 ? body.error : writeNote(status, body) }, previewed: draft.lines });
}

/** Sends the New form. On a 200 the form empties and `go` opens the new runbook. */
export async function startRunbook(go) {
  const state = edits.get();
  if (!startable(state)) return;
  change({ busy: true, note: null });
  const { status, body } = await send("/api/runbooks", newBody(state.draft));
  if (status === 401) return refuse();
  if (status === 200) {
    holdKeys();
    edits.set(EMPTY());
    go(`/runbooks/${String(body.ok).replace(/^runbook:/, "")}`);
  } else change({ busy: false, note: writeNote(status, body) });
  refresh();
}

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

/** Moves step `id` one place, to the top, or after another: one place, so a move made elsewhere at once keeps its own. */
export async function moveStep(runbook, steps, id, where) {
  const body = moveBody(steps, id, where);
  if (!body || edits.get().busy) return;
  await write(`/api/runbooks/${encodeURIComponent(runbook)}/steps/${encodeURIComponent(id)}/move`, body);
}

/** Remove arms on its first tap and sends on a second within ARM_MS. */
export async function removeStep(runbook, id) {
  const { armed, busy } = edits.get();
  if (busy) return;
  if (!(armed?.runbook === runbook && armed.step === id)) {
    disarm();
    return change({ armed: { runbook, step: id, at: Date.now(), timer: setTimeout(() => change({ armed: null }), ARM_MS) } });
  }
  disarm();
  await write(`/api/runbooks/${encodeURIComponent(runbook)}/steps/${encodeURIComponent(id)}/remove`, {}, { open: null });
}

async function write(path, body, after = {}) {
  holdKeys();
  change({ busy: true, note: null });
  const { status, body: answered } = await send(path, body);
  if (status === 401) return refuse();
  change({ busy: false, ...(status === 200 ? after : {}), note: status === 200 ? null : writeNote(status, answered) });
  refresh();
}

// A control that a write takes away leaves the focus on the page's body, and a key the person typed
// meant for it would press a shortcut. Until they press or focus something, or HOLD_MS pass, the
// page's keys are held.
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
