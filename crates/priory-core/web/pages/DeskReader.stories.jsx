import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { later, tap } from "../.storybook/hands.js";
import { pick } from "../appearance.js";
import { useSize } from "../hooks/useScreen.js";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
import { history as address, followLink } from "../router.js";
import { session } from "../session.js";
import { DeskDrawer, DeskList, DeskPage, deskKey } from "./Desk.jsx";
import { seedFlows } from "../.storybook/factory.js";

// The Desk as a list beside a reader: its 56 px rows, its key bar from 600 to 1023 px, and the
// states a turn can be in when the person opens it. Its reads never answer, unless a story has a server.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const you = (why) => ({ party: "you", why });
const askOf = (id, fields = {}) => ({ id, task: id, key: `ENG-${id}`, step: "implement", state: "open", revision: 1, since: ago(id % 50 + 5), question: `Which index should task ${id} rebuild first?`, options: ["orders", "invoices"], recommendation: "orders", dismissable: true, ...fields });
const itemOf = (ask) => ({ kind: "ask", id: ask.id, task: ask.task, key: ask.key, step: ask.step, runner: ask.runner, what: ask.question, question: ask.question, since: ask.since, priority: "warning", turn: you("an ask waits") });
const stopOf = (id) => ({ kind: "blocked", id, task: id, key: `ENG-${id}`, step: "test", what: `The tests of task ${id} could not reach the staging database`, since: ago(id), priority: "alarm", turn: you("blocked") });
const deskOf = (items, more = {}) => ({ revision: 4, counts: { asleep: 0 }, items, ranked: items, next: null, ...more });
const TODO = { kind: "todo", id: 5, what: "Renew the staging certificate", since: ago(30), priority: "info", turn: you("a to-do") };

const seeded = ({ desk, asks = [], tasks = [] }) => (cache) => {
  seedFlows(cache);
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), desk);
  cache.setQueryData(keyOf("asks"), { asks, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), { running: [], waiting: [], asleep: [], up_next: [] });
  cache.setQueryData(keyOf("tasks"), { tasks, older: 0 });
  cache.setQueryData(history(null).queryKey, { pages: [{ since: Date.now() - 3600_000, items: [], failures: [], more: false, next: null, revision: 1 }], pageParams: [null] });
};

const Deck = () => (useSize() === "compact" ? <DeskPage /> : <><DeskList /><DeskDrawer /></>);

// The Desk at `href`, following the router as the person moves, with the Desk's keys.
const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(`${location.pathname}${new URL(href, "http://here").search}`);
    const stop = address.subscribe(() => setAt(`/${address.location.search}`));
    document.addEventListener("keydown", deskKey);
    return () => {
      stop();
      document.removeEventListener("keydown", deskKey);
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><Deck /></Framed>;
};

export default {
  title: "Desk/Reader",
  render: ({ href }) => <Following href={href} />,
  args: { href: "/?card=ask:1" },
  parameters: { layout: "fullscreen" },
};

// 90 asks and 10 stopped tasks.
const HUNDRED_ASKS = Array.from({ length: 90 }, (_, i) => askOf(i + 1));
const HUNDRED = [...Array.from({ length: 10 }, (_, i) => stopOf(101 + i)), ...HUNDRED_ASKS.map(itemOf)];
const rowsOf = (element) => [...element.querySelectorAll(".desklist a.turnrow")];

