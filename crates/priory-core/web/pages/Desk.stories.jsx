import { Framed } from "../.storybook/framed.jsx";
import { useSize } from "../hooks/useScreen.js";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
import { DeskDrawer, DeskList, DeskPage } from "./Desk.jsx";

// The Desk over seeded reads, whose reads never answer: a deck of turns with a stopped task first,
// one where only an alarm waits, and a quiet one. A phone draws the card alone, a wide screen the
// list beside it.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const you = (why) => ({ party: "you", why });
const ASKS = [
  { id: 3, task: 3, key: "ENG-224", step: "implement", state: "open", revision: 1, since: ago(180), question: "Which staging cluster should the search tests use?", options: ["staging-b", "skip the integration tests", "wait for staging-a"], recommendation: "staging-b", tradeoff: "staging-b runs an older index, so two tests may need a rerun.", dismissable: true },
  { id: 4, task: 4, key: "ENG-231", step: "implement", state: "open", revision: 1, since: ago(13), question: "Should the order history cursor encode the order id or the created time?", options: ["order id", "created time"], recommendation: "order id", dismissable: true },
  { id: 5, task: 5, key: "ENG-250", step: "deploy", state: "open", revision: 1, since: ago(9), question: "Deploy ENG-250 to staging?", options: ["deploy", "wait"], command: { runs: ["deploy"] } },
];
const item = (fields) => ({ priority: "info", since: ago(30), ...fields });
const BLOCKED = item({ kind: "blocked", id: 7, task: 7, key: "ENG-227", step: "implement", what: "The default cluster refused the connection twice", priority: "alarm", since: ago(200), turn: you("blocked") });
const TURNS = [
  ...ASKS.map((ask) => item({ kind: "ask", id: ask.id, task: ask.task, key: ask.key, step: ask.step, what: ask.question, since: ask.since, priority: "warning", turn: you("an ask waits") })),
  item({ kind: "todo", id: 5, what: "Renew the staging certificate", turn: you("a to-do") }),
];
const OTHERS = [item({ kind: "held", id: 9, task: 9, key: "ENG-260", step: "merge", what: "held: until the release on Tuesday", turn: { party: "world", why: "held" } })];
const desk = (ranked) => ({ revision: 4, counts: { asleep: 2 }, items: [...ranked, ...OTHERS], ranked: [...ranked, ...OTHERS], next: null });
const QUEUE = {
  running: [{ run: 108, id: 108, task: 40, key: "ENG-240", title: "Export invoices as PDF", band: "later", step: "implement", agent: "claude", runner: "workstation", started: ago(7) }],
  waiting: [], asleep: [],
  up_next: [{ kind: "queued", task: 41, key: "ENG-239", why: "first in the queue", at: ago(0) }],
};
const TASKS = [{ id: 7, key: "ENG-227", state: "blocked", repo: "acme/shop", reason: "The default cluster refused the connection twice" }, { id: 40, key: "ENG-240", state: "running" }];

const seeded = (read) => (cache) => {
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), read);
  cache.setQueryData(keyOf("asks"), { asks: ASKS, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), QUEUE);
  cache.setQueryData(keyOf("tasks"), { tasks: TASKS, older: 0 });
  cache.setQueryData(history(null).queryKey, { pages: [{ since: Date.now() - 9 * 3600_000, items: [], failures: [], more: false, next: null, revision: 1 }], pageParams: [null] });
};

const Deck = () => (useSize() === "compact" ? <DeskPage /> : <><DeskList /><DeskDrawer /></>);

export default {
  title: "Desk",
  render: ({ href }) => <Framed href={href}><Deck /></Framed>,
  args: { href: "/?card=ask:3" },
  parameters: { layout: "fullscreen" },
};

/** Four turns of the person's, the ask that ranks first on screen. */
export const Busy = { parameters: { seed: seeded(desk([BLOCKED, ...TURNS])) }, args: { href: "/?card=ask:3" } };

/** A stopped task first: its acts are the card's answer. */
export const Fire = { parameters: { seed: seeded(desk([BLOCKED, ...TURNS])) }, args: { href: "/?card=blocked:7" } };

/** A command ask keeps Answer…, since its command needs reading. */
export const Command = { parameters: { seed: seeded(desk(TURNS)) }, args: { href: "/?card=ask:5" } };

/** Every turn, grouped, then what waits on others. */
export const All = { parameters: { seed: seeded(desk([BLOCKED, ...TURNS])) }, args: { href: "/?list=yours" } };

/** Nothing waits on the person. */
export const Quiet = { parameters: { seed: seeded(desk([])) }, args: { href: "/?card=" } };
