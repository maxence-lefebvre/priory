import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { keyOf } from "../queries.js";
import { flows } from "../reads/flows.js";
import { liveRuns } from "../reads/live.js";
import { Work } from "./Work.jsx";

// The floor over seeded reads, whose reads never answer: three machines, one away on an older
// release, a stopped task, asks, a held task, each kind of sentence, and the folds.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const STEP = { plan: "plan", build: "implement", review: "review", land: "open-pr" };
const FLOWS = { workflows: [{ name: "build", steps: [{ id: "plan", agent: "scout" }, { id: "implement", agent: "builder" }, { id: "review", agent: "scribe" }, { id: "open-pr", agent: "porter" }, { id: "approve" }] }] };
const said = (text, source, minutes = 1) => ({ doing: { text, source, time: ago(minutes) } });
const turn = (party, why, minutes, on) => ({ party, why, since: ago(minutes), ...(on ? { on } : {}) });
const card = (id, stage, title, more = {}) => ({
  id, key: `ENG-${id}`, state: "running", workflow: "build", step: STEP[stage], stage, lane: "shop/web", runner: "workstation", title,
  since: ago(id % 40), turn: turn("agent", `${STEP[stage]}, run ${id}`, id % 40), ...more,
});
const ask = (why) => ({ state: "asleep", turn: turn("you", why, 4, { kind: "ask", id: 1, task: null }) });
const remote = (runner, seen) => (task) => ({ ...task, id: undefined, runner, last_seen: ago(seen), hold: "kept" });

const HERE = [
  card(316, "build", "Rebuild the search index", { state: "blocked", turn: turn("you", "I stopped before replacing the index: the test cluster refused the connection.", 18) }),
  card(304, "plan", "Remember our packing rule?", ask("Save the gift slip rule for every order?")),
  card(306, "review", "How often should stock sync retry?", ask("Double the wait after each failed request, up to ten minutes?")),
  card(330, "build", "Ship the VAT number on invoices", { state: "held", turn: turn("you", "held: one deploy a day", 30, { kind: "hold", id: 2, task: null }) }),
  // A hold that waits for a date is the world's turn, so it folds, as By turn puts it under Waiting on the world.
  card(343, "build", "Turn on the winter prices", { state: "held", turn: turn("world", "held: one deploy a day, until 2026-12-29T09:00:00Z", 30, { kind: "hold", id: 3, task: null }) }),
  card(320, "build", "Export invoices as PDF", said("I'm checking how long addresses wrap on the second page.", "message")),
  card(323, "land", "Track returns by parcel", said("Running `gh pr create`", "tool")),
  card(318, "plan", "Offer pickup at checkout for every studio within twenty kilometres of the customer", said("Mapped the three studios that can hand orders over the counter", "progress", 3)),
  card(310, "build", "Restore the cart after sign-in"),
  card(312, "review", "Round discounts per item", said("I'm rounding each line before adding the total.", "message", 14)),
  card(341, "build", "Sync studio opening hours", { state: "queued", band: "now", position: 1, turn: turn("room", "queue position 1", 3) }),
  card(342, "plan", "Split shipments by studio", { state: "asleep", turn: turn("world", "waits on CI: 3 checks pending", 9) }),
];
const LAPTOP = [
  card(308, "plan", "Cap the waitlist per size?", ask("Stop at 50 names per size?")),
  card(319, "build", "When should a saved cart expire?", said("I'd keep carts for 30 days.", "message")),
  card(315, "land", "Fix double charges on refresh", said("Editing `src/checkout/refund.rs`", "tool")),
].map(remote("laptop", 1));
// An older release posts no stage and no doing, and this machine has not heard it for 41 minutes.
const DESKTOP = [
  { key: "ENG-264", runner: "desktop", state: "waiting", workflow: "build", step: "implement", lane: "shop/web", since: ago(41), last_seen: ago(41), hold: "kept", title: "Reindex the product catalog", turn: turn("you", "desktop was last seen 41 min ago; it may still run this task", 41, { kind: "lease" }) },
];
const ENDED = [card(301, "land", "Glaze filter on the catalog", { state: "done", since: ago(90), turn: turn("nobody", "done", 90) })];
const QUEUE = { revision: 3, runner: "workstation", bands: ["now", "later"], waiting: [], ended: [], unheard: ["attic"], up_next: [], lanes: [] };
const BUSY = [...HERE, ...LAPTOP, ...DESKTOP, ...ENDED];

// The cache a story seeded, so a play can change a read as the server's next answer would.
let seededCache = null;
const seeded = (tasks, { queue = QUEUE, picked } = {}) => (cache) => {
  seededCache = cache;
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(flows().queryKey, FLOWS);
  cache.setQueryData(liveRuns().queryKey, { runs: [] });
  cache.setQueryData(keyOf("queue"), queue);
  cache.setQueryData(keyOf("tasks"), { revision: 3, tasks });
  if (picked) cache.setQueryData(["task", picked.id], { ...picked, revision: 3 });
};

