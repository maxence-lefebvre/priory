// Words typed into a box and not sent yet, kept in this browser so a reload keeps them: one entry
// per box, named by its ask or its abbot. An empty box keeps nothing, and a sent one drops its entry.

const keyOf = (name) => `priory.drafts.${name}`;
// The most boxes kept: an ask answered elsewhere keeps its words to copy, so the oldest go first.
const MOST = 50;

/** The drafts kept under `name`, as a Map of id to words. */
export function keptDrafts(name) {
  try {
    const entries = JSON.parse(localStorage.getItem(keyOf(name)) || "[]");
    return new Map(Array.isArray(entries) ? entries.filter((entry) => Array.isArray(entry) && typeof entry[1] === "string") : []);
  } catch {
    localStorage.removeItem(keyOf(name));
    return new Map();
  }
}

/** Keeps the Map that `drafts` reads from `store`'s value under `name`, on each change of it. */
export function keepDrafts(name, store, drafts) {
  let last = drafts(store.get());
  return store.subscribe(() => {
    const now = drafts(store.get());
    if (now === last) return;
    last = now;
    const typed = [...now].filter(([, text]) => text.trim()).slice(-MOST);
    if (typed.length) localStorage.setItem(keyOf(name), JSON.stringify(typed));
    else localStorage.removeItem(keyOf(name));
  });
}