/** 100 turns: each row is 56 px high, the list scrolls on its own, and the reader's Next is the next row. */
export const HundredTurns = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=blocked:101" },
  parameters: { seed: seeded({ desk: deskOf(HUNDRED), asks: HUNDRED_ASKS }) },
  play: async ({ canvasElement, step }) => {
    await waitFor(() => expect(rowsOf(canvasElement)).toHaveLength(100));
    await step("every row is 56 px high, and the open one is marked", async () => {
      await expect([...new Set(rowsOf(canvasElement).map((row) => Math.round(row.getBoundingClientRect().height)))]).toEqual([56]);
      await expect(rowsOf(canvasElement)[0]).toHaveAttribute("aria-current", "true");
    });
    await step("the list scrolls inside its own column", async () => {
      const scroll = canvasElement.querySelector(".desklist .scroll");
      await expect(scroll.scrollHeight).toBeGreaterThan(scroll.clientHeight);
    });
    await step("Next, which J presses, opens the second row", async () => {
      await expect(canvasElement.querySelector(".rbar .pos")).toHaveTextContent("1 of 100");
      await expect(canvasElement.querySelector('.rbar a[aria-label="Next turn (J)"]')).toHaveAttribute("href", rowsOf(canvasElement)[1].getAttribute("href"));
      address.push(rowsOf(canvasElement)[1].getAttribute("href"));
      await waitFor(() => expect(rowsOf(canvasElement)[1]).toHaveAttribute("aria-current", "true"));
      await expect(canvasElement.querySelector(".rbar .pos")).toHaveTextContent("2 of 100");
    });
  },
};

// The key bar at the foot of the list, at a width where the list is 288 px.
const keysFit = (viewport) => ({
  globals: { viewport: { value: viewport } },
  args: { href: "/?card=blocked:101" },
  parameters: { seed: seeded({ desk: deskOf(HUNDRED.slice(0, 12)), asks: HUNDRED_ASKS.slice(0, 2) }) },
  play: async ({ canvasElement }) => {
    const keys = await waitFor(() => {
      const bar = canvasElement.querySelector(".desklist .keys");
      expect(bar).toBeTruthy();
      return bar;
    });
    await expect(keys.scrollWidth).toBeLessThanOrEqual(keys.clientWidth);
    const box = keys.getBoundingClientRect();
    for (const hint of keys.children) {
      const own = hint.getBoundingClientRect();
      await expect(own.right).toBeLessThanOrEqual(box.right + 0.5);
      await expect(own.left).toBeGreaterThanOrEqual(box.left - 0.5);
    }
  },
});

/** The key bar fits a 288 px list at 600 px, the narrowest screen with two panes. */
export const KeysFitAt600 = keysFit("split");

/** The key bar fits at 768 px. */
export const KeysFitAt768 = keysFit("tablet");

/** The key bar fits at 1023 px, the widest screen with a 288 px list. */
export const KeysFitAt1023 = keysFit("splitWide");

/** Nothing waits on the person: the reader's place says so, with what runs. */
export const CaughtUp = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=" },
  parameters: { seed: seeded({ desk: deskOf([]) }) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByRole("heading", { name: "You're caught up." })).toBeVisible();
    await expect(rowsOf(canvasElement)).toHaveLength(0);
  },
};

/** Nothing waits on the person, on a phone. */
export const CaughtUpOnAPhone = { ...CaughtUp, globals: { viewport: { value: "phone" } } };

// The page lost the server: the strip says since when, and the reader's options wait for it.
const Offline = ({ href }) => {
  useLayoutEffect(() => {
    const kept = session.get();
    session.set({ ...kept, failed: "the server did not answer" });
    return () => session.set(kept);
  }, []);
  return <Following href={href} />;
};

/** A stale snapshot: the last listing stays on screen, the top says it reconnects, and no option takes a tap. */
export const StaleSnapshot = {
  render: ({ href }) => <Offline href={href} />,
  globals: { viewport: { value: "phone" } },
  args: { href: "/?card=ask:1" },
  parameters: { seed: seeded({ desk: deskOf([itemOf(HUNDRED_ASKS[0]), TODO]), asks: [HUNDRED_ASKS[0]] }) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByText("reconnecting")).toBeVisible();
    await expect(page.getByRole("heading", { name: HUNDRED_ASKS[0].question })).toBeVisible();
    await expect(page.getByText("Reconnect to answer.")).toBeVisible();
    await expect(canvasElement.querySelector('.tdock [data-answer="0"]')).toHaveAttribute("aria-disabled", "true");
  },
};

const REMOTE = { ...askOf(7, { task: null, key: "ENG-31", step: "plan", question: "Split the migration in two?", options: ["split it", "keep one"], recommendation: "split it" }), id: "laptop:7", runner: "laptop", submissions: [], last_seen: ago(95) };

