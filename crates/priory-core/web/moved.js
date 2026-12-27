// Where a retired address lands now (docs/design/whose-turn.md, Old addresses). The rest of its query
// and its hash come along.
import { ownerOf } from "./journals.js";
import { decoded } from "./pages.js";

const to = (path, set, query, drop, hash) => {
  const next = new URLSearchParams(query);
  for (const name of drop) next.delete(name);
  for (const [name, value] of Object.entries(set)) next.set(name, value);
  const text = next.toString();
  return `${path}${text ? `?${text}` : ""}${hash}`;
};

/** Where each retired list of the Desk, or view of the Asks list, lands: a Desk filter, or History's filter of asks. */
const DECK_LISTS = { open: ["/", "all"], yours: ["/", "all"], snoozed: ["/", "later"], answered: ["/history", "answered"], all: ["/history", "asks"], asks: ["/history", "asks"] };
const deckList = (name, query, drop, hash) => {
  const [path, value] = DECK_LISTS[name] ?? DECK_LISTS.open;
  return to(path, path === "/" ? { list: value } : { kind: value }, query, path === "/" ? drop : [...drop, "list"], hash);
};

// The factory menu took these pages: More, Flows, Memories and Settings.
const MENU = { more: "/menu", workflow: "/menu/workflows", memories: "/menu/memories" };
// The Desk's views and the retired lists' views, by the Work group that took each.
const DESK = { needs: "", running: "agents", queue: "room", asleep: "world", all: null };
const TASKS = { running: "agents", blocked: "you" };
const QUEUE = { running: "agents", held: "world" };

/**
 * The address `href` moved to, or null when it did not move. A journal's moves only once `owners`,
 * what the abbots own, are read: under its abbot, else under the menu.
 */
export function moved(href, owners = null) {
  const { pathname, searchParams: query, hash } = new URL(href, "http://here");
  const [first, id, ...rest] = pathname.split("/").filter(Boolean);
  if (first === "journals" && !id) return to("/menu/journals", {}, query, [], hash);
  if (first === "journals" && owners && rest.length < 2 && (!rest.length || rest[0] === "documents")) {
    const trigger = decoded(id);
    const owner = ownerOf(trigger, owners);
    const part = rest.length ? "/documents" : "";
    if (!owner) return to(`/menu/journals/${encodeURIComponent(trigger)}${part}`, {}, query, [], hash);
    const at = hash.startsWith("#entry-") ? hash : part ? "#documents" : "#journal";
    return to(`/abbots/${encodeURIComponent(owner)}`, trigger === `abbot-${owner}` ? {} : { journal: trigger }, query, [], at);
  }
  if (rest.length) return null;
  if (Object.hasOwn(MENU, first ?? "") && !id) return to(MENU[first], {}, query, [], hash);
  // Settings drew Appearance for any screen it did not know, so its old links still land there.
  if (first === "settings") return to(`/menu/${id === "notifications" ? "notifications" : "appearance"}`, {}, query, [], hash);
  const view = query.get("view");
  const work = (group) => to("/work", group ? { group } : {}, query, ["view"], hash);
  const list = query.get("list");
  if ((!first || first === "index.html") && list && Object.hasOwn(DECK_LISTS, list) && list !== "open" && list !== "all") return deckList(list, query, [], hash);
  if ((!first || first === "index.html") && DESK[view] !== undefined) return DESK[view] === "" ? to("/", {}, query, ["view"], hash) : work(DESK[view]);
  if (first === "tasks" && !id) return view === "changed" ? to("/history", {}, query, ["view"], hash) : view === "ended" ? to("/history", { kind: "ended" }, query, ["view"], hash) : work(TASKS[view]);
  if (first === "queue" && !id) return view === "ended" ? to("/history", { kind: "ended" }, query, ["view"], hash) : work(QUEUE[view] ?? "room");
  if ((first === "runs" || first === "terminal") && !id) return work("agents");
  if (first === "runbooks") return id ? to(`/work/runbooks/${id}`, {}, query, [], hash) : work("runbooks");
  // The deck took the Asks list's open and snoozed asks, and History its answered and all.
  if (first === "asks" && !id) return deckList(view ?? "open", query, ["view"], hash);
  if (first === "reports") return to("/history", id ? { report: decoded(id) } : { kind: "report" }, query, [], hash);
  if (first === "costs" && !id) return to("/history", { lens: view === "attention" ? "attention" : "costs" }, query, ["view"], hash);
  if (first === "inbox" && !id) return to("/history", { kind: "unrouted" }, query, ["view"], hash);
  return null;
}
