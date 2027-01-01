import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { dockOptions } from "../.storybook/dock.js";
import { clickAt, holdKey, later, middle, releaseKey, stopClock, tap, tapWhileBusy } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { useSize } from "../hooks/useScreen.js";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
import { history as address, followLink } from "../router.js";
import { DeskDrawer, DeskList, DeskPage } from "./Desk.jsx";
import { answers } from "./Asks.jsx";
import { seedFlows } from "../.storybook/factory.js";

// The Desk over seeded reads, whose reads never answer: a deck of turns with a stopped task first,
// one where only an alarm waits, and a quiet one. A phone draws the card alone, a wide screen the
// list beside it.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const you = (why) => ({ party: "you", why });
const ASKS = [
  { id: 3, task: 3, key: "ENG-224", step: "implement", state: "open", revision: 1, since: ago(180), question: "Which staging cluster should the search tests use?", options: ["staging-b", "skip the integration tests", "wait for staging-a"], recommendation: "staging-b", tradeoff: "staging-b runs an older index, so two tests may need a rerun.", confidence: "high", rationale: "staging-b passed the same suite yesterday.", dismissable: true },
  { id: 4, task: 4, key: "ENG-231", step: "implement", state: "open", revision: 1, since: ago(13), question: "Should the order history cursor encode the order id or the created time?", options: ["order id", "created time"], recommendation: "order id", confidence: "medium", dismissable: true },
  { id: 5, task: 5, key: "ENG-250", step: "deploy", state: "open", revision: 1, since: ago(9), question: "Deploy ENG-250 to staging?", options: ["deploy", "wait"], command: { argv: ["./deploy", "staging", "--service", "mailer"], target: "worktree", dir: "/home/me/acme/shop", runs: ["deploy"] } },
];
const item = (fields) => ({ priority: "info", since: ago(30), ...fields });
const BLOCKED = item({ kind: "blocked", id: 7, task: 7, key: "ENG-227", step: "implement", what: "The default cluster refused the connection twice", priority: "alarm", why: "work stopped and waits on a person", since: ago(200), turn: you("blocked") });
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

/** A reload gives back the words kept on a phone, their box open: the bottom bar stays until the person taps the field. */
export const KeptDraftKeepsTheBarOnAPhone = {
  ...Busy,
  globals: { viewport: { value: "phone" } },
  // What the page reads from the device as it loads (Asks.jsx).
  beforeEach: () => answers.set({ ...answers.get(), drafts: new Map([[3, "staging-b, once it has the index"]]), writing: new Set([3]) }),
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    const field = await page.findByRole("textbox", { name: "Your answer" });
    await step("the box shows the kept words, the focus stays out of it and the bar stays", async () => {
      await expect(field).toHaveValue("staging-b, once it has the index");
      await later(600);
      await expect(field).not.toHaveFocus();
      await expect(await page.findByRole("navigation", { name: "Places" })).toBeVisible();
    });
    await step("a tap on the field hides the bar", async () => {
      await tap(field);
      await waitFor(() => expect(field).toHaveFocus());
      await waitFor(() => expect(page.queryByRole("navigation", { name: "Places" })).toBeNull());
    });
  },
};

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

// The deck following the router, which follows the app's links as main.jsx does, so a tap on a
// ladder's cell or on Start stays in the story's page.
const Linked = ({ href }) => {
  useLayoutEffect(() => {
    document.addEventListener("click", followLink);
    return () => document.removeEventListener("click", followLink);
  }, []);
  return <Following href={href} />;
};

// The bands, Seen and Quiet (DESIGN.md, Desk): a stopped task and three asks, one put off.
const BANDED = desk([BLOCKED, ...TURNS]);
const asksOf = (asks) => ({ asks, bands: [], older: { answered: 0, withdrawn: 0 } });
const reads = (read, asks = ASKS) => ({
  "GET /api/desk": read,
  "GET /api/asks": asksOf(asks),
  "GET /api/queue": QUEUE,
  "GET /api/tasks": { tasks: TASKS, older: 0 },
});

/** Every band at 1440 px: the ladder shows one band at a press, and All brings them all back. */
export const Bands = {
  render: ({ href }) => <Linked href={href} />,
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?list=all" },
  parameters: { seed: seeded(BANDED) },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    const ladder = await page.findByRole("navigation", { name: "Show one band" });
    await step("All draws Stopped then Decide then Anytime, and leaves out the empty Limits", async () => {
      const heads = [...canvasElement.querySelectorAll(".desklist h2.band")].map((head) => head.firstChild.textContent);
      await expect(heads).toEqual(["Stopped", "Decide", "Anytime"]);
      await expect(canvasElement.querySelector(".desklist .turnrow").textContent).toMatch(/First: /);
    });
    await step("Decide shows only the asks, the agent's pips in each row", async () => {
      await tap(within(ladder).getByRole("link", { name: "Decide 3" }));
      await waitFor(() => expect([...canvasElement.querySelectorAll(".desklist h2.band")].map((head) => head.firstChild.textContent)).toEqual(["Decide"]));
      await expect(page.getByRole("img", { name: "High confidence" })).toBeVisible();
    });
  },
};

