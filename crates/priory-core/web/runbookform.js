// The step form and the note fields of the Runbooks page: what a person types, kept on the device,
// and the writes Save step and Add note send through `runbookedits.js`.
import { onSignOut } from "./session.js";
import { addNote, addStep, edits, editStep, endSave, gateStep, holdSave, KEPT_MOST, KEPT_MS, moveStep, pickStep, refusedTo, sayPart } from "./runbookedits.js";
import { store } from "./store.js";

const KEY = "priory.runbook.form";
/** The kinds a step may be beside a pull request and a command, which Other… lists. */
export const OTHER = [["apply", "Apply"], ["migration", "Migration"], ["flag", "Flag"], ["deploy", "Deploy"], ["watch", "Watch"]];

// `drafts`: each runbook's open step form, by its address. `notes`: each runbook's unsent note.
// `returned`: each runbook's refused forms that wait behind its open one, oldest first, each
// { form, note, at }, kept as long and as many as the writes the page waits for.
const kept = () => {
  try {
    const { drafts = {}, notes = {}, form = null, returned = {} } = JSON.parse(localStorage.getItem(KEY) || "{}");
    // A form an older page kept is its runbook's draft.
    return { drafts: form?.runbook ? { [form.runbook]: form, ...drafts } : drafts, notes, returned: within(returned) };
  } catch {
    return { drafts: {}, notes: {}, returned: {} };
  }
};
function within(returned) {
  const lists = Object.entries(returned && typeof returned === "object" ? returned : {}).map(([runbook, list]) => [runbook, (Array.isArray(list) ? list : []).filter((each) => each?.form && Date.now() - (each.at ?? 0) < KEPT_MS)]);
  const newest = new Set(lists.flatMap(([, list]) => list).sort((a, b) => a.at - b.at).slice(-KEPT_MOST));
  return Object.fromEntries(lists.map(([runbook, list]) => [runbook, list.filter((each) => newest.has(each))]).filter(([, list]) => list.length));
}
export const forms = store(kept());
function change(part) {
  forms.set({ ...forms.get(), ...part });
  const { drafts, notes, returned } = forms.get();
  try {
    if (!Object.keys(drafts).length && !Object.values(notes).some(Boolean) && !Object.keys(returned).length) localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, JSON.stringify({ drafts, notes, returned }));
  } catch {}
}
const setDraft = (runbook, form) => {
  const { [runbook]: _, ...rest } = forms.get().drafts;
  change({ drafts: form ? { ...rest, [runbook]: form } : rest });
};
onSignOut(() => {
  try {
    localStorage.removeItem(KEY);
  } catch {}
  forms.set({ drafts: {}, notes: {}, returned: {} });
});

/** Runbook `runbook`'s open step form, or null. */
export const formOf = (runbook) => forms.get().drafts[runbook] ?? null;

