// The files of a diff as a tree by folder: folders first, then files, each by name. A folder that
// holds only one folder joins it in one row, as `worker/src`.

// Numbers in names sort by value, so step_2 comes before step_10.
const NAMES = new Intl.Collator("en", { numeric: true });
const byName = (a, b) => NAMES.compare(a.name, b.name) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

/**
 * The tree of `files`, each a file of `GET /api/tasks/{id}/files`. Each file row keeps its place in
 * `files` as its key: two names that are not UTF-8 can read as one path, and a folder can have the
 * path of a deleted file.
 */
export function treeOf(files) {
  const root = { name: "", path: "", folders: [], files: [] };
  for (const [at, file] of files.entries()) {
    const parts = file.path.split("/");
    let folder = root;
    for (const name of parts.slice(0, -1)) {
      const path = folder.path ? `${folder.path}/${name}` : name;
      let next = folder.folders.find((one) => one.name === name);
      if (!next) folder.folders.push((next = { name, path, folders: [], files: [] }));
      folder = next;
    }
    folder.files.push({ name: parts.at(-1), path: file.path, file, key: `file:${at}` });
  }
  return sorted(root, true);
}

function sorted(folder, root = false) {
  let joined = folder;
  while (!root && joined.files.length === 0 && joined.folders.length === 1) {
    const [only] = joined.folders;
    joined = { ...only, name: `${joined.name}/${only.name}` };
  }
  const folders = joined.folders.map((one) => sorted(one)).sort(byName);
  const files = [...joined.files].sort(byName);
  const all = [...folders.flatMap((one) => one.all), ...files.map((one) => one.file)];
  return { ...joined, folders, files, all };
}

/** The paths of the files in the tree's order, which next and previous follow. */
export const orderOf = (tree) => tree.all.map((file) => file.path);

/** The files themselves in the tree's order, each once, even when two read as one path. */
export const filesOf = (tree) => tree.all;

/** Each file's key in `tree`, by the file: `file:3` for the fourth file the server listed. */
export const keysOf = (tree) => {
  const keys = new Map();
  const walk = (folder) => {
    for (const child of folder.folders) walk(child);
    for (const leaf of folder.files) keys.set(leaf.file, leaf.key);
  };
  walk(tree);
  return keys;
};

/** A folder's files, its added and deleted lines, how many of them `viewed(file)` counts, and the drafts on them by path. */
export function countOf(folder, viewed, drafts = new Map()) {
  let added = 0;
  let deleted = 0;
  let seen = 0;
  let drafted = 0;
  for (const path of new Set(folder.all.map((file) => file.path))) drafted += drafts.get(path) ?? 0;
  for (const file of folder.all) {
    added += file.added ?? 0;
    deleted += file.deleted ?? 0;
    if (viewed(file)) seen += 1;
  }
  return { files: folder.all.length, added, deleted, viewed: seen, drafts: drafted };
}

const matches = (path, filter) => path.toLowerCase().includes(filter);

/**
 * The rows on screen, in order: `{ kind, key, path, name, depth, node }`. A folder in `folded` hides its
 * rows; with a `filter`, only the files whose path holds it show, with their folders open. With
 * `only`, a set of files, the other files and the folders that hold none of them are left out.
 */
export function rowsOf(tree, { folded = new Set(), filter = "", only = null } = {}) {
  const wanted = filter.trim().toLowerCase();
  const rows = [];
  const walk = (folder, depth) => {
    for (const child of folder.folders) {
      if (wanted && !child.all.some((file) => matches(file.path, wanted))) continue;
      if (only && !child.all.some((file) => only.has(file))) continue;
      rows.push({ kind: "folder", key: `folder:${child.path}`, path: child.path, name: child.name, depth, node: child, parent: folder.path });
      if (wanted || !folded.has(child.path)) walk(child, depth + 1);
    }
    for (const leaf of folder.files) {
      if (wanted && !matches(leaf.path, wanted)) continue;
      if (only && !only.has(leaf.file)) continue;
      rows.push({ kind: "file", key: leaf.key, path: leaf.path, name: leaf.name, depth, node: leaf.file, parent: folder.path });
    }
  };
  walk(tree, 0);
  return rows;
}

/** Every folder's path, for Fold all. */
export const foldersOf = (tree) => tree.folders.flatMap((folder) => [folder.path, ...foldersOf(folder)]);

/**
 * What a key does on row `at` of `rows`, as a tree view does: `{ at }` moves, `{ fold }` and
 * `{ unfold }` name a folder, `{ open }` holds a file, and `{ foldAll }` folds every folder. Null: not its key.
 */
export function keyed(rows, at, { key, shiftKey = false }, folded) {
  const row = rows[at];
  if (!row) return null;
  const open = row.kind === "folder" && !folded.has(row.path);
  switch (key) {
    case "ArrowDown": return { at: Math.min(at + 1, rows.length - 1) };
    case "ArrowUp": return { at: Math.max(at - 1, 0) };
    case "Home": return { at: 0 };
    case "End": return { at: rows.length - 1 };
    case "ArrowRight":
      if (row.kind !== "folder") return { at };
      return open ? { at: Math.min(at + 1, rows.length - 1) } : { unfold: row.path };
    case "ArrowLeft": {
      if (shiftKey) return { foldAll: true };
      if (open) return { fold: row.path };
      const parent = rows.findIndex((one) => one.kind === "folder" && one.path === row.parent);
      return { at: parent < 0 ? at : parent };
    }
    case "Enter":
      return row.kind === "file" ? { open: row.node } : open ? { fold: row.path } : { unfold: row.path };
    default: return null;
  }
}