// A wide reader with a list open and no turn selected draws the caught-up page, titled by what waits.
const quietReader = (canvasElement) => within(canvasElement.querySelector(".drawer"));

/** A list with no turn: the reader beside it says the person is caught up. */
export const ListCaughtUp = {
  render: ({ href }) => <Linked href={href} />,
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?list=all" },
  parameters: { seed: seeded(desk([])) },
  play: async ({ canvasElement }) => {
    const reader = quietReader(canvasElement);
    await expect(await reader.findByRole("heading", { level: 2, name: "You're caught up." })).toBeVisible();
    await expect(reader.queryByText(/Select a turn/)).toBeNull();
  },
};

/** A list with turns and none selected: the reader counts them and names the first, with Show it. */
export const ListWithTurnsNoneSelected = {
  render: ({ href }) => <Linked href={href} />,
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?list=all" },
  parameters: { seed: seeded(BANDED) },
  play: async ({ canvasElement }) => {
    const reader = quietReader(canvasElement);
    await expect(await reader.findByRole("heading", { level: 2, name: "5 turns wait on you now." })).toBeVisible();
    await expect(reader.getByText(/^First: /)).toBeVisible();
    await expect(reader.getByRole("link", { name: "Show it" })).toBeVisible();
    await expect(reader.queryByText(/caught up/)).toBeNull();
  },
};

/** An empty list beside lists that hold turns: the reader says what waits elsewhere, never caught up. */
export const EmptyListBesideTurns = {
  ...ListWithTurnsNoneSelected,
  args: { href: "/?list=limits" },
};

/** A press on a ladder cell keeps the focus on the cell, and the caught-up page stays one page as the list changes. */
export const LadderKeepsFocus = {
  render: ({ href }) => <Linked href={href} />,
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask:3&list=all" },
  parameters: { seed: seeded(BANDED) },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    const ladder = await page.findByRole("navigation", { name: "Show one band" });
    await page.findByRole("heading", { level: 2, name: /staging cluster/ });
    const press = async (name) => {
      const cell = within(ladder).getByRole("link", { name });
      cell.focus();
      await userEvent.keyboard("{Enter}");
      return cell;
    };
    let shown;
    await step("Enter on Decide swaps the turn for the caught-up page, and the focus stays on the cell", async () => {
      const cell = await press("Decide 3");
      shown = await quietReader(canvasElement).findByRole("heading", { level: 2, name: "5 turns wait on you now." });
      await expect(cell).toHaveFocus();
    });
    await step("Enter on the empty Limits keeps the same page and the focus on its cell", async () => {
      const cell = await press("Limits 0");
      await waitFor(() => expect(within(ladder).getByRole("link", { name: "Limits 0" })).toHaveAttribute("aria-current", "true"));
      await expect(cell).toHaveFocus();
      await expect(quietReader(canvasElement).getByRole("heading", { level: 2, name: "5 turns wait on you now." })).toBe(shown);
    });
  },
};

/** A phone opens on the list, whose Start names the first turn and why it is first. */
export const PhoneStarts = {
  render: ({ href }) => <Linked href={href} />,
  globals: { viewport: { value: "phone" } },
  args: { href: "/" },
  parameters: { seed: seeded(BANDED) },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    const start = await page.findByRole("link", { name: /Start with Index product tags/ });
    await step("Start opens the stopped task", async () => {
      await later(600);
      await tap(start);
      await page.findByRole("heading", { name: /Index product tags in the search service/ });
    });
  },
};

// The stopped task to mark seen, with the server's reply to the press.
const seeing = (reply, withdraw = {}) => ({
  render: ({ href }) => <Linked href={href} />,
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=blocked:7" },
  parameters: { seed: seeded(desk([{ ...BLOCKED, mark: "m7" }, ...TURNS])), server: { ...reads(desk([{ ...BLOCKED, mark: "m7" }, ...TURNS])), "POST /api/ack": reply, "DELETE /api/ack/*": withdraw } },
});
const seenButton = async (page) => {
  const seen = await page.findByRole("button", { name: /^Seen/ });
  await later(600);
  return seen;
};

/** Seen holds 5 s and the reader moves on; the strip's Undo withdraws it and opens the turn again. */
export const SeenThenUndo = {
  ...seeing({ ok: "held" }),
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await step("Seen sends the mark it saw and moves on to the next turn", async () => {
      await tap(await seenButton(page));
      await waitFor(() => expect(canvasElement.querySelector(".dstrip [data-held]")?.textContent).toMatch(/^Seen Index product tags in the search service\. Applies in \d s\./));
      const sent = server.sent.find((request) => request.path === "/api/ack");
      await expect([sent.body.kind, sent.body.id, sent.body.mark, sent.body.hold_ms]).toEqual(["blocked", 7, "m7", 5000]);
      await page.findByRole("heading", { name: /staging cluster/ });
    });
    await step("Undo withdraws the held Seen and opens the stopped task again", async () => {
      await tap(within(canvasElement.querySelector(".dstrip [data-held]")).getByRole("button", { name: /Undo/ }));
      await waitFor(() => expect(server.sent.some((request) => request.method === "DELETE" && request.path.startsWith("/api/ack/"))).toBe(true));
      await page.findByRole("heading", { name: /Index product tags in the search service/ });
    });
  },
};

