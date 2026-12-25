import { keyOf } from "../queries.js";
import { AsksList } from "./Asks.jsx";
import { DeskList } from "./Desk.jsx";
import { QueueList } from "./Queue.jsx";
import { RunsList } from "./Runs.jsx";

// The wide tables beside the Tasks table, with long keys and steps beside rows that already fit
// (DESIGN.md, Tasks): each key and step wraps by whole parts, and a short row keeps its look.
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
const task = (id, key, fields) => ({ id, key, state: "queued", workflow: "implement", step: "implement", lane: "ops/reports", band: "later", since, ...fields });
const QUEUE = {
  revision: 1,
  bands: ["later"],
  waiting: [
    task(60, SCHEDULE, { workflow: "mutation-cleanup", step: "mutation-cleanup", band_position: 1, title: "Mutation cleanup, 25 Dec 02:00" }),
    task(62, "cli:check-replaced-head", { band_position: 2, title: "A red check on a replaced head stops the task" }),
    task(239, "ENG-239", { band_position: 3, title: "Export invoices as CSV" }),
  ],
  running: [
    { run: 108, task: 61, key: "schedule:bonjour@2026-12-25T06:00:00Z", title: "Bonjour, 25 Dec 07:00", band: "now", step: "summarize-the-week", agent: "claude", runner: "desk", started: since },
    { run: 109, task: 239, key: "ENG-239", title: "Export invoices as CSV", band: "later", step: "implement", agent: "claude", runner: "desk", started: since },
  ],
  ended: [],
  up_next: [],
  lanes: [],
};
const RUNS = {
  revision: 1,
  older: 0,
  runs: [
    { run: 108, task: 60, key: SCHEDULE, step: "approve-implementation", agent: "claude", model: "opus", started: since, tokens: { input: 12000 } },
    { run: 107, task: 62, key: "cli:check-replaced-head", step: "check-the-dev-deploy", agent: "claude", model: "sonnet", started: since, ended: since, end: "moved", outcome: "planned" },
    { run: 106, task: 239, key: "ENG-239", step: "plan", agent: "claude", model: "opus", started: since, ended: since, end: "moved", outcome: "planned" },
  ],
};

const seed = (cache) => {
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), DESK);
  cache.setQueryData(keyOf("asks"), { asks: ASKS, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), QUEUE);
  cache.setQueryData(keyOf("tasks"), { tasks: [], older: 0 });
  cache.setQueryData(keyOf("runs"), RUNS);
};
const place = (href, here) => ({ size: "wide", href, at: { here, ask: null }, trail: { list: here, listUrl: href }, entry: {} });
const PARTS = { desk: DeskList, asks: AsksList, queue: QueueList, runs: RunsList };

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

export const Queue1280 = { args: { width: 1200, page: "queue" }, parameters: { place: place("/queue", "queue") } };

export const Runs1280 = { args: { width: 1200, page: "runs" }, parameters: { place: place("/runs", "runs") } };
