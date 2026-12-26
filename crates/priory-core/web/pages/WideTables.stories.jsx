import { keyOf } from "../queries.js";
import { AsksList } from "./Asks.jsx";
import { DeskList } from "./Desk.jsx";

// The wide tables of the Desk and the Asks list, with long keys and steps beside rows that already fit
// (DESIGN.md, Task row and run row): each key and step wraps by whole parts, and a short row keeps its look.
const since = new Date(Date.now() - 7 * 60_000).toISOString();
const SCHEDULE = "schedule:mutation-cleanup@2026-12-25T01:00:00Z";
const ask = (id, fields) => ({ id, task: id, state: "open", revision: 1, since, options: ["approve", "revise"], recommendation: "approve", ...fields });
const ASKS = [
  ask(60, { key: SCHEDULE, step: "approve-implementation", question: "Approve the cleanup plan?" }),
  ask(62, { key: "cli:check-replaced-head", step: "approve-plan", question: "Keep the task running when the head moved?" }),
  ask(11, { key: "github:acme/shop#190", step: "review", question: "Merge the currency column?" }),
  ask(239, { key: "ENG-239", step: "implement", question: "Export invoices as CSV or as XLSX?", options: ["CSV", "XLSX"], recommendation: "CSV" }),
];
const DESK = {
  revision: 1,
  counts: {},
  items: [
    ...ASKS.map((each) => ({ kind: "ask", id: each.id, task: each.task, key: each.key, step: each.step, what: each.question, since })),
    { kind: "blocked", id: 61, task: 61, key: "schedule:bonjour@2026-12-25T06:00:00Z", step: "check-the-dev-deploy", what: "The dev deploy has been red since 09:10", since },
    { kind: "report", id: 9, task: 92, key: "schedule:weekly-retro@2026-12-25T15:00:00Z", step: "summarize-the-week", what: "notify: The weekly retro is filed", since },
  ],
};
const seed = (cache) => {
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), DESK);
  cache.setQueryData(keyOf("asks"), { asks: ASKS, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("tasks"), { tasks: [], older: 0 });
};
const place = (href, here) => ({ size: "wide", href, at: { here, ask: null }, trail: { list: here, listUrl: href }, entry: {} });
const PARTS = { desk: DeskList, asks: AsksList };

export default {
  title: "WideTables",
  render: ({ width, page }) => {
    const List = PARTS[page];
    return <div style={{ width, height: 900, display: "grid" }}><List /></div>;
  },
  parameters: { layout: "fullscreen", seed },
};

/** The Desk's list beside an open ask at 1280 px: its step goes under its key, and Answer under the question. */
export const DeskBesideAnAsk = { args: { width: 568, page: "desk" }, parameters: { place: place("/", "desk") } };

/** The Desk alone: every column shows, and a long key and step wrap by whole parts. */
export const Desk1280 = { args: { width: 1200, page: "desk" }, parameters: { place: place("/", "desk") } };

export const Asks1280 = { args: { width: 1200, page: "asks" }, parameters: { place: place("/asks", "asks") } };
