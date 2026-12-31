import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { letGo, middle, moveTo, pressAt, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { HOLD } from "../hold.js";
import { keyOf } from "../queries.js";
import { liveRuns } from "../reads/live.js";
import { runbooks } from "../reads/runbooks.js";
import { history } from "../router.js";
import { Work, moving } from "./Work.jsx";

// Work By turn over seeded reads, whose reads never answer: each party's tasks with long titles and
// keys, a run gone quiet, a silent machine, an empty factory, a failed read and one still read.
// Floor.stories.jsx holds the floor's.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const turn = (party, why) => ({ party, why, since: ago(5) });
const task = (id, state, more) => ({ id, key: `ENG-${id}`, state, workflow: "implement", step: "implement", lane: "payments", runner: "workstation", since: ago(id % 50), updated_at: ago(id % 50), ...more });
const TASKS = [
  task(240, "running", { title: "Export invoices as PDF", turn: turn("agent", "implement, run 108, 7 min") }),
  task(212, "running", { title: "Retry failed invoice emails with backoff", step: "approve-pr", turn: turn("agent", "implement, run 104, 41 min") }),
  task(239, "ready", { title: "Export invoices as CSV", band: "now", position: 1, turn: turn("room", "woken, waits to run") }),
  task(60, "queued", { key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", workflow: "mutation-cleanup", lane: "ops/reports", title: "Supercalifragilisticexpialidocious-and-then-some-more-without-spaces", band: "now", position: 2, turn: turn("room", "queue position 2") }),
  task(62, "queued", { key: "cli:check-replaced-head", title: "A red check on a replaced head stops the task", band: "later", position: 3, turn: turn("room", "queue position 3") }),
  task(71, "asleep", { key: "github:acme/a-repository-with-a-really-long-name-for-a-phone#41234", title: "Wait for the payments provider's sandbox", lane: "search", turn: turn("world", "waits on CI: 3 checks pending") }),
  task(73, "held", { title: "Ship the VAT number", reason: "until the release", conditions: [{ kind: "after", task: 239 }], turn: turn("you", "held: a person holds it until the release on Tuesday") }),
  task(74, "blocked", { title: "Approve the plan for the search page", step: "approve-plan", turn: turn("you", "Approve the plan for ENG-74?") }),
  { key: "ENG-264", runner: "desktop", state: "waiting", workflow: "implement", step: "implement", lane: "search", since: ago(41), last_seen: ago(41), hold: "kept", generation: 2, title: "Reindex the product catalog", turn: turn("you", "desktop was last seen 41 min ago; it may still run this task") },
  { key: "ENG-262", runner: "laptop", state: "waiting", workflow: "implement", step: "implement", lane: "payments", since: ago(49), last_seen: ago(1), title: "Deploy the rate limiter to staging", turn: turn("you", "on laptop: Deploy to staging?") },
];
const QUEUE = {
  revision: 3,
  bands: ["now", "today", "later"],
  waiting: [],
  ended: [task(201, "done"), task(202, "failed")],
  unheard: [],
  up_next: [{ kind: "queued", task: 239, key: "ENG-239", why: "first in the queue", at: ago(0) }, { kind: "schedule", trigger: "bonjour", why: "the morning report", at: ago(-600) }],
  lanes: [{ lane: "payments", running: 2, cap: 2, max_running: 2, window: null, max_running_outside: null }],
};
const RUNS = { runs: [
  { run: 108, task: 240, key: "ENG-240", step: "implement", started: ago(7), usual_ms: 8 * 60_000, tail: { line: "cargo test -p invoices: 41 passed, 0 failed" } },
  { run: 104, task: 212, key: "ENG-212", step: "implement", started: ago(41), signaled: ago(36), usual_ms: 6 * 60_000, tail: { line: "waiting for the mail sandbox to answer" } },
] };

const seeded = (tasks, { error, queue = QUEUE } = {}) => (cache) => {
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(runbooks().queryKey, { runbooks: [] });
  cache.setQueryData(liveRuns().queryKey, RUNS);
  if (queue) cache.setQueryData(keyOf("queue"), queue);
  if (error) cache.getQueryCache().build(cache, { queryKey: keyOf("tasks") }).setState({ status: "error", error, data: undefined });
  else if (tasks) cache.setQueryData(keyOf("tasks"), { revision: 3, tasks });
  const picked = tasks?.find((each) => each.id === 73);
  if (picked) cache.setQueryData(["task", 73], { ...picked, revision: 3 });
};

export default {
  title: "Work",
  render: ({ href }) => <Framed href={href}><Work /></Framed>,
  args: { href: "/work?view=turn" },
  parameters: { layout: "fullscreen", seed: seeded(TASKS) },
};

/** By turn: each party's column, a run gone quiet with both spans, and the queue's bands. */
export const ByTurn = {};

/** A held task picked: its turn, its conditions and its acts in the reader. */
export const Picked = { args: { href: "/work?view=turn&task=73" } };

const LONG = "Ship the VAT number on every invoice, credit note and receipt that leaves the payments service";
/** The reader's title stops short of Close, and Esc closes the reader with the focus on the page itself. */
export const PickedEsc = {
  args: { href: "/work?view=turn&task=73" },
  globals: { viewport: { value: "wide" } },
  parameters: { seed: seeded(TASKS.map((each) => (each.id === 73 ? { ...each, title: LONG } : each))) },
  play: async ({ canvasElement }) => {
    const pane = await waitFor(() => {
      const found = canvasElement.querySelector(".wpane h1");
      expect(found?.textContent).toBe(LONG);
      return found.closest(".wpane");
    });
    const close = pane.querySelector(".wclose").getBoundingClientRect();
    for (const line of pane.querySelectorAll(".ask.task > *")) {
      const box = line.getBoundingClientRect();
      const below = box.top >= close.bottom || box.bottom <= close.top;
      await expect(below || box.right <= close.left).toBe(true);
    }
    history.replace("/work?view=turn&task=73");
    document.activeElement?.blur?.();
    await expect(document.activeElement).toBe(document.body);
    await userEvent.keyboard("{Escape}");
    // The story's frame keeps its address, so the close shows in the router's.
    await waitFor(() => expect(new URLSearchParams(history.location.search).get("task")).toBeNull());
  },
};

// The world's tasks by kind: one of each, two on one pull request, and a date's fold that a tap opens.
const held = (id, title, condition, more = {}) => task(id, "held", { title, conditions: [{ id, until: null, task: null, resource: null, met: null, met_as: null, ...condition }], turn: { ...turn("world", more.why ?? "held"), on: { kind: "hold", id, task: null } }, ...more });
const WORLD = [
  ...TASKS,
  held(80, "Compare the signup errors after the fix", { kind: "time", until: ago(-180) }, { why: `held: check of ENG-79, until ${ago(-180)}` }),
  held(81, "Move the cart to the new prices", { kind: "merge", resource: "github:acme/shop#212" }, { why: "held: needs the price table, waits for acme/shop#212 to merge" }),
  held(82, "Drop the old price cache", { kind: "merge", resource: "github:acme/shop#212" }, { why: "waits for acme/shop#212 to merge" }),
  held(83, "Check the error rate after the release", { kind: "deploy", resource: "github:acme/shop@deploy:production" }, { why: "held: check of ENG-78, waits for its commit to be live in production" }),
];
/** Waiting on the world by kind: each kind folds, pull requests start open, and a tap opens a date's fold with its date first. */
export const WorldByKind = {
  parameters: { seed: seeded(WORLD) },
  play: async ({ canvasElement }) => {
    const world = await waitFor(() => {
      const found = canvasElement.querySelector("#work-world");
      expect(found?.querySelector(".wpull")?.textContent).toContain("acme/shop#212");
      return found;
    });
    await expect(within(world).getByText("2 wait on it")).toBeVisible();
    const dates = [...world.querySelectorAll(".wkind")].find((fold) => fold.textContent.startsWith("For a date"));
    await expect(dates.open).toBe(false);
    await expect(dates.querySelector(".wkh")).toBeVisible();
    await tap(dates.querySelector("summary"));
    await waitFor(() => expect(within(dates).getByText("Compare the signup errors after the fix")).toBeVisible());
    await expect(dates.querySelector(".trow .meta > time")).not.toBeNull();
    await tap(dates.querySelector("summary"));
    await waitFor(() => expect(dates.querySelector(".trow")).toBeNull());
  },
};

export const Empty = { parameters: { seed: seeded([], { queue: { ...QUEUE, ended: [], up_next: [], lanes: [] } }) } };

export const Failed = { parameters: { seed: seeded(null, { error: Object.assign(new Error("/api/tasks answered 503"), { status: 503, path: "/api/tasks" }) }) } };

/** A read that has not answered yet. */
export const Slow = { parameters: { seed: seeded(null, { queue: null }) } };

// A fault a browser review found: a drag across bands crashed the page on the drop. The row moves
// into the band under the pointer while it is carried, and the drop sends the move.
const firstIn = (canvas, band) => canvas.querySelector(`#work-room [role=list][aria-label="Band ${band}"] [role=listitem]:not([hidden])`);
// A point on a row's own surface, left of its links.
const grip = (row, down = 20) => ({ x: row.getBoundingClientRect().x + 80, y: row.getBoundingClientRect().y + down });

export const DragIntoAnotherBand = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: { "POST /api/tasks/62/move": { ok: true } } },
  play: async ({ canvasElement, server, step }) => {
    await step("the row of Band later is held, then carried over Band now", async () => {
      await waitFor(() => expect(firstIn(canvasElement, "later")).not.toBeNull());
      const row = firstIn(canvasElement, "later");
      await expect(row.dataset.taskId).toBe("62");
      await pressAt(grip(row));
      // The hold before a drag is the product's own timer: one as long, set after it, ends after it.
      await new Promise((done) => setTimeout(done, HOLD));
      await moveTo(grip(firstIn(canvasElement, "now"), 12));
      await waitFor(() => expect(canvasElement.querySelector('#work-room [data-task-id="62"]').closest("[role=list]")).toHaveAttribute("aria-label", "Band now"));
    });
    await step("the drop sends the move into Band now, and the page stays drawn", async () => {
      await letGo();
      await waitFor(() => expect(server.sent.filter((request) => request.method === "POST")).toHaveLength(1));
      await expect(server.sent.find((request) => request.method === "POST").body.band).toBe("now");
      // React draws the row in its new band once the drop settles.
      await waitFor(() => expect(canvasElement.querySelector('#work-room [data-task-id="62"]')).toHaveAttribute("data-band", "now"));
      // The story ends once dnd-kit's drop has ended: a provider unmounted mid-drop goes idle during React's cleanup.
      await waitFor(() => expect(document.querySelector("[data-dnd-dragging], [data-dnd-dropping], [data-dnd-placeholder]")).toBeNull());
    });
  },
};

// Move and the facet chips are menus: a tap opens one inside the screen, arrow keys walk it, Esc and
// a tap outside close it and give the focus back to its button, and the tap outside presses no row.
const menuOf = () => within(document.body).findByRole("menu");
const closed = () => waitFor(() => expect(within(document.body).queryByRole("menu")).toBeNull());
const inside = (element) => {
  const box = element.getBoundingClientRect();
  return box.left >= 0 && box.top >= 0 && box.right <= innerWidth && box.bottom <= innerHeight;
};
const posts = (server) => server.sent.filter((request) => request.method === "POST").map((request) => request.path);
// Rows off screen draw late, so a control scrolled to keeps moving until the rows around it drew, and
// the story's frame may still be taking its size: wait until both hold still and a tap at its middle lands on it.
const still = async (element) => {
  await document.fonts.ready;
  let last = "";
  await waitFor(async () => {
    await new Promise(requestAnimationFrame);
    const now = JSON.stringify([element.getBoundingClientRect(), frameElement?.getBoundingClientRect()]);
    const same = now === last;
    last = now;
    const { x, y } = middle(element);
    await expect(same && element.contains(document.elementFromPoint(x, y))).toBe(true);
  });
};
const menuStory = (viewport) => ({
  globals: { viewport: { value: viewport } },
  // The page's Move state outlives a story, as it outlives a page.
  beforeEach: () => moving.set({ busy: null, notices: new Map(), open: null, pending: null, seen: null }),
  parameters: { server: { "POST /api/tasks/239/move": [late({}), fail(409, { error: "refused by the check" })] } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const move = await page.findByRole("button", { name: "Move ENG-239" });
    const address = location.pathname;
    move.scrollIntoView({ block: "center" });
    await still(move);
    await expect(move).toHaveAttribute("aria-haspopup", "menu");
    await step("a tap opens Move inside the screen", async () => {
      await tap(move);
      const menu = await menuOf();
      await expect(move).toHaveAttribute("aria-expanded", "true");
      await waitFor(() => expect(inside(menu)).toBe(true));
    });
    await step("a tap outside, on another row, closes it and opens no row", async () => {
      // The row's left edge, clear of the menu, which opens leftwards from Move.
      await tap({ x: 20, y: middle(move.closest(".row")).y });
      await closed();
      await expect(location.pathname).toBe(address);
    });
    await step("from the keyboard, the arrow keys walk its moves and Esc gives the focus back", async () => {
      move.focus();
      await userEvent.keyboard("{Enter}");
      const items = within(await menuOf()).getAllByRole("menuitem");
      await waitFor(() => expect(items[0]).toHaveFocus());
      await userEvent.keyboard("{ArrowDown}");
      await waitFor(() => expect(items[1]).toHaveFocus());
      await userEvent.keyboard("{Escape}");
      await closed();
      await waitFor(() => expect(move).toHaveFocus());
    });
    await step("a move closes the menu at once and Move stays busy until the late reply", async () => {
      await tap(move);
      await tap(within(await menuOf()).getAllByRole("menuitem")[0]);
      await closed();
      await waitFor(() => expect(move).toHaveAttribute("aria-busy", "true"));
      await expect(posts(server)).toEqual(["/api/tasks/239/move"]);
      server.release();
      await waitFor(() => expect(move).not.toHaveAttribute("aria-busy"));
    });
    await step("a refused move says why under its row", async () => {
      await tap(move);
      await tap(within(await menuOf()).getAllByRole("menuitem")[0]);
      await waitFor(() => expect(canvasElement.querySelector("#work-room .note.warn")).not.toBeNull());
    });
    await step("a facet chip opens its values with their counts, each link keeping the view", async () => {
      const fold = canvasElement.querySelector(".ffold:not([open]) > summary");
      if (fold) {
        fold.scrollIntoView({ block: "center" });
        await still(fold);
        await tap(fold);
      }
      const runner = await page.findByRole("button", { name: "Filter by runner" });
      runner.scrollIntoView({ block: "center" });
      await still(runner);
      await tap(runner);
      const menu = await menuOf();
      await waitFor(() => expect(inside(menu)).toBe(true));
      await expect(within(menu).getByRole("menuitem", { name: /laptop/ })).toHaveAttribute("href", "/work?view=turn&runner=laptop");
      await userEvent.keyboard("{Escape}");
      await closed();
      await waitFor(() => expect(runner).toHaveFocus());
    });
  },
});

/** Move and a facet on a phone. */
export const MenusOnAPhone = menuStory("phone");

/** Move and a facet above a phone's keyboard, with half the height. */
export const MenusAboveTheKeyboard = menuStory("keyboard");

/** Move and a facet on a desktop, where the last chip sits at the panel's right edge. */
export const MenusOnADesktop = menuStory("desktop");
