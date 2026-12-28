import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { dockOptions } from "../.storybook/dock.js";
import { clickAt, holdKey, later, middle, releaseKey, stopClock, tap, tapWhileBusy } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { useSize } from "../hooks/useScreen.js";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
import { history as address } from "../router.js";
import { DeskDrawer, DeskList, DeskPage } from "./Desk.jsx";
import { seedFlows } from "../.storybook/factory.js";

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
  runner: "desktop",
  running: [{ run: 108, id: 108, task: 40, key: "ENG-240", title: "Export invoices as PDF", band: "later", step: "implement", agent: "claude", runner: "workstation", started: ago(7) }],
  waiting: [], asleep: [],
  up_next: [{ kind: "queued", task: 41, key: "ENG-239", why: "first in the queue", at: ago(0) }],
};
const TASKS = [{ id: 7, key: "ENG-227", title: "Index product tags in the search service", state: "blocked", repo: "acme/shop", reason: "The default cluster refused the connection twice" }, { id: 40, key: "ENG-240", state: "running" }];
// Each turn's task as its page reads it: the run whose agent signs the reader's words.
const READS = [
  { id: 7, key: "ENG-227", title: "Index product tags in the search service", state: "blocked", repo: "acme/shop", runs: [{ id: 71, step: "implement", agent: "builder" }] },
  { id: 3, key: "ENG-224", title: "Run the search tests on staging", state: "asked", repo: "acme/shop", runs: [{ id: 31, step: "implement", agent: "builder" }] },
  { id: 4, key: "ENG-231", title: "Page the order history", state: "asked", repo: "acme/shop", runs: [{ id: 41, step: "implement", agent: "scout" }] },
];

const seeded = (read) => (cache) => {
  seedFlows(cache);
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), read);
  cache.setQueryData(keyOf("asks"), { asks: ASKS, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), QUEUE);
  cache.setQueryData(keyOf("tasks"), { tasks: TASKS, older: 0 });
  for (const read of READS) cache.setQueryData(["task", read.id], read);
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
export const All = { parameters: { seed: seeded(desk([BLOCKED, ...TURNS])) }, args: { href: "/?list=all" } };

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

// The card's More, a menu in a portal on the page.
const menuOf = () => within(document.body).findByRole("menu");

