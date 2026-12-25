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

/** The address `href` moved to, or null when it did not move. */
export function moved(href) {
  const { pathname, searchParams: query, hash } = new URL(href, "http://here");
  const [first, id, ...rest] = pathname.split("/").filter(Boolean);
  if (rest.length) return null;
  const view = query.get("view");
  if (first === "tasks" && !id && view === "changed") return to("/history", {}, query, ["view"], hash);
  if (first === "reports") return to("/history", id ? { report: decoded(id) } : { kind: "report" }, query, [], hash);
  if (first === "costs" && !id) return to("/history", { lens: view === "attention" ? "attention" : "costs" }, query, ["view"], hash);
  if (first === "inbox" && !id) return to("/history", { kind: "unrouted" }, query, ["view"], hash);
  return null;
}