/** A refused Seen says the server's sentence under the dock and moves nothing. */
export const SeenRefused = {
  ...seeing(fail(422, { error: "it came back as a new alarm" })),
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await step("the reader stays and says why", async () => {
      await tap(await seenButton(page));
      await page.findByText("Not marked seen: it came back as a new alarm.");
      await expect(page.getByRole("heading", { name: /Index product tags in the search service/ })).toBeVisible();
    });
  },
};

/** Seen tapped twice while its reply waits sends one Seen. */
export const SeenTwiceWhileItSendsSeesOnce = {
  ...seeing(late({ ok: "held" })),
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const seen = await seenButton(page);
    await step("the second tap, 250 ms later, sends nothing", async () => {
      const point = middle(seen);
      await tap(point);
      stopClock();
      await wait(250);
      await tap(point);
      await wait(100);
      await expect(server.sent.filter((request) => request.path === "/api/ack").length).toBe(1);
    });
    server.release();
  },
};

/** Quiet 1 h, then End quiet: its label changes under the finger, so a double tap ends nothing. */
export const QuietForAnHour = (() => {
  let until = null;
  const read = () => ({ ...BANDED, quiet_until: until });
  return {
    globals: { viewport: { value: "desktop" } },
    args: { href: "/?list=all" },
    parameters: {
      seed: seeded(BANDED),
      server: { ...reads(read), "POST /api/quiet": (request) => { until = request.body.off ? null : new Date(Date.now() + 3600_000).toISOString(); return { quiet_until: until }; } },
    },
    play: async ({ canvasElement, server, step }) => {
      until = null;
      const page = within(canvasElement);
      const quiet = await page.findByRole("button", { name: /^Quiet 1 h/ });
      await later(600);
      const point = middle(quiet);
      await step("Quiet 1 h says until when and hides nothing", async () => {
        await tap(point);
        await page.findByText(/^Quiet until .+\. No notification, nothing hidden\.$/);
        await expect(canvasElement.querySelectorAll(".desklist .turnrow").length).toBe(5);
      });
      await step("a second tap at once lands on End quiet and ends nothing", async () => {
        stopClock();
        await wait(250);
        await tap(point);
        await wait(100);
        await expect(server.sent.filter((request) => request.path === "/api/quiet").map((request) => request.body)).toEqual([{ for: "1h" }]);
      });
      await step("End quiet, once it shows, takes it back", async () => {
        await later(600);
        await tap(await page.findByRole("button", { name: "End quiet" }));
        await waitFor(() => expect(page.queryByText(/^Quiet until/)).toBeNull());
      });
    },
  };
})();

/** A Quiet the server refuses says why beside the button. */
export const QuietRefused = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?list=all" },
  parameters: { seed: seeded(BANDED), server: { ...reads(BANDED), "POST /api/quiet": fail(503, { error: "no daemon runs" }) } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    const quiet = await page.findByRole("button", { name: /^Quiet 1 h/ });
    await later(600);
    await tap(quiet);
    await page.findByText(/Not changed: no daemon runs\.|daemon/);
  },
};

/** Low confidence: the reader says so, and the recommended option keeps its star but no fill. */
export const LowConfidence = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask:3" },
  parameters: { seed: (cache) => { seeded(BANDED)(cache); cache.setQueryData(keyOf("asks"), asksOf([{ ...ASKS[0], confidence: "low", rationale: "staging-b runs an older index." }, ...ASKS.slice(1)])); } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await page.findByText(/^stated by .+, so no option is filled in for you$/);
    await expect(canvasElement.querySelector(".tdock .filled")).toBeNull();
  },
};

/** Autopilot left the ask to the person: the reader says why beside the agent's confidence. */
export const AutopilotLeftIt = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask:4" },
  parameters: { seed: seeded(desk([BLOCKED, { ...TURNS[0] }, { ...TURNS[1], autopilot_left: "its confidence is medium and autopilot answers at high" }, ...TURNS.slice(2)])) },
};

/** Another device marked the stopped task seen: its strip shows here too, with Undo. */
export const SeenOnAnotherDevice = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask:3" },
  parameters: { seed: seeded(desk([{ ...BLOCKED, mark: "m7", pending_seen: { call: "c-1", person: "me", due: new Date(Date.now() + 4000).toISOString(), left_ms: 4000 } }, ...TURNS])) },
};

/** The answer came from another device while the reader showed the ask. */
export const AnsweredElsewhere = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask:3" },
  parameters: { seed: (cache) => { seeded(BANDED)(cache); cache.setQueryData(keyOf("asks"), asksOf([{ ...ASKS[0], state: "answered", answer: "staging-b", answered_by: "phone", answered_at: ago(1) }, ...ASKS.slice(1)])); } },
};