/** `github:owner/name#12` from a link, `owner/name#12` or the key itself, or null. */
export function pullKey(text) {
  const found = String(text).trim().match(/^(?:github:|https?:\/\/github\.com\/)?([\w.-]+)\/([\w.-]+)(?:#|\/pull\/)(\d+)\/?$/);
  return found && ![found[1], found[2]].some((part) => part === "." || part === "..") ? `github:${found[1]}/${found[2]}#${found[3]}` : null;
}

/** The place a step at `index` of `steps` holds: "top", or the id of the step it follows. */
const placeOf = (steps, index) => (index > 0 ? steps[index - 1].id : "top");

/** The step that would follow step `id` put at `place` in `steps`: the one the box "Step N waits on this step" gates. */
export function nextAt(steps, id, place) {
  const rest = steps.filter((step) => step.id !== id);
  if (place === "end") return null;
  const to = place === "top" ? 0 : rest.findIndex((step) => step.id === place) + 1;
  return to > 0 || place === "top" ? rest[to] ?? null : null;
}

/** Whether step `gated` of `steps` already waits on step `step`. */
const gatedOn = (steps, gated, step) => Boolean(step && steps.find((each) => each.id === gated)?.gates?.some((gate) => gate.after === step));

/**
 * The box "Step N waits on this step" of `form` over `steps`: the step it names, and whether it is
 * ticked. A place or a neighbour that changed names another step, whose box starts as the list has it.
 */
export function boxOf(form, steps) {
  const gated = nextAt(steps, form.step, form.place)?.id ?? null;
  return gated === form.gated ? { gated, waits: form.waits } : { gated, waits: gatedOn(steps, gated, form.step) };
}

const FIELDS = ["kind", "title", "pull_request", "command", "environment", "place", "waits"];
/** Whether the person changed `form` since it opened. */
export const touched = (form) => FIELDS.some((name) => (form.was ? form[name] !== form.was[name] : name === "place" || name === "kind" ? false : Boolean(form[name])));

/**
 * Opens the form of runbook `runbook` to add a step at `place`, "end", "top" or the id it follows,
 * or to edit `step`, in the order `steps` drawn. A form of that runbook the person typed in stays:
 * it returns false.
 */
export function openForm(runbook, steps, step = null, place = "end") {
  const open = formOf(runbook);
  if (open && touched(open)) return false;
  if (!step) {
    const gated = nextAt(steps, null, place)?.id ?? null;
    setDraft(runbook, { runbook, step: null, kind: "pull_request", title: "", pull_request: "", command: "", environment: "", place, gated, waits: false, was: null, error: null });
    return true;
  }
  const index = steps.findIndex((each) => each.id === step.id);
  const fields = { kind: step.operation ?? "command", title: step.title ?? "", pull_request: String(step.pull_request ?? "").replace(/^github:/, ""), command: step.command ?? "", environment: step.environment ?? "" };
  const at = placeOf(steps, index);
  const gated = steps[index + 1]?.id ?? null;
  const waits = gatedOn(steps, gated, step.id);
  setDraft(runbook, { runbook, step: step.id, ...fields, place: at, gated, waits, was: { ...fields, place: at, waits }, error: null });
  return true;
}

/** Opens step `step`'s panel from its row: a form left as it opened closes, and one the person typed in stays, with the focus. */
export function openStep(runbook, step) {
  const open = formOf(runbook);
  if (open && touched(open)) return false;
  if (open) closeForm(runbook);
  pickStep(runbook, step);
  return true;
}

export const typeForm = (runbook, part) => setDraft(runbook, { ...formOf(runbook), ...part, error: null });

/** Closes runbook `runbook`'s form: the oldest form that came back behind it opens in its place, and says its note again. */
export function closeForm(runbook) {
  setDraft(runbook, null);
  openNext(runbook, true);
}
function openNext(runbook, press = false) {
  const next = showNext(runbook);
  if (next?.note) sayPart(runbook, next.note, press);
}

function showNext(runbook) {
  if (formOf(runbook)) return null;
  const { [runbook]: [next, ...rest] = [], ...others } = forms.get().returned;
  if (!next) return null;
  change({ returned: rest.length ? { ...others, [runbook]: rest } : others });
  setDraft(runbook, next.form);
  return next;
}

/** Why the form cannot be saved, or null. */
export function formError(form) {
  if (form.kind === "pull_request") return pullKey(form.pull_request) ? null : "Name a pull request as owner/name#12, or paste its link.";
  return form.title.trim() ? null : "Give the step a title.";
}

/** The fields of `form` a write sends: all of them for an add, and for an edit those the person changed. */
function fieldsOf(form) {
  const pull = form.kind === "pull_request";
  const fields = { kind: form.kind, title: form.title.trim(), pull_request: pull ? pullKey(form.pull_request) : undefined, command: pull ? undefined : form.command.trim(), environment: pull ? undefined : form.environment.trim() };
  if (!form.was) return Object.fromEntries(Object.entries(fields).filter(([, value]) => value));
  const was = { ...form.was, pull_request: form.was.pull_request && pullKey(form.was.pull_request) };
  // A pull request step may show its pull request's title, which it does not hold: one that stops
  // naming a pull request sends the title it shows, which it needs.
  const titled = was.kind === "pull_request" && !pull;
  return Object.fromEntries(Object.entries(fields).filter(([name, value]) => value !== undefined && (value !== String(was[name] ?? "").trim() || (name === "title" && titled))));
}

const unsentWords = (move, gate) => (move && gate ? "Its move and its gate were not sent." : move ? "Its move was not sent." : gate ? "Its gate was not sent." : null);

/**
 * Sends the form over `steps` as drawn: an add or an edit, then its move and the gate its box
 * names. The form closes at once, and comes back with its words if the first write is refused. An
 * add's gate goes once the add has folded, since the server knows the new step only then. The save
 * holds the page's writes from its first to its last, so no other write gets in between.
 */
export async function saveForm(runbook, steps) {
  const form = formOf(runbook);
  if (!form) return;
  const error = formError(form);
  if (error) return setDraft(runbook, { ...form, error });
  const save = holdSave();
  if (!save) return setDraft(runbook, { ...form, error: "Another change is still being sent. Save step again in a moment." });
  setDraft(runbook, null);
  try {
    await sendForm(runbook, steps, form, save);
  } finally {
    endSave(save);
    // The next form opens once the save's writes end, so their press does not clear its note.
    openNext(runbook);
  }
}

async function sendForm(runbook, steps, form, save) {
  const fields = fieldsOf(form);
  const { gated, waits } = boxOf(form, steps);
  const had = gatedOn(steps, gated, form.step);
  const gate = gated && waits !== had ? { step: gated, remove: !waits } : null;
  if (!form.step) {
    const place = form.place === "top" ? { top: true } : form.place === "end" ? {} : { after: form.place };
    await addStep(runbook, { ...fields, ...place }, form, gate ? [{ kind: "gate", ...gate }] : [], unsentWords(false, gate), save);
    return;
  }
  const id = form.step;
  const move = form.place !== form.was.place;
  if (Object.keys(fields).length && (await editStep(runbook, id, fields, form, unsentWords(move, gate), save)).status !== 200) return;
  // Only a move that answered 200 lets the gate go: a dropped connection answers 0.
  const moved = move ? await moveStep(runbook, steps, id, form.place, unsentWords(false, gate), save) : null;
  if (moved && moved.status !== 200) return;
  if (gate) await gateStep(runbook, gate.step, id, gate.remove, save);
}

export const typeNote = (runbook, text) => change({ notes: { ...forms.get().notes, [runbook]: text } });

/** Sends runbook `runbook`'s note field, which empties at once and gets its words back if refused. */
export async function sendNote(runbook) {
  const text = (forms.get().notes[runbook] ?? "").trim();
  if (!text || edits.get().busy) return;
  typeNote(runbook, "");
  await addNote(runbook, text);
}

// A refused add or edit, or one Priory never confirmed, reopens its form, or waits behind the open
// one. Such a note fills its field, unless the person typed another since.
refusedTo((write, note) => {
  if (write.kind === "note") {
    if (forms.get().notes[write.runbook]) return "kept";
    typeNote(write.runbook, write.draft);
    return "field";
  }
  if (!["add", "edit"].includes(write.kind)) return null;
  const { returned } = forms.get();
  const entry = { form: { ...write.draft, error: null }, note, at: Date.now() };
  change({ returned: within({ ...returned, [write.runbook]: [...(returned[write.runbook] ?? []), entry] }) });
  const shown = showNext(write.runbook);
  if (shown && shown !== entry && shown.note) sayPart(write.runbook, shown.note);
  return shown === entry ? "form" : "queued";
});

// A page that closed with a form waiting and none open shows it.
for (const runbook of Object.keys(forms.get().returned)) showNext(runbook);
