// What each page is called: its panel's label, its title, and where its back link goes.
import { taskLabel } from "./tasks.js";

/** Each panel's label and icon. */
export const PANELS = {
  desk: ["Desk", "desk"], work: ["Work", "tasks"], history: ["History", "history"], reports: ["Reports", "reports"], workflow: ["Workflows", "workflow"],
};


/** The parts of a path, `/` and `/index.html` being the Desk's. @param {string} url */
const parts = (url) => {
  const [first, ...rest] = url.split(/[?#]/)[0].split("/").filter(Boolean);
  return [!first || first === "index.html" ? "desk" : first, ...rest];
};

/** The panel a list URL such as `/work?view=machine` shows, else null. @param {string} url */
const panelOf = (url) => {
  const [first, id] = parts(url);
  return !id && Object.hasOwn(PANELS, first) ? first : null;
};

/**
 * A detail page's back link, `[href, label]`: the list `from` that the person left, or Work.
 * @param {string | null} from
 */
export function backTo(from) {
  const panel = from && panelOf(from);
  return panel ? [from, PANELS[panel][0]] : ["/work", "Work"];
}

/** A part of an address as text, or as it is written when it does not decode. */
export function decoded(part) {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
}

const MENU_TITLES = { workflows: "Workflows", memories: "Memory candidates", appearance: "Appearance", notifications: "Notifications" };

/**
 * The document title of the page at `path`: a task by its key, an ask by its number.
 * @param {string} path @param {{ tasks: any[] }} data
 */
export function pageTitle(path, data) {
  const all = parts(path);
  // A journal under Settings is titled as on its own page.
  const [first, id] = all[0] === "menu" && all[1] === "journals" ? all.slice(1) : all;
  const number = /^\d+$/.test(id || "");
  let name = "Page not found";
  if (first === "tasks" && number) name = taskLabel(data.tasks.find((task) => String(task.id) === id)?.key) || `Task ${id}`;
  else if (first === "tasks" && id?.includes(":")) name = taskLabel(decoded(id.slice(id.indexOf(":") + 1)));
  else if (first === "asks" && id) name = `Ask #${decoded(id)}`;
  else if (first === "batches" && number) name = data.batch && String(data.batch.id) === id ? data.batch.title || taskLabel(data.batch.key) : `Batch ${id}`;
  else if (first === "review" && all.length === 4 && /^\d+$/.test(all[3])) name = `Review of ${decoded(all[1])}/${decoded(all[2])}#${all[3]}`;
  else if (first === "review" && number) name = `Review of ${taskLabel(data.tasks.find((task) => String(task.id) === id)?.key) || `task ${id}`}`;
  else if (first === "menu") name = Object.hasOwn(MENU_TITLES, id ?? "") ? MENU_TITLES[id] : id ? "Page not found" : "Settings";
  else if (first === "work" && id === "runbooks") name = "Runbooks";
  else if (first === "abbots" && id) name = data.abbots?.find((abbot) => abbot.id === decoded(id))?.name ?? decoded(id);
  else if (first === "reports" && id) name = "Report";
  else if (first === "journals") name = id ? `Journal of ${decoded(id)}` : "Journals";
  else if (Object.hasOwn(PANELS, first)) name = PANELS[first][0];
  return `${name} · Priory`;
}

/**
 * Whether a task page may record the person's visit: the tab is shown, and a read of the task
 * landed at or after `since`, when the page opened or the tab was last shown. A read from the cache
 * alone may be older than what the person is about to see.
 * @param {number} since @param {number} updated the read's dataUpdatedAt @param {boolean} visible
 */
export const visitDue = (since, updated, visible) => visible && updated >= since;

/** When a task page opened on task `id` or its tab was last shown: now, or never while hidden. */
export const visitSince = (id, visible) => (id != null && visible ? Date.now() : Infinity);

/**
 * The read of `/api/tasks/{id}` an ask's drawer or a task page draws from. A refresh marks the kept
 * read stale: it keeps its body on screen while the task is read again, so no repaint draws the page
 * without it. Another task starts empty. `read` says whether to start a new read.
 * @param {{ id: any, body: any, stale?: boolean } | null} kept @param {any} id
 */
export function taskRead(kept, id) {
  const same = kept?.id === id ? kept : null;
  if (same && !same.stale) return { task: same, read: false };
  return { task: { id, body: same?.body ?? null, error: null, stale: false }, read: true };
}
