// The step form and the note fields of the Runbooks page: what a person types, kept on the device,
// and the writes Save step and Add note send through `runbookedits.js`.
import { onSignOut } from "./session.js";
import { addNote, addStep, edits, editStep, gateStep, moveStep, pickStep, refusedTo } from "./runbookedits.js";
import { store } from "./store.js";

const KEY = "priory.runbook.form";
/** The kinds a step may be beside a pull request and a command, which Other… lists. */
export const OTHER = [["apply", "Apply"], ["migration", "Migration"], ["flag", "Flag"], ["deploy", "Deploy"], ["watch", "Watch"]];

// `form`: the open step form, or null. `notes`: each runbook's unsent note, by its address.
const kept = () => {
  try {
    const { form = null, notes = {} } = JSON.parse(localStorage.getItem(KEY) || "{}");
    return { form, notes };
  } catch {
    return { form: null, notes: {} };
  }
};
export const forms = store(kept());
function change(part) {
  forms.set({ ...forms.get(), ...part });
  const { form, notes } = forms.get();
  try {
    if (!form && !Object.values(notes).some(Boolean)) localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, JSON.stringify({ form, notes }));
  } catch {}
}
onSignOut(() => {
  try {
    localStorage.removeItem(KEY);
  } catch {}
  forms.set({ form: null, notes: {} });
});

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

/** Opens the form to add a step at `place`, "end", "top" or the id it follows, or to edit `step`, in the order `steps` drawn. */
export function openForm(runbook, steps, step = null, place = "end") {
  if (!step) return change({ form: { runbook, step: null, kind: "pull_request", title: "", pull_request: "", command: "", environment: "", place, waits: false, was: null, error: null } });
  const index = steps.findIndex((each) => each.id === step.id);
  const fields = { kind: step.operation ?? "command", title: step.title ?? "", pull_request: String(step.pull_request ?? "").replace(/^github:/, ""), command: step.command ?? "", environment: step.environment ?? "" };
  const next = steps[index + 1];
  const waits = Boolean(next?.gates?.some((gate) => gate.after === step.id));
  const at = placeOf(steps, index);
  change({ form: { runbook, step: step.id, ...fields, place: at, waits, was: { ...fields, place: at, waits }, error: null } });
}

const FIELDS = ["kind", "title", "pull_request", "command", "environment", "place", "waits"];
/** Whether the person changed `form` since it opened. */
export const touched = (form) => FIELDS.some((name) => (form.was ? form[name] !== form.was[name] : name === "place" || name === "kind" ? false : Boolean(form[name])));

/** Opens step `step`'s panel from its row: a form left as it opened closes, and one the person typed in stays, with the focus. */
export function openStep(runbook, step) {
  const { form } = forms.get();
  if (form?.runbook === runbook && touched(form)) return false;
  if (form?.runbook === runbook) change({ form: null });
  pickStep(runbook, step);
  return true;
}

export const typeForm = (part) => change({ form: { ...forms.get().form, ...part, error: null } });
export const closeForm = () => change({ form: null });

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
  // A pull request step keeps no command, and its title may be the pull request's.
  return Object.fromEntries(Object.entries(fields).filter(([name, value]) => value !== undefined && value !== String(was[name] ?? "").trim() && !(name === "title" && !value && pull)));
}

/**
 * Sends the form over `steps` as drawn: an add or an edit, then its move and its gate. The form
 * closes at once, and comes back with its words if the first write is refused.
 */
export async function saveForm(steps) {
  const { form } = forms.get();
  if (!form || edits.get().busy) return;
  const error = formError(form);
  if (error) return change({ form: { ...form, error } });
  change({ form: null });
  const { runbook } = form;
  const fields = fieldsOf(form);
  let id = form.step;
  if (!id) {
    const place = form.place === "top" ? { top: true } : form.place === "end" ? {} : { after: form.place };
    id = await addStep(runbook, { ...fields, ...place }, form);
    if (!id) return;
  } else {
    if (Object.keys(fields).length && (await editStep(runbook, id, fields, form)).status !== 200) return;
    if (form.place !== form.was.place) await moveStep(runbook, steps, id, form.place);
  }
  const next = nextAt(steps, form.step, form.place);
  const had = form.was && form.place === form.was.place ? form.was.waits : false;
  if (next && form.waits !== had) await gateStep(runbook, next.id, id, !form.waits);
}

export const typeNote = (runbook, text) => change({ notes: { ...forms.get().notes, [runbook]: text } });

/** Sends runbook `runbook`'s note field, which empties at once and gets its words back if refused. */
export async function sendNote(runbook) {
  const text = (forms.get().notes[runbook] ?? "").trim();
  if (!text || edits.get().busy) return;
  typeNote(runbook, "");
  await addNote(runbook, text);
}

// A refused add or edit reopens its form, and a refused note fills its field, unless the person
// typed another since.
refusedTo((write) => {
  const { form, notes } = forms.get();
  if (["add", "edit"].includes(write.kind) && write.draft && !form) change({ form: write.draft });
  if (write.kind === "note" && write.draft && !notes[write.runbook]) typeNote(write.runbook, write.draft);
});
