// The keys of the Runbooks page (docs/design/standalone-runbooks.md, Each action on a phone and with
// the keys): a cursor over the steps drawn, and the actions on the step under it. Done, Close and
// Remove arm on a first press, as their buttons do.
import { closeRunbook, doneStep, edits, moveStep, toggleMenu } from "./runbookedits.js";
import { formOf, openForm, openStep } from "./runbookform.js";
import { rowId } from "./runbooks.js";
import { go } from "./router.js";
import { store } from "./store.js";

/** The step under the cursor of each runbook, by the runbook's id: its own id, or `#N` for a stack step's place. */
export const cursor = store({});
export const cursorOf = (step) => step.id ?? `#${step.position}`;

// What the page draws: `tabs` the runbooks' ids, and for the runbook shown, its id `at`, `title`,
// `batch`, its steps in order and the `steps` the filter keeps, and `compact` on a phone.
let page = null;
/** The page tells the keys the part of what it draws that changed, and null once it leaves. */
export const showRunbook = (part) => {
  page = part && { ...page, ...part };
};

const later = (then) => requestAnimationFrame(then);
const focus = (id) => later(() => document.getElementById(id)?.focus({ preventScroll: true }));

function under() {
  const { at, steps } = page;
  const { side } = edits.get();
  const key = cursor.get()[at] ?? (side?.runbook === at ? side.step : null);
  return steps.find((step) => cursorOf(step) === key) ?? null;
}

function moveCursor(by) {
  const { at, steps } = page;
  if (!steps.length) return;
  const index = steps.indexOf(under());
  const next = steps[Math.min(steps.length - 1, Math.max(0, index < 0 ? 0 : index + by))];
  cursor.set({ ...cursor.get(), [at]: cursorOf(next) });
  later(() => document.querySelector(".rbstep.cursor")?.scrollIntoView({ block: "nearest" }));
}

function tab(by) {
  const { tabs, at } = page;
  const next = tabs[tabs.indexOf(at) + by];
  if (next) go(`/work/runbooks/${next}`);
}

const ONCE = new Set(["x", "D", "J", "K", "a", "e", "m", "Enter"]);
const doable = (step) => step.kind === "operational" && !["done", "merged", "closed"].includes(step.status);

/** Acts on a key of the Runbooks page; true: it acted. */
export function runbooksKey(event) {
  if (!page) return false;
  const { at, order, compact } = page;
  const { key } = event;
  if (key === "[" || key === "]") {
    tab(key === "]" ? 1 : -1);
    return true;
  }
  if (!at) return false;
  // A held key repeats after 250 to 500 ms, past the 300 ms after which a second press sends.
  if (event.repeat && ONCE.has(key)) return true;
  if (key === "j" || key === "k") {
    moveCursor(key === "j" ? 1 : -1);
    return true;
  }
  if (key === "D") {
    if (!page.batch) closeRunbook(at, page.title, go);
    return true;
  }
  const step = under();
  const busy = edits.get().busy;
  if (key === "a") {
    if (!busy) openForm(at, order, null, step?.id ?? "end");
    return true;
  }
  if (!step?.id) return false;
  if (key === "J" || key === "K") {
    if (!busy) moveStep(at, order, step.id, key === "J" ? "down" : "up");
  } else if (key === "e") {
    if (!busy && step.kind !== "stack") openForm(at, order, step);
  } else if (key === "m") {
    toggleMenu(at, step.id);
    if (edits.get().open) focus(rowId(at, step.id, step.kind === "stack" ? "after" : "edit"));
  } else if (key === "x") {
    if (!doable(step)) return true;
    // On a wide screen Done is drawn in the step's panel, so the panel shows the press it arms.
    // A form that came back may open as the panel's form closes, and hide Done.
    if (!compact && edits.get().side?.step !== step.id && !openStep(at, step.id)) return true;
    if (!compact && formOf(at)) return true;
    doneStep(at, step.id);
  } else if (key === "Enter") {
    if (document.activeElement && document.activeElement !== document.body) return false;
    if (openStep(at, step.id) && !compact && !formOf(at)) focus(rowId(at, step.id, "done"));
  } else return false;
  return true;
}