/** An ask of a runner that is away: the reader says when it was last seen, and its options still answer. */
export const AwayMachine = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask:laptop:7" },
  parameters: { seed: seeded({ desk: deskOf([itemOf(REMOTE), TODO]), asks: [REMOTE] }) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByText(/^on laptop, last seen 1 h ago$/)).toBeVisible();
    await expect(page.getByRole("button", { name: /^split it/ })).toBeVisible();
  },
};

/** An ask answered on another device while the reader showed it: the reader keeps its copy, says who answered, and offers Next turn. */
export const AnsweredElsewhere = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask:1" },
  parameters: { seed: seeded({ desk: deskOf([TODO]), asks: [{ ...HUNDRED_ASKS[0], state: "answered", answer: "invoices", answered_by: "serve", answered_at: ago(1) }] }) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByText("Answered: invoices.")).toBeVisible();
    await expect(page.getByRole("link", { name: "Next turn" })).toHaveAttribute("href", "/?card=todo%3A5");
    await expect(canvasElement.querySelector(".tdock [data-answer]")).toBeNull();
  },
};

const STOPPED = stopOf(9);

/** Later, behind More on a phone, puts a stopped task off for an hour, moves to the next turn, and says when it comes back. */
export const LaterPutsATurnOff = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/?card=blocked:9" },
  parameters: {
    seed: seeded({ desk: deskOf([STOPPED, TODO]), tasks: [{ id: 9, key: "ENG-9", state: "blocked", reason: STOPPED.what }] }),
    server: { "POST /api/snooze": {}, "GET /api/desk": deskOf([TODO]), "GET /api/asks": { asks: [], bands: [], older: { answered: 0, withdrawn: 0 } }, "GET /api/tasks": { tasks: [], older: 0 }, "GET /api/queue": { running: [], waiting: [], asleep: [], up_next: [] }, "GET /api/tasks/9": { id: 9, key: "ENG-9", state: "blocked", runs: [] } },
  },
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    const more = await page.findByRole("button", { name: "More" });
    await later(600);
    // On a phone Later waits behind More, with Cancel task.
    await tap(more);
    const menu = await within(document.body).findByRole("menu");
    await expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["Later, back in 1 h", "Cancel task"]);
    await tap(within(menu).getByRole("menuitem", { name: "Later, back in 1 h" }));
    await waitFor(() => expect(server.sent.find((request) => request.path === "/api/snooze")?.body).toMatchObject({ kind: "blocked", id: 9, for: "1h" }));
    await waitFor(() => expect(canvasElement.querySelector("#card-q")).toHaveTextContent("Renew the staging certificate"));
    await expect(await page.findByText(/is back in 1 h, at \d\d:\d\d\./)).toBeVisible();
  },
};

// A person who once picked Graphite is offered Cobalt above the list, once per device.
const Offered = ({ href }) => {
  const [ready] = useState(() => {
    localStorage.setItem("priory.theme", "graphite");
    localStorage.removeItem("priory.cobalt");
    return true;
  });
  useLayoutEffect(() => () => {
    localStorage.removeItem("priory.theme");
    localStorage.removeItem("priory.cobalt");
  }, []);
  return ready ? <Following href={href} /> : null;
};

/** The Cobalt offer above the list: Try Cobalt switches the theme, and the offer ends. */
export const CobaltOffer = {
  render: ({ href }) => <Offered href={href} />,
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=todo:5" },
  parameters: { seed: seeded({ desk: deskOf([TODO]) }) },
  play: async ({ canvasElement, globals }) => {
    const page = within(canvasElement);
    const offer = await page.findByRole("region", { name: "New look" });
    await tap(within(offer).getByRole("button", { name: "Try Cobalt" }));
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe("cobalt"));
    await expect(page.queryByRole("region", { name: "New look" })).toBeNull();
    pick("theme", globals.theme);
  },
};

