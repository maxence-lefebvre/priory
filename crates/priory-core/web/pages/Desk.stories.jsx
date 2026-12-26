import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { later, middle, stopClock, tap, tapWhileBusy } from "../.storybook/hands.js";
import { useSize } from "../hooks/useScreen.js";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
import { history as address } from "../router.js";
import { DeskDrawer, DeskList, DeskPage } from "./Desk.jsx";

// The Desk over seeded reads, whose reads never answer: a deck of turns with a stopped task first,
// one where only an alarm waits, and a quiet one. A phone draws the card alone, a wide screen the
// list beside it.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const you = (why) => ({ party: "you", why });
const ASKS = [
  { id: 3, task: 3, key: "ENG-224", step: "implement", state: "open", revision: 1, since: ago(180), question: "Which staging cluster should the search tests use?", options: ["staging-b", "skip the integration tests", "wait for staging-a"], recommendation: "staging-b", tradeoff: "staging-b runs an older index, so two tests may need a rerun.", dismissable: true },
  { id: 4, task: 4, key: "ENG-231", step: "implement", state: "open", revision: 1, since: ago(13), question: "Should the order history cursor encode the order id or the created time?", options: ["order id", "created time"], recommendation: "order id", dismissable: true },
  { id: 5, task: 5, key: "ENG-250", step: "deploy", state: "open", revision: 1, since: ago(9), question: "Deploy ENG-250 to staging?", options: ["deploy", "wait"], command: { argv: ["./deploy", "staging", "--service", "mailer"], target: "worktree", dir: "/home/me/acme/shop", runs: ["deploy"] } },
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

// The deck as the app draws it, following the router: the person's act moves it to the next card.
// The story's card goes in the frame's search, and the frame's address comes back after it.
const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(`${location.pathname}${new URL(href, "http://here").search}`);
    const stop = address.subscribe(() => setAt(`/${address.location.search}`));
    return () => {
      stop();
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><Deck /></Framed>;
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

/** A command ask: the card shows its command, and its option runs it on the second tap. */
export const Command = { parameters: { seed: seeded(desk(TURNS)) }, args: { href: "/?card=ask:5" } };

/** Every turn, grouped, then what waits on others. */
export const All = { parameters: { seed: seeded(desk([BLOCKED, ...TURNS])) }, args: { href: "/?list=yours" } };

/** Nothing waits on the person. */
export const Quiet = { parameters: { seed: seeded(desk([])) }, args: { href: "/?card=" } };

const TODOS = [item({ kind: "todo", id: 5, what: "Renew the staging certificate", turn: you("a to-do") }), item({ kind: "todo", id: 6, what: "Rotate the deploy key", turn: you("a to-do") })];
// The writes a press sent: the look the Desk records on its own is none of them.
const posts = (server) => server.sent.filter((request) => request.method === "POST" && request.path !== "/api/seen").map((request) => request.path);
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// Two to-dos to mark done. Done reads the page's listings again before the deck moves on: the desk
// read after it no longer lists the to-do it marked.
const markingTodos = () => {
  const marked = new Set();
  const mark = (id) => () => { marked.add(id); return {}; };
  return {
    render: ({ href }) => <Following href={href} />,
    globals: { viewport: { value: "phone" } },
    args: { href: "/?card=todo:5" },
    parameters: {
      seed: seeded(desk(TODOS)),
      server: {
        "GET /api/desk": () => desk(TODOS.filter((todo) => !marked.has(todo.id))),
        "GET /api/asks": { asks: [], bands: [], older: { answered: 0, withdrawn: 0 } },
        "GET /api/queue": QUEUE,
        "GET /api/tasks": { tasks: TASKS, older: 0 },
        "POST /api/todos/5/done": mark(5),
        "POST /api/todos/6/done": mark(6),
      },
    },
  };
};

// The first tap of a double tap on Done marks the first to-do done, and the deck moves on.
const firstDone = async (page, step) => {
  const done = await page.findByRole("button", { name: "Done" });
  await later(600);
  const point = middle(done);
  await step("the first tap marks the first to-do done, and the deck moves on", async () => {
    await tap(point);
    await page.findByRole("heading", { name: /Rotate the deploy key/ });
  });
  return point;
};

// A double tap on Done: the second tap lands 250 ms later, where the next card's Done now is. The
// next card takes no tap for 600 ms, so only the first to-do is marked done. The stopped clock
// keeps it 250 ms on any machine.
export const DoneTwiceMarksOne = {
  ...markingTodos(),
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const point = await firstDone(page, step);
    await step("the second tap, 250 ms later at the same point, presses nothing", async () => {
      stopClock();
      await wait(250);
      await tap(point);
      await wait(100);
      await expect(posts(server)).toEqual(["/api/todos/5/done"]);
    });
  },
};

// A slow phone handles the second tap long after the finger lands on the next card's Done. It
// still presses nothing: the next card's guard counts from the finger, not from the handler.
export const DoneTwiceOnABusyPhoneMarksOne = {
  ...markingTodos(),
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const point = await firstDone(page, step);
    await step("the second tap, 100 ms on and handled 800 ms late, presses nothing", async () => {
      await tapWhileBusy(point, { after: 100, busy: 800 });
      await expect(posts(server)).toEqual(["/api/todos/5/done"]);
    });
  },
};

// With the keyboard up, a press on Send takes the focus from the field. The tab bar must stay
// hidden for the whole form, or it comes back, moves Send, and the tap misses.
export const SendTakesTheFirstTapAboveTheKeyboard = {
  globals: { viewport: { value: "keyboard" } },
  args: { href: "/?card=ask:4" },
  parameters: { seed: seeded(desk(TURNS)), server: { "POST /api/asks/4/answer": (request) => ({ ok: "answered", ask: { ...ASKS[1], state: "answered", answer: request.body.text } }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const write = await page.findByRole("button", { name: "Write an answer" });
    await later(600);
    await step("Write an answer opens the field, and the words go in", async () => {
      await tap(write);
      const field = await page.findByRole("textbox");
      await waitFor(() => expect(field).toHaveFocus());
      await userEvent.type(field, "use the order id");
    });
    await step("one tap on Send sends the answer", async () => {
      await tap(await page.findByRole("button", { name: "Send" }));
      await waitFor(() => expect(posts(server)).toEqual(["/api/asks/4/answer"]));
      await expect(server.sent.find((request) => request.method === "POST").body.text).toBe("use the order id");
    });
  },
};