export default {
  title: "Work/Floor",
  render: ({ href }) => <Framed href={href}><Work /></Framed>,
  args: { href: "/work" },
  parameters: { layout: "fullscreen", seed: seeded(BUSY) },
};

const cardsOf = (root) => [...root.querySelectorAll(".fcard")];
const settle = () => waitFor(() => expect(document.querySelector(".fcard")).not.toBeNull());
// Each row of each band: the cards at one index of each stage's column, by their tops.
function rowsOf(root) {
  const rows = [];
  for (const band of root.querySelectorAll(".fband")) {
    const tracks = [...band.querySelectorAll(":scope > .ftracks > .ftrack")].map((track) => [...track.querySelectorAll(".fcard")]);
    for (let at = 0; tracks.some((cards) => cards[at]); at += 1) rows.push(tracks.map((cards) => cards[at]).filter(Boolean));
  }
  return rows;
}
const sameHeights = async (root) => {
  for (const row of rowsOf(root)) {
    const heights = new Set(row.map((each) => each.offsetHeight));
    const tops = new Set(row.map((each) => Math.round(each.getBoundingClientRect().top)));
    await expect([...heights].length, `one height in the row of ${row[0].dataset.key}`).toBe(1);
    await expect([...tops].length, `one top in the row of ${row[0].dataset.key}`).toBe(1);
  }
};

const laptop = (viewport) => ({
  globals: { viewport: { value: viewport } },
  play: async ({ canvasElement, step }) => {
    await settle();
    await step("every card in a row has one height and one top, across the stages", () => sameHeights(canvasElement));
    await step("the stopped count jumps to its card and gives it the focus", async () => {
      await userEvent.click(within(canvasElement).getByRole("button", { name: /1 stopped/ }));
      await waitFor(() => expect(document.activeElement?.dataset.key).toBe("316"));
    });
    await step("each card is one stop: Tab goes from card to card, with nothing inside", async () => {
      const cards = cardsOf(canvasElement.querySelector("#work-machine-workstation"));
      await expect(cards.every((each) => !each.querySelector("a, button, input, [tabindex]"))).toBe(true);
      cards[0].focus();
      await userEvent.tab();
      await expect(document.activeElement).toBe(cards[1]);
    });
    await step("the columns are headings, and the agent's own words sit under its name", async () => {
      await expect(within(canvasElement.querySelector("#work-machine-workstation")).getAllByRole("heading", { level: 3 }).map((each) => each.textContent.replace(/\d+$/, ""))).toEqual(["Plan", "Build", "Review", "Land"]);
      const words = canvasElement.querySelector('.fcard[data-key="320"] .cs');
      await expect(words).toHaveClass("agent");
      await expect(words.textContent).toBe("builder says: I'm checking how long addresses wrap on the second page.");
      await expect(canvasElement.querySelector('.fcard[data-key="323"] .cs')).toHaveClass("priory");
      await expect(canvasElement.querySelector('.fcard[data-key="312"] .cs').textContent).toBe("No word for 14 min");
      await expect(canvasElement.querySelector('.fcard[data-key="310"] .cs').textContent).toMatch(/^On implement for \d+ min$/);
    });
    await step("a held task names its reason, and an away machine on an older release gets no stage made up", async () => {
      await expect(canvasElement.querySelector('.fcard[data-key="330"]').textContent).toMatch(/Held.*held: one deploy a day/);
      await expect(canvasElement.querySelector('.fcard[data-key="343"]')).toBeNull();
      const desktop = canvasElement.querySelector("#work-machine-desktop");
      await expect(desktop.querySelector(".fstate").textContent).toMatch(/^away since \d\d:\d\d$/);
      await expect(desktop.querySelector(".nostage").textContent).toMatch(/desktop runs a release that sends no stage/);
      await expect(canvasElement.querySelector("#work-machine-attic .fstate").textContent).toBe("away, never seen alive");
    });
  },
});

/** The busy floor on a 1440 px desktop. */
export const Busy = laptop("desktop");

/** The busy floor at 1280 px, where each card keeps one height. */
export const BusyAt1280 = laptop("wide");

/** On a phone: one machine at a time behind the runner switch, the stages stacked, each card its natural height. */
export const BusyOnAPhone = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, step }) => {
    await settle();
    await step("the switch names each machine, and the floor shows this one", async () => {
      const links = within(canvasElement.querySelector(".fswitch")).getAllByRole("link");
      await expect(links.map((each) => each.textContent)).toEqual(["workstation1", "attic", "desktop", "laptop"]);
      await expect(canvasElement.querySelectorAll(".fband")).toHaveLength(1);
    });
    await step("each card takes its natural height, and shows its whole title", async () => {
      const long = canvasElement.querySelector('.fcard[data-key="318"]');
      const short = canvasElement.querySelector('.fcard[data-key="310"]');
      await expect(long.offsetHeight).toBeGreaterThan(short.offsetHeight);
      await expect(getComputedStyle(long.querySelector(".ct")).webkitLineClamp).toBe("none");
    });
  },
};

