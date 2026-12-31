// What the frame draws around a page: where an address leads, the listings it shows, the list a
// detail was opened from, and the shell that fits the screen.
import { landing } from "./desk.js";
import { PANELS, decoded } from "./pages.js";

export const pathOf = (href) => href.split(/[?#]/)[0];
export const searchOf = (href) => /\?[^#]*/.exec(href)?.[0] ?? "";
export const parts = (href) => pathOf(href).split("/").filter(Boolean);

/** A pull request's review address after `/review/`: `owner/name/number`, as the server checks it again. */
const pullOf = (path) => (/^[A-Za-z0-9][A-Za-z0-9-]*\/[A-Za-z0-9._][A-Za-z0-9._-]*\/[1-9][0-9]{0,17}$/.test(path) && !/\/\.{1,2}\//.test(path) ? path : null);

/** Another runner's task in an address, `<runner>:<key>` with the key percent-encoded. */
const remoteTask = (id) => (/^[^:/]+:[^/]+$/.test(id || "") ? id : null);

/**
 * Where `href` leads: the page, and the ask, task or batch it opens. A task here is its number,
 * another runner's its `<runner>:<key>`.
 */
export function where(href) {
  const [first, id, ...rest] = parts(href);
  const here = !first || first === "index.html" ? "desk" : first;
  const number = /^\d+$/.test(id || "") ? id : null;
  return {
    here,
    ask: here === "asks" && id ? decoded(id) : null,
    task: here === "tasks" ? (number ? Number(number) : remoteTask(id)) : null,
    batch: here === "batches" && number ? number : null,
    // A task's review by its number, or a pull request's that no task holds by owner/name/number.
    review: here === "review" ? (number && !rest.length ? Number(number) : pullOf([id, ...rest].join("/"))) : null,
    menu: here === "menu" ? decoded(id ?? "") : null,
    report: here === "reports" && id ? decoded(id) : null,
    // Quick run takes the Desk's whole width, with no reader beside it.
    run: here === "desk" && new URLSearchParams(searchOf(href)).get("view") === "run",
  };
}

export function leaves(node) {
  if (node.panel) return [node.panel];
  return Object.values(node).flat().flatMap(leaves);
}

// History took the Costs and Unrouted events pages, the Desk the Asks list, and Work the
// Tasks, Runs, Queue and Terminal pages: a view file that names them draws the place that took them.
const RETIRED = { inbox: "history", costs: "history", asks: "desk", tasks: "work", runs: "work", queue: "work", terminal: "work" };

/**
 * The view file's tree with each retired panel drawn by the place that took it, once in the tree, so
 * a page's ids stay one each; a node left with no panel goes too. A view file whose only such panel
 * is `inbox` opens History on Unrouted, as its Inbox page did.
 */
export function placed(node, root = node, kept = new Set()) {
  if (node.panel) {
    const unrouted = node.panel === "inbox" && !leaves(root).some((panel) => ["costs", "history"].includes(panel));
    const panel = unrouted ? { panel: "history", opens: "unrouted" } : { panel: RETIRED[node.panel] ?? node.panel };
    return kept.has(panel.panel) ? null : (kept.add(panel.panel), panel);
  }
  const [kind, children] = Object.entries(node)[0];
  const left = children.map((child) => placed(child, root, kept)).filter(Boolean);
  return left.length || node === root ? { [kind]: left } : null;
}

/** The filter a layout's History panel opens on, or null. */
const opensOf = (node) => (node.panel ? node.opens ?? null : Object.values(node).flat().map(opensOf).find(Boolean) ?? null);

/** Where the nav's item for `panel` of `layout` goes. */
export const panelHref = (panel, layout) => {
  if (panel === "desk") return "/";
  if (panel === "workflow") return "/menu/workflows";
  const opens = panel === "history" && layout ? opensOf(layout) : null;
  return opens ? `/history?kind=${opens}` : `/${panel}`;
};

/** The panels the nav offers, once each. */
export const navPanels = (layout) => [...new Set(leaves(layout))];

export const shownTab = (children, list) => children.find((child) => leaves(child).includes(list)) || children[0];

// The panels the view file's tree draws: each tabs node shows one child.
function shownPanels(node, list) {
  if (node.panel) return [node.panel];
  const [kind, children] = Object.entries(node)[0];
  return kind === "tabs" ? shownPanels(shownTab(children, list), list) : children.flatMap((child) => shownPanels(child, list));
}

const plain = (layout) => Boolean(layout.tabs?.every((child) => child.panel));

// Lists whose rows open a page of their own, so they take the whole width, with no drawer.
const OWN_PAGE = ["work"];
// Pages with neither a list nor a drawer.
const UTILITY = ["history", "reports", "menu", "journals", "abbots"];

/**
 * The shell around the page: the class of its grid, the navigation entry that is current, and the
 * list panels it draws.
 */
export function shellOf(at, { size, list, layout }) {
  const { here, ask, task, batch, menu, review, run } = at;
  // A review takes the screen: the top bar stays, and a smaller screen's bottom bar goes.
  if (review) return size === "wide" ? { grid: "wide no-drawer reviewing", nav: "work", panels: [] } : { grid: `${size} no-drawer`, nav: null, panels: [] };
  const detail = Boolean(task || batch);
  // Settings' Flows stays the Flows tab's, where a view file has one.
  const entry = detail ? "work" : menu === "workflows" && leaves(layout).includes("workflow") ? "workflow" : here;
  if (size === "compact") return { nav: ask ? null : entry, panels: ask || detail ? [] : [here] };
  const shown = ask ? list : here;
  const nav = detail || menu != null ? entry : shown;
  if (detail || UTILITY.includes(here) || !PANELS[shown]) return { grid: `${size} no-drawer`, nav, panels: [] };
  if (OWN_PAGE.includes(shown) || run) return { grid: `${size} no-drawer`, nav, panels: [shown] };
  if (size === "medium") return { grid: "medium", nav, panels: [shown] };
  return { grid: "wide", nav, panels: plain(layout) ? [shown] : shownPanels(layout, shown) };
}

/**
 * What fills the shell: `main` is one part or the view file's tree, and `drawer` whether a drawer
 * stands beside it. A part is { kind, name, id }: a `list` beside others, a `page` alone, a `detail`.
 */
export function partsOf({ here, ask, task, batch, review }, { grid, panels }, { size, layout }) {
  if (review) return { main: { kind: "detail", name: "review", id: review }, drawer: false };
  if (task) return { main: { kind: "detail", name: "tasks", id: task }, drawer: false };
  if (batch) return { main: { kind: "detail", name: "batches", id: batch }, drawer: false };
  if (size === "compact") return { main: ask ? { kind: "detail", name: "asks", id: ask } : { kind: "page", name: here }, drawer: false };
  if (!panels.length) return { main: { kind: "page", name: here }, drawer: false };
  const drawer = grid === size;
  const main = drawer && size === "wide" && !plain(layout) ? layout : { kind: "list", name: panels[0] };
  return { main, drawer };
}

/** The parts of a tree on screen, in order: each tabs node shows one child. */
export const partsIn = (main, list) => (main.kind ? [main] : shownPanels(main, list).map((name) => ({ kind: "list", name })));

/** The layout of the view Priory ships, crates/priory-factory/views/default.toml: the frame's until the views are read. */
export const SHIPPED_LAYOUT = placed({ tabs: ["desk", "asks", "tasks", "runs", "inbox", "queue", "reports", "workflow", "costs"].map((panel) => ({ panel })) });

/** The list a person came from, as it stood before they opened anything. */
export const START = { list: "desk", listUrl: "/", from: null };

/**
 * The trail after a visit to `href`, whose history entry holds `entry`: an ask keeps the list it was
 * opened from, so Back to it restores that list, and a detail page its back link's.
 */
export function step(trail, href, entry) {
  const { here, ask, task } = where(href);
  const key = pathOf(href) + searchOf(href);
  let next = trail;
  if (here === "desk") next = { ...next, list: here, listUrl: key };
  // An ask opened from History draws beside the list before it and goes back to History, its filter kept.
  else if (here === "history" && !ask) next = { ...next, listUrl: key };
  else if (ask && entry?.listUrl) next = { ...next, list: entry.list, listUrl: entry.listUrl };
  if (PANELS[here] && !ask && !task) next = { ...next, from: key };
  return next;
}

/**
 * The card the Desk lands on as the person arrives at `href` with no card, list or view named, else
 * null. It lands once: a redraw, a new read or a new turn never moves the card (whose-turn.md,
 * slice 8). A phone, `compact`, lands on the list and its Start button instead.
 */
export function arrive(desk, href, compact = false) {
  if (compact || where(href).here !== "desk") return null;
  const query = new URLSearchParams(searchOf(href));
  return query.has("card") || query.has("list") || query.has("view") ? null : landing(desk);
}

/** What a new history entry for `href` holds. */
export function entryOf(trail, href) {
  const { ask, task, batch } = where(href);
  if (ask) return { list: trail.list, listUrl: trail.listUrl };
  return task || batch ? { from: trail.from } : {};
}