// With the keyboard up, a press on Send takes the focus from the field. The tab bar must stay
// hidden for the whole form, or it comes back, moves Send, and the tap misses.
export const SendTakesTheFirstTapAboveTheKeyboard = {
  globals: { viewport: { value: "keyboard" } },
  args: { href: "/?card=ask:4" },
  parameters: { seed: seeded(desk(TURNS)), server: { "POST /api/asks/4/answer": (request) => ({ ok: "answered", ask: { ...ASKS[1], state: "answered", answer: request.body.text } }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const more = await page.findByRole("button", { name: "More" });
    await later(600);
    await step("Write an answer, behind More on a phone, opens the field, and the words go in", async () => {
      await tap(more);
      await tap(within(await menuOf()).getByRole("menuitem", { name: "Write an answer" }));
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

// The card's More is a menu, which holds Write an answer and Later on a phone: a tap opens it above its button, inside the screen, arrow keys walk
// its acts, Esc and a tap outside close it and give the focus back, and a tap outside presses nothing.
const closed = () => waitFor(() => expect(within(document.body).queryByRole("menu")).toBeNull());
const inside = (element) => {
  const box = element.getBoundingClientRect();
  return box.left >= 0 && box.top >= 0 && box.right <= innerWidth && box.bottom <= innerHeight;
};
// A phone's More also holds Write an answer and Later, which a wide reader shows in its row.
const PHONE_MORE = ["Write an answer", "Later, back in 1 h"];
const moreStory = (viewport, phone = true) => ({
  globals: { viewport: { value: viewport } },
  args: { href: "/?card=ask:3" },
  parameters: {
    seed: seeded(desk(TURNS)),
    server: { "POST /api/snooze": late({}), "POST /api/asks/3/dismiss": fail(500, { error: "the daemon is restarting" }) },
  },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const more = await page.findByRole("button", { name: "More" });
    await later(600);
    // The story's frame lets the card's three options push its dock past a short screen's foot.
    more.scrollIntoView({ block: "nearest" });
    await expect(more).toHaveAttribute("aria-haspopup", "menu");
    await step("a tap opens the menu above its button, inside the screen", async () => {
      await tap(more);
      const menu = await menuOf();
      await expect(more).toHaveAttribute("aria-expanded", "true");
      await expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual([...(phone ? PHONE_MORE : []), "Snooze until tomorrow 09:00", "Dismiss", "Open ask 3: its history and a note"]);
      await waitFor(() => expect(inside(menu)).toBe(true));
      await expect(menu.getBoundingClientRect().bottom).toBeLessThanOrEqual(more.getBoundingClientRect().top);
    });
    await step("Esc closes it and gives the focus back to More", async () => {
      await userEvent.keyboard("{Escape}");
      await closed();
      await waitFor(() => expect(more).toHaveFocus());
    });
    await step("from the keyboard, the arrow keys walk its acts", async () => {
      await userEvent.keyboard("{Enter}");
      const menu = await menuOf();
      const items = within(menu).getAllByRole("menuitem");
      await waitFor(() => expect(items[0]).toHaveFocus());
      await userEvent.keyboard("{ArrowDown}");
      await waitFor(() => expect(items[1]).toHaveFocus());
      await userEvent.keyboard("{ArrowDown}");
      await waitFor(() => expect(items[2]).toHaveFocus());
      await userEvent.keyboard("{End}");
      await waitFor(() => expect(items.at(-1)).toHaveFocus());
      await expect(items.at(-1)).toHaveAttribute("href", "/asks/3");
      await userEvent.keyboard("{Escape}");
      await closed();
    });
    await step("a tap outside closes it, presses nothing and sends nothing", async () => {
      await tap(more);
      await menuOf();
      await tap({ x: 20, y: 20 });
      await closed();
      await expect(posts(server)).toEqual([]);
    });
    await step("Snooze closes the menu at once and waits for its late reply", async () => {
      await tap(more);
      await tap(within(await menuOf()).getByRole("menuitem", { name: "Snooze until tomorrow 09:00" }));
      await closed();
      await waitFor(() => expect(posts(server)).toEqual(["/api/snooze"]));
      await expect(server.sent.find((request) => request.path === "/api/snooze").body).toMatchObject({ kind: "ask", id: 3 });
      server.release();
    });
    await step("Dismiss, refused, leaves the card on screen", async () => {
      await tap(more);
      await tap(within(await menuOf()).getByRole("menuitem", { name: "Dismiss" }));
      await closed();
      await waitFor(() => expect(posts(server)).toContain("/api/asks/3/dismiss"));
      await expect(page.getByRole("button", { name: "More" })).toBeVisible();
    });
  },
});

/** More on a phone. */
export const MoreIsAMenu = moreStory("phone");

/** More above a phone's keyboard, with half the height. */
export const MoreIsAMenuAboveTheKeyboard = moreStory("keyboard");

/** More on a wide screen, where the card is the drawer beside the list. */
export const MoreIsAMenuWide = moreStory("wide", false);

// A double tap on one of More's acts: the menu closes on the first tap, so the second lands on what
// lay under it. That tap presses nothing, whether the deck moved on to the next card or still waits
// for the act's reply on this one.
const snoozingTwice = (reply) => {
  let snoozed = false;
  return {
    render: ({ href }) => <Following href={href} />,
    globals: { viewport: { value: "phone" } },
    args: { href: "/?card=ask:3" },
    parameters: {
      seed: seeded(desk(TURNS)),
      server: {
        "GET /api/desk": () => desk(TURNS.filter((turn) => !(snoozed && turn.kind === "ask" && turn.id === 3))),
        "GET /api/asks": { asks: ASKS, bands: [], older: { answered: 0, withdrawn: 0 } },
        "GET /api/queue": QUEUE,
        "GET /api/tasks": { tasks: TASKS, older: 0 },
        "POST /api/snooze": reply(() => { snoozed = true; return {}; }),
      },
    },
  };
};
const snoozeTwice = async ({ canvasElement, server, step }, moved) => {
  const page = within(canvasElement);
  const more = await page.findByRole("button", { name: "More" });
  await later(600);
  await tap(more);
  const point = middle(within(await menuOf()).getByRole("menuitem", { name: "Snooze until tomorrow 09:00" }));
  await step("the first tap snoozes the ask and closes the menu", async () => {
    await tap(point);
    await closed();
    await waitFor(() => expect(posts(server)).toEqual(["/api/snooze"]));
    if (moved) await page.findByRole("heading", { name: /order history cursor/ });
  });
  await step("the second tap, 250 ms later at the same point, presses nothing", async () => {
    stopClock();
    await wait(250);
    const under = document.elementFromPoint(point.x, point.y)?.closest("button");
    const drawn = under?.className;
    await tap(point);
    await wait(100);
    await expect(posts(server)).toEqual(["/api/snooze"]);
    await expect(under?.className).toBe(drawn);
  });
  // A write still waiting holds every later story's write in this page.
  server.release();
};

/** Snooze tapped twice, its reply at once: the next card takes no tap yet. */
export const SnoozeTwiceSnoozesOnce = { ...snoozingTwice((answer) => answer), play: (context) => snoozeTwice(context, true) };

/** Snooze tapped twice while its reply waits: what lies under the closed menu takes no tap yet. */
export const SnoozeTwiceWhileItSendsSnoozesOnce = { ...snoozingTwice(late), play: (context) => snoozeTwice(context, false) };

// An ask with five long options: on a phone they stand in a column that leaves half the reader to
// the ask, and More, under them, still opens above itself, inside the screen and outside the dock.
const LONG = { ...ASKS[0], id: 6, task: 6, key: "ENG-266", question: "Which way should the search tests reach a cluster?", options: ["use staging-b, which runs an older index, and rerun the two tests it fails", "skip the integration tests until staging-a is back, and say so in the pull request", "wait for staging-a, which the platform team expects back this afternoon", "start a throwaway cluster from the nightly snapshot, which takes about 20 minutes", "stop the task, and write up what the tests need from a cluster"], recommendation: null };
const LONG_TURN = item({ kind: "ask", id: 6, task: 6, key: LONG.key, step: LONG.step, what: LONG.question, since: LONG.since, priority: "warning", turn: you("an ask waits") });
const seededLong = (cache) => {
  seeded(desk([LONG_TURN, ...TURNS]))(cache);
  cache.setQueryData(keyOf("asks"), { asks: [LONG, ...ASKS], bands: [], older: { answered: 0, withdrawn: 0 } });
};

export const MoreUnderFiveLongOptions = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/?card=ask:6" },
  parameters: { seed: seededLong },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    const more = await page.findByRole("button", { name: "More" });
    const dock = more.closest(".tdock");
    await later(600);
    await step("the five options stand in a column, and the dock takes half the reader at most", async () => {
      const { group } = await dockOptions(canvasElement, 5);
      await expect(group).toHaveClass("column");
      await expect(dock.scrollHeight).toBeLessThanOrEqual(dock.clientHeight + 1);
      await expect(dock.offsetHeight).toBeLessThanOrEqual(dock.closest(".card").clientHeight / 2 + 1);
    });
    await step("a tap opens the menu above More, inside the screen", async () => {
      await tap(more);
      const menu = await menuOf();
      await waitFor(() => expect(inside(menu)).toBe(true));
      await expect(menu.getBoundingClientRect().bottom).toBeLessThanOrEqual(more.getBoundingClientRect().top);
      await expect(dock.contains(menu)).toBe(false);
    });
    await step("Esc closes it and gives the focus back to More", async () => {
      await userEvent.keyboard("{Escape}");
      await closed();
      await waitFor(() => expect(more).toHaveFocus());
    });
  },
};

// The written answer's field, opened from the row on a wide screen or from More on a phone.
async function openAnswer(page) {
  await later(600);
  const write = page.queryByRole("button", { name: "Write an answer" });
  if (write) await tap(write);
  else {
    await tap(await page.findByRole("button", { name: "More" }));
    await tap(within(await menuOf()).getByRole("menuitem", { name: "Write an answer" }));
  }
  const field = await page.findByRole("textbox", { name: "Your answer" });
  await waitFor(() => expect(field).toHaveFocus());
  // A tap leaves the story's frame without the browser's keys: a real click gives them to it.
  await clickAt(field);
  await waitFor(() => expect(field).toHaveFocus());
  return field;
}

// Ctrl Enter presses Send: an empty box sends nothing, and a held key sends once.
export const CtrlEnterSendsTheAnswerOnce = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask:4" },
  parameters: { seed: seeded(desk(TURNS)), server: { "POST /api/asks/4/answer": late({ ok: "answered", ask: { ...ASKS[1], state: "answered" } }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const field = await openAnswer(page);
    await step("Send names its key", async () => {
      await expect(page.getByRole("button", { name: "Send" })).toHaveAttribute("aria-keyshortcuts", "Control+Enter Meta+Enter");
    });
    await step("Ctrl Enter in the empty box sends nothing", async () => {
      await holdKey("Control");
      await holdKey("Enter");
      await releaseKey("Enter");
      await releaseKey("Control");
      await later(300);
      await expect(posts(server)).toEqual([]);
    });
    await step("Ctrl Enter held down sends the answer once", async () => {
      await userEvent.type(field, "use the order id");
      await holdKey("Control");
      await holdKey("Enter");
      await later(400);
      await holdKey("Enter");
      await holdKey("Enter");
      await releaseKey("Enter");
      await releaseKey("Control");
      await waitFor(() => expect(posts(server)).toEqual(["/api/asks/4/answer"]));
      await expect(server.sent.find((request) => request.method === "POST").body.text).toBe("use the order id");
      server.release();
    });
  },
};

// The options, the box and Send share the dock's edges, with one step of the scale between them.
const answerEdges = (viewport, column = false) => ({
  globals: { viewport: { value: viewport } },
  args: { href: column ? "/?card=ask:6" : "/?card=ask:5" },
  parameters: { seed: column ? seededLong : seeded(desk(TURNS)) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    const field = await openAnswer(page);
    const form = field.closest(".writeform");
    const dock = form.closest(".tdock");
    const [row, box, send] = [form.previousElementSibling, field, within(form).getByRole("button", { name: "Send" })].map((element) => element.getBoundingClientRect());
    const pad = getComputedStyle(dock);
    await expect(pad.paddingLeft).toBe(pad.paddingRight);
    await expect(box.left).toBe(row.left);
    await expect(box.right).toBe(row.right);
    await expect(send.right).toBe(row.right);
    // From 870 px the padding centres the reading column, so layout rounds it to a 64th of a pixel.
    await expect(box.left - dock.getBoundingClientRect().left).toBeCloseTo(parseFloat(pad.paddingLeft), 1);
    await expect(box.top - row.bottom).toBe(12);
    await expect(send.top - box.bottom).toBe(12);
    if (!column) return;
    const { group, options } = await dockOptions(canvasElement, 5);
    await expect(group).toHaveClass("column");
    for (const option of options) await expect([option.getBoundingClientRect().left, option.getBoundingClientRect().right]).toEqual([box.left, box.right]);
  },
});
export const AnswerEdgesAt1440 = answerEdges("desktop");
export const AnswerEdgesAt390 = answerEdges("phone");
export const AnswerEdgesUnderAColumnAt1440 = answerEdges("desktop", true);
export const AnswerEdgesUnderAColumnAt390 = answerEdges("phone", true);