/** A picked card opens the reader beside the floor: the turn, Open the task and the acts, each a stop. */
export const Reader = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/work?task=330" },
  parameters: { seed: seeded(BUSY, { picked: HERE[3] }) },
  play: async ({ canvasElement }) => {
    const pane = await within(canvasElement).findByRole("complementary", { name: "Picked task" });
    await within(pane).findByText(/held: one deploy a day/);
    await expect(canvasElement.querySelector('.fcard[data-key="330"]')).toHaveAttribute("aria-current", "true");
    const open = within(pane).getByRole("link", { name: "Open the task" });
    open.focus();
    await userEvent.tab();
    await expect(pane.contains(document.activeElement)).toBe(true);
  },
};

/** A refresh that ends the two cards above it, adds a stopped card, a card and a machine keeps the card a person holds where it was. */
export const RefreshKeepsTheHeldCard = {
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement, step }) => {
    await settle();
    const held = () => canvasElement.querySelector('.fcard[data-key="310"]');
    held().focus();
    const before = held().getBoundingClientRect().top;
    await step("the next read lands while the card has the focus", async () => {
      const more = [
        card(350, "build", "Retry failed invoice emails", { state: "blocked", turn: turn("you", "The mail sandbox refused every send.", 1) }),
        card(351, "build", "Compress product photos", said("Running `pnpm test`", "tool")),
        { ...card(352, "plan", "Price the gift wrap"), id: undefined, runner: "basement", last_seen: ago(1) },
      ];
      seededCache.setQueryData(keyOf("tasks"), { revision: 4, tasks: [...more, ...BUSY.filter((each) => each.id !== 316 && each.id !== 330)] });
      await waitFor(() => expect(canvasElement.querySelector('.fcard[data-key="350"]')).not.toBeNull());
    });
    await step("the held card keeps its place on screen, and the focus", async () => {
      await expect(Math.abs(held().getBoundingClientRect().top - before)).toBeLessThanOrEqual(1);
      await expect(document.activeElement).toBe(held());
    });
  },
};

const queued = Array.from({ length: 50 }, (_, at) => card(400 + at, "build", `Queued task ${at + 1}`, { state: "queued", band: "now", position: at + 1, turn: turn("room", `queue position ${at + 1}`, 2) }));
const running = [card(390, "plan", "Draft the returns policy"), card(391, "build", "Export invoices as CSV"), card(392, "review", "Check the VAT rounding")];

/** 50 queued behind 3 running: the queue folds into one line, and opens to its rows and a way to reorder. */
export const QueueOf50 = {
  globals: { viewport: { value: "desktop" } },
  parameters: { seed: seeded([...running, ...queued], { queue: { ...QUEUE, unheard: [] } }) },
  play: async ({ canvasElement }) => {
    await settle();
    await expect(cardsOf(canvasElement)).toHaveLength(3);
    const fold = within(canvasElement).getByText("Queued and waiting");
    await expect(fold.closest("summary").textContent).toBe("Queued and waiting50");
    await userEvent.click(fold);
    await waitFor(() => expect(canvasElement.querySelectorAll(".frows .trow")).toHaveLength(50));
    await expect(within(canvasElement).getByRole("link", { name: "Reorder in By turn" })).toHaveAttribute("href", "/work?view=turn&group=room");
  },
};

const stages = ["plan", "build", "review", "land"];
const hundred = Array.from({ length: 100 }, (_, at) => card(500 + at, stages[at % 4], `Task ${at + 1} with a title long enough to wrap on a narrow card`, at % 3 ? said("I'm reading the order history before I change it.", "message") : said("Running `cargo test`", "tool")));

/** 100 tasks on one machine: every row still lines up. */
export const HundredTasks = {
  globals: { viewport: { value: "desktop" } },
  parameters: { seed: seeded(hundred, { queue: { ...QUEUE, unheard: [] } }) },
  play: async ({ canvasElement }) => {
    await settle();
    await expect(cardsOf(canvasElement)).toHaveLength(100);
    await sameHeights(canvasElement);
  },
};

/** An idle factory: this machine's band, empty, says so. */
export const EmptyMachine = {
  globals: { viewport: { value: "desktop" } },
  parameters: { seed: seeded([], { queue: { ...QUEUE, unheard: [] } }) },
  play: async ({ canvasElement }) => {
    await within(canvasElement).findByText("Nothing runs here, and nothing waits on you.");
    await expect(canvasElement.querySelector("#work-machine-workstation .fstate").textContent).toBe("0 running");
  },
};

/** An idle factory on a phone. */
export const EmptyOnAPhone = { ...EmptyMachine, globals: { viewport: { value: "phone" } } };