/** Autopilot on: one line above the reader, with Turn off at its end. */
export const AutopilotLine = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=todo:5" },
  parameters: { seed: seeded({ desk: deskOf([TODO], { autopilot: { window: 4, since: ago(60), until: new Date(Date.now() + 3 * 3600_000).toISOString(), level: "high", lanes: [], answered: 3, left: 1 } }) }) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByText(/^Autopilot is on until \d\d:\d\d \(high, every lane\)\. It answered 3 and left 1\.$/)).toBeVisible();
    await expect(page.getByRole("button", { name: "Turn off" })).toBeVisible();
  },
};

/** On a phone the autopilot line wraps to two lines, so a touch reads all of it, and pushes the turn down one line at most. */
export const AutopilotLineOnAPhone = {
  ...AutopilotLine,
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement }) => {
    const line = await within(canvasElement).findByText(/^Autopilot is on until/);
    await expect(line.scrollHeight).toBeLessThanOrEqual(line.clientHeight + 1);
    const height = parseFloat(getComputedStyle(line).lineHeight);
    await expect(line.clientHeight).toBeLessThanOrEqual(2 * height + 8);
  },
};

const ASKS = [askOf(1), askOf(2), askOf(3)];
const steps = { args: { href: "/?card=ask:1" }, parameters: { seed: seeded({ desk: deskOf(ASKS.map(itemOf)), asks: ASKS }) } };

/** At 1440 px the dock's first control starts where the turn's text does, not at the reader's edge. */
export const DockAtTheText = {
  ...steps,
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement }) => {
    const title = await within(canvasElement).findByRole("heading", { level: 2, name: /^Which index should task 1/ });
    const first = canvasElement.querySelector(".card .tdock button");
    await waitFor(() => expect(Math.round(first.getBoundingClientRect().left)).toBe(Math.round(title.getBoundingClientRect().left)));
  },
};

/** Next turn by keyboard keeps the focus on Next, so a second Enter steps on again; J from the top bar's Desk link hands the focus to the turn. */
export const StepsKeepTheFocus = {
  ...steps,
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    // The app follows its links as main.jsx does, so Enter on a link stays in the story's page.
    document.addEventListener("click", followLink);
    try {
      await walkSteps(page, step);
    } finally {
      document.removeEventListener("click", followLink);
    }
  },
};
/** The two steps of StepsKeepTheFocus. */
async function walkSteps(page, step) {
  await page.findByRole("heading", { level: 2, name: /task 1 rebuild/ });
  await step("Enter on Next moves on and keeps the focus on Next", async () => {
    page.getByRole("link", { name: "Next turn (J)" }).focus();
    await userEvent.keyboard("{Enter}");
    await page.findByRole("heading", { level: 2, name: /task 2 rebuild/ });
    await waitFor(() => expect(page.getByRole("link", { name: "Next turn (J)" })).toHaveFocus());
  });
  await step("J from the top bar moves the focus to the next turn's title, so Enter acts on no link the page left focused", async () => {
    page.getByRole("link", { name: /^Desk/ }).focus();
    await userEvent.keyboard("j");
    const title = await page.findByRole("heading", { level: 2, name: /task 3 rebuild/ });
    await waitFor(() => expect(title).toHaveFocus());
  });
}

const REPORT = { kind: "report", id: 12, task: 12, key: "ENG-12", what: "notify: PR 7 is green: It waits for its merge gate.", since: ago(20), priority: "info", turn: you("a report"), note: { title: "PR 7 is green", text: "It waits for its merge gate.", source: "notify", key: null, runner: null } };

/** A report reads as Priory's own words, with Read as its act. */
export const Report = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/?card=report:12" },
  parameters: { seed: seeded({ desk: deskOf([REPORT, TODO]) }) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByRole("heading", { name: "PR 7 is green" })).toBeVisible();
    await expect(page.getByText("It waits for its merge gate.")).toBeVisible();
    await expect(page.getByRole("button", { name: "Read" })).toBeVisible();
  },
};

/** A to-do reads as the person's own words, with Done as its act. */
export const Todo = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=todo:5" },
  parameters: { seed: seeded({ desk: deskOf([TODO]) }) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByRole("heading", { name: "Renew the staging certificate" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Done" })).toBeVisible();
  },
};
