// Where a retired address lands now (docs/design/whose-turn.md, Old addresses). The rest of its query
// and its hash come along.
import { decoded } from "./pages.js";

const to = (path, set, query, drop, hash) => {
  const next = new URLSearchParams(query);
  for (const name of drop) next.delete(name);
  for (const [name, value] of Object.entries(set)) next.set(name, value);
  const text = next.toString();
  return `${path}${text ? `?${text}` : ""}${hash}`;
};

// The Desk's views and the retired lists' views, by the Work group that took each.
const DESK = { needs: "", running: "agents", queue: "room", asleep: "world", all: null };
const TASKS = { running: "agents", blocked: "you" };
const QUEUE = { running: "agents", held: "world" };

/** The address `href` moved to, or null when it did not move. */
export function moved(href) {
  const { pathname, searchParams: query, hash } = new URL(href, "http://here");
  const [first, id, ...rest] = pathname.split("/").filter(Boolean);
  if (rest.length) return null;
  const view = query.get("view");
  const work = (group) => to("/work", group ? { group } : {}, query, ["view"], hash);
  if ((!first || first === "index.html") && DESK[view] !== undefined) return DESK[view] === "" ? to("/", {}, query, ["view"], hash) : work(DESK[view]);
  if (first === "tasks" && !id) return view === "changed" ? to("/history", {}, query, ["view"], hash) : view === "ended" ? to("/history", { kind: "ended" }, query, ["view"], hash) : work(TASKS[view]);
  if (first === "queue" && !id) return view === "ended" ? to("/history", { kind: "ended" }, query, ["view"], hash) : work(QUEUE[view] ?? "room");
  if ((first === "runs" || first === "terminal") && !id) return work("agents");
  if (first === "runbooks") return id ? to(`/work/runbooks/${id}`, {}, query, [], hash) : work("runbooks");
  if (first === "reports") return to("/history", id ? { report: decoded(id) } : { kind: "report" }, query, [], hash);
  if (first === "costs" && !id) return to("/history", { lens: view === "attention" ? "attention" : "costs" }, query, ["view"], hash);
  if (first === "inbox" && !id) return to("/history", { kind: "unrouted" }, query, ["view"], hash);
  return null;
}
