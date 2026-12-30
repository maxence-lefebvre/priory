import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { later, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { useSize } from "../hooks/useScreen.js";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
import { history as address, followLink } from "../router.js";
import { DeskDrawer, DeskList, DeskPage, deskKey } from "./Desk.jsx";
import { resort } from "./deck.js";
import { seedFlows } from "../.storybook/factory.js";

// The Desk as a watch (docs/design/desk-alerts.md, slices 18 to 20): three plans at one step as one
// group row, the pause and a spend cap holding tasks, a failing source holding two waits, what the
// lead can take, and what was answered for the person while away.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const you = (why) => ({ party: "you", why });
const ask = (id, fields) => ({ id, task: id, key: `ENG-${id}`, step: "implement", state: "open", revision: 1, since: ago(id), options: ["yes", "no"], dismissable: true, ...fields });
const PLANS = [
  ask(41, { step: "approve-plan", since: ago(64), question: "Approve the plan for returns in order history?", options: ["approve", "ask for changes"], recommendation: "approve", rationale: "It reuses the order page and adds one table.", confidence: "high", approves_plan: true }),
  ask(42, { step: "approve-plan", since: ago(31), question: "Approve the plan to split shipments by studio?", options: ["approve", "ask for changes"], recommendation: "approve", rationale: "Two studios ship from one address, which the plan treats as one.", confidence: "medium", approves_plan: true }),
  ask(43, { step: "approve-plan", since: ago(12), question: "Approve the plan for gift card balance?", options: ["approve", "ask for changes"], recommendation: "approve", rationale: "The provider already returns the balance.", confidence: "high", approves_plan: true }),
];
const ASKS = [
  ask(31, { step: "merge", since: ago(52), question: "Merge Add labels to glaze samples?", options: ["merge #279", "hold"], recommendation: "merge #279", rationale: "CI is green and the diff only adds label text.", confidence: "high" }),
  ...PLANS,
  ask(51, { since: ago(120), question: "Keep old collection links?", options: ["redirect", "keep both", "drop them"], recommendation: "redirect", rationale: "Old links still get 212 visits a week.", confidence: "high" }),
  ask(52, { since: ago(90), question: "How often should stock sync retry?", options: ["exponential, capped at 10 min", "every minute"], recommendation: "exponential, capped at 10 min", rationale: "The supplier limits us to 60 calls an hour.", confidence: "medium" }),
  ask(53, { since: ago(60), question: "Cap the waitlist per size?", options: ["cap at 50", "no cap"], recommendation: "cap at 50", rationale: "I found no data on waitlist sizes, so 50 is a guess.", confidence: "low" }),
  ask(54, { since: ago(37), question: "Round discounts per item or per order?", options: ["per item", "per order"], recommendation: "per item" }),
  ask(61, { since: ago(80), question: "Which image ratio for tile photos?", options: ["4:5", "1:1"], recommendation: "4:5", confidence: "high", routed_to: "foreman" }),
];
const LEADS = { 31: [null, "it lets an irreversible step run, so a person answers"], 53: ["foreman", "its agent asked it at low confidence, so a person answers"] };
const asked = (each) => ({ kind: "ask", id: each.id, task: each.task, key: each.key, step: each.step, what: each.question, question: each.question, since: each.since, priority: "warning", confidence: each.confidence ?? null, why: "it waits on a person", turn: you("an ask waits"), lead: LEADS[each.id]?.[0] === undefined ? "foreman" : LEADS[each.id][0], lead_refusal: LEADS[each.id]?.[1] ?? null, mark: `m${each.id}` });
const STOPPED = { kind: "blocked", id: 7, task: 7, key: "ENG-227", step: "implement", what: "Two glazes share the code CUP-12", priority: "alarm", why: "work stopped and waits on a person", since: ago(42), turn: you("blocked"), mark: "m7" };
const WAITS = [{ kind: "ask", id: 21, task: 21, key: "ENG-305", what: "No CI event for 30 min on Show stock per size" }, { kind: "ask", id: 22, task: 22, key: "ENG-309", what: "No CI event for 30 min on Print packing labels" }];
const SOURCE = { kind: "report", id: 12, task: null, title: "The intake fails to poll github", what: "The intake on desktop fails to poll github: acme/shop since 09:12: 401 bad credentials.", priority: "alarm", why: "work stopped and waits on a person", since: ago(70), turn: you("a report"), folded: WAITS, mark: "m12", acknowledged_by: "ines", acknowledged_at: ago(40) };
const HELD = { kind: "held", id: 9, task: 9, key: "ENG-290", what: "Held by you: wait for the provider contract", priority: "caution", since: ago(180), turn: you("held") };
const READ = { kind: "report", id: 14, task: null, title: "Weekly stock report", what: "14 items are under 5 in stock.", priority: "info", since: ago(300), turn: you("a report") };
const queued = (id, title) => ({ kind: "queue", id, task: id, key: `ENG-${id}`, what: title });
const PAUSE = { line: `paused since ${ago(35).slice(0, 19)}Z until ${new Date(Date.now() + 3 * 3600_000).toISOString().slice(0, 19)}Z: moving the till database`, until: new Date(Date.now() + 3 * 3600_000).toISOString(), folded: [queued(330, "Show delivery dates on the cart"), queued(331, "Add a size guide for bowls"), queued(332, "Email when a glaze is back")] };
const CAP = { cap: "lane:shop/orders.day", line: "spend cap reached: lane shop/orders spent $12.40 of its day cap of $10.00; its new runs wait for the next day", folded: [queued(327, "Refund a single line of an order"), queued(328, "Show the tracking link in order history")] };
const TURNS = [STOPPED, SOURCE, ...ASKS.filter((each) => !each.routed_to).map(asked), HELD, READ];
const ROUTED = { ...asked(ASKS.at(-1)), routed_to: "foreman", turn: { party: "agent", why: "with lead foreman" } };
const AGGREGATE = { kind: "aggregate", priority: "warning", workflow: "implement", step: "approve-plan", count: 3, title: "3 plans wait at approve-plan", since: PLANS[0].since, members: PLANS.map((each) => each.id), questions: PLANS.map((each) => each.question) };
const deskOf = (more = {}) => ({ revision: 4, counts: { asleep: 2 }, items: [...TURNS, ROUTED, ...PAUSE.folded, ...CAP.folded], ranked: [...TURNS, ROUTED], next: null, aggregates: [AGGREGATE], pause: PAUSE, spend_caps: [CAP], log: null, returned: [], quiet_until: null, ...more });
const TASKS = [
  { id: 7, key: "ENG-227", title: "Import winter stock", state: "blocked", repo: "acme/shop", reason: "Two glazes share the code CUP-12" },
  ...[330, 331, 332, 327, 328].map((id) => ({ id, key: `ENG-${id}`, state: "queued", repo: "acme/shop" })),
];
const READS = [...PLANS.map((each) => ({ id: each.task, key: each.key, state: "asked", repo: "acme/shop", runs: [{ id: each.id * 10, step: "approve-plan", agent: "scout" }] })), ...[31, 51, 52, 53, 54].map((id) => ({ id, key: `ENG-${id}`, state: "asked", repo: "acme/shop", runs: [{ id: id * 10, step: "implement", agent: "builder" }] }))];
const hour = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const AWAY = {
  since: Date.now() - 160 * 60_000, visit: hour(160), more: false, next: null, revision: 1, spend: { usd: 14.2, caps: [] }, failed: 1,
  failures: [{ kind: "failed", at: hour(18), task: 7, key: "ENG-227", line: "Two glazes share the code CUP-12", times: 1, state: "blocked" }],
  items: [
    { kind: "autopilot", at: hour(30), task: 71, key: "ENG-271", ask: 71, answer: "small box", by: "autopilot", why: "confidence high, at or above the level high", overturn_refusal: null, line: "Use the small box for two mugs?" },
    { kind: "autopilot", at: hour(50), task: 72, key: "ENG-272", ask: 72, answer: "winter kiln", by: "autopilot", why: "confidence high, at or above the level high", overturn_refusal: "it was overturned once already", line: "Name the winter collection page?" },
    { kind: "auto", at: hour(70), task: 73, key: "ENG-273", ask: 73, answer: "S to XL", by: "auto", why: null, overturn_refusal: null, line: "Sort sizes S to XL or XL to S?" },
    { kind: "lead", at: hour(90), task: 74, key: "ENG-274", ask: 74, answer: "30 days", by: "agent:foreman", why: null, overturn_refusal: null, line: "Keep draft orders for 30 days?" },
    { kind: "merge", at: hour(100), task: null, key: null, pull_request: "acme/shop#274", line: "acme/shop#274 merged: Show stock per size" },
  ],
};

const seeded = (desk, away = AWAY) => (cache) => {
  seedFlows(cache);
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), desk);
  cache.setQueryData(keyOf("asks"), { asks: ASKS, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), { runner: "desktop", running: [], waiting: [], asleep: [], up_next: [] });
  cache.setQueryData(keyOf("tasks"), { tasks: TASKS, older: 0 });
  for (const read of READS) cache.setQueryData(["task", read.id], read);
  cache.setQueryData(history(null).queryKey, { pages: [away], pageParams: [null] });
};
const reads = (desk) => ({ "GET /api/desk": desk, "GET /api/asks": { asks: ASKS, bands: [], older: { answered: 0, withdrawn: 0 } }, "GET /api/queue": { running: [], waiting: [], asleep: [], up_next: [] }, "GET /api/tasks": { tasks: TASKS, older: 0 }, "GET /api/history": AWAY });

const Deck = () => (useSize() === "compact" ? <DeskPage /> : <><DeskList /><DeskDrawer /></>);
// The Desk's keys, never inside a field, as shortcuts.js hands them over.
const keys = (event) => { if (!event.target?.closest?.("input, textarea, select, [contenteditable]")) deskKey(event); };

// The Desk at `href`, following the router and the app's links as the person moves, with the Desk's keys.
const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(`${location.pathname}${new URL(href, "http://here").search}`);
    const stop = address.subscribe(() => setAt(`/${address.location.search}`));
    document.addEventListener("keydown", keys);
    document.addEventListener("click", followLink);
    return () => {
      stop();
      document.removeEventListener("keydown", keys);
      document.removeEventListener("click", followLink);
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><Deck /></Framed>;
};

export default {
  title: "Desk/Watch",
  render: ({ href }) => <Following href={href} />,
  args: { href: "/?card=group%3Aimplement%2Fapprove-plan" },
  parameters: { layout: "fullscreen", seed: seeded(deskOf()) },
};

const rowTitles = (canvas) => [...canvas.querySelectorAll(".desklist .turnrow .ti")].map((title) => title.textContent);

/** The three plans are one row; X unfolds them under it, and the group's page opens each plan, with no approve of its own. */
export const Group = {
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "3 plans wait at approve-plan" });
    await step("one row stands for the three plans, with its count", async () => {
      await expect(rowTitles(canvasElement)).toContain("3 plans wait at approve-plan");
      await expect(rowTitles(canvasElement)).not.toContain(PLANS[1].question);
    });
    await step("X unfolds them under it, and X again folds them", async () => {
      await later(600);
      await userEvent.keyboard("x");
      await waitFor(() => expect(rowTitles(canvasElement)).toContain(PLANS[1].question));
      await userEvent.keyboard("x");
      await waitFor(() => expect(rowTitles(canvasElement)).not.toContain(PLANS[1].question));
    });
    await step("each plan opens its own ask, and nothing here approves one", async () => {
      await expect(page.queryByRole("button", { name: /approve/i })).toBeNull();
      await expect(page.getAllByRole("link", { name: "Read the plan" })).toHaveLength(3);
      await expect(page.getAllByText("scout").length).toBeGreaterThan(0);
    });
  },
};

/** A phone: the group's page fills the screen, its plans stack, and its dock keeps one row, with no key hint on touch. */
export const GroupAt390 = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    const hand = await page.findByRole("button", { name: "Hand all 3 to foreman" });
    const first = page.getByRole("link", { name: "First plan" });
    await expect(Math.round(hand.getBoundingClientRect().top)).toBe(Math.round(first.getBoundingClientRect().top));
  },
};

/** The pause holds three tasks: its row in Limits, its page with what waits and what clears it. */
export const Cause = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=cause%3Apause" },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: /^Paused until \d\d:\d\d: moving the till database$/ });
    await expect(page.getByText(/^Paused since \d\d:\d\d until \d\d:\d\d: moving the till database\.$/)).toBeVisible();
    await step("the page lists what waits and says what clears it", async () => {
      await expect(page.getByText("3 tasks wait under it", { selector: "h3" })).toBeVisible();
      await expect(page.getByText(/^The pause ends at \d\d:\d\d\. Each task then starts in its place/)).toBeVisible();
    });
    await step("its chevron unfolds what waits under it in the list", async () => {
      const chevron = page.getByRole("button", { name: /^Unfold what waits under Paused/ });
      chevron.scrollIntoView({ block: "center" });
      await tap(chevron);
      await waitFor(() => expect(canvasElement.querySelectorAll(".desklist .fline")).toHaveLength(3));
    });
    await step("the page's lines start at the text's edge and take its width", async () => {
      const text = canvasElement.querySelector(".deck .rtext").getBoundingClientRect();
      const line = canvasElement.querySelector(".deck .rtext .fline").getBoundingClientRect();
      await expect([Math.round(line.left), Math.round(line.width)]).toEqual([Math.round(text.left), Math.round(text.width)]);
    });
    await step("no banner repeats the pause above the reader", async () => {
      await expect(canvasElement.querySelector(".deck .banner")).toBeNull();
    });
  },
};

/** The pause cleared: its row says what came back, and its page names each, linking to it. */
export const CauseCleared = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=cause%3Apause" },
  parameters: { seed: seeded(deskOf({ pause: null, returned: [{ cause: "pause", line: "paused since 2026-12-28T10:25:00Z: moving the till database", at: ago(3), items: [{ kind: "ask", id: 52, task: 52 }] }] })) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await page.findByText("1 came back", { selector: "h3" });
    await expect(within(canvasElement.querySelector(".deck")).getByRole("link", { name: /How often should stock sync retry\?/ })).toBeVisible();
  },
};

// What the lead can take, with the server's reply to a hand-over of several.
const handing = (reply) => ({
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=lead%3Aall" },
  parameters: { server: { ...reads(deskOf()), "POST /api/handovers": reply, "DELETE /api/asks/*": { ok: "withdrawn" } } },
});

/** Four asks the lead takes, ticked but the one with no confidence; the low one stays, with the daemon's reason. One press hands the ticked ones, held with one Undo. */
export const Hand = {
  ...handing(late({ handed: [{ id: 41, ok: "handed" }, { id: 42, ok: "handed" }, { id: 43, ok: "handed" }, { id: 51, ok: "handed" }, { id: 52, ok: "handed" }], refused: [], unknown: [], unsent: [] })),
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "What foreman can take" });
    const button = page.getByRole("button", { name: "Hand 5 to foreman" });
    await step("a tick per ask, unticked with no confidence, and the reasons of those that stay", async () => {
      await expect(page.getAllByRole("checkbox")).toHaveLength(6);
      await expect(page.getByRole("checkbox", { name: /Round discounts/ })).not.toBeChecked();
      await expect(page.getByText("Only you answer: its agent asked it at low confidence, so a person answers.")).toBeVisible();
    });
    await step("a double tap sends one hand-over, and the reply names what went", async () => {
      await later(600);
      await tap(button);
      await tap(button);
      server.release();
      await page.findByText("Handed 5 to foreman.");
      await expect(server.sent.filter((request) => request.path === "/api/handovers")).toHaveLength(1);
      await expect(server.sent.find((request) => request.path === "/api/handovers").body.asks.map((each) => each.id)).toEqual([41, 42, 43, 51, 52]);
    });
    await step("one strip holds them all, with Undo", async () => {
      await waitFor(() => expect(canvasElement.querySelector(".dstrip [data-held]")?.textContent).toMatch(/^Handed to foreman 5 asks\. Applies in \d s\./));
    });
  },
};

/** A failure halfway: the reply names the asks that went, those the daemon refused and why, and those not sent. */
export const HandHalfway = {
  ...handing({ handed: [{ id: 41, ok: "handed" }, { id: 42, ok: "handed" }], refused: [{ id: 43, status: 409, error: "ask 43 moved to revision 2" }], unknown: [], unsent: [51, 52] }),
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await later(600);
    await tap(await page.findByRole("button", { name: "Hand 5 to foreman" }));
    await page.findByText(/^Handed 2 of 5 to foreman\. Not handed: “Approve the plan for gift card balance\?”, ask 43 moved to revision 2\. Not sent, since the daemon did not answer: “Keep old collection links\?”, “How often should stock sync retry\?”\.$/);
  },
};

/** Offline, the hand-over sends nothing and says to reconnect. */
export const HandOffline = {
  ...handing({}),
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "What foreman can take" });
    globalThis.dispatchEvent(new Event("offline"));
    await page.findByText("Reconnect to hand over.");
    await tap(page.getByRole("button", { name: "Hand 5 to foreman" }));
    await expect(server.sent.some((request) => request.path === "/api/handovers")).toBe(false);
    globalThis.dispatchEvent(new Event("online"));
  },
};

/** H hands the open ask to its lead, held with an Undo; a refused one says why and moves nothing. */
export const HandOne = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask%3A51" },
  parameters: { server: { ...reads(deskOf()), "POST /api/asks/51/handover": fail(409, { error: "ask 51 moved to revision 2" }) } },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Keep old collection links?" });
    await step("the refusal shows under the dock and the ask stays open", async () => {
      await later(600);
      await userEvent.keyboard("h");
      await page.findByText("Not handed over: ask 51 moved to revision 2.");
      await expect(page.getByRole("heading", { name: "Keep old collection links?" })).toBeVisible();
    });
  },
};

/** An ask with the lead: its row is under With foreman, it can still be answered, and Take back takes it back. */
export const WithLead = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask%3A61" },
  parameters: { server: { ...reads(deskOf()), "POST /api/asks/61/takeback": { ok: "taken back" } } },
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Which image ratio for tile photos?" });
    await expect(within(page.getByRole("region", { name: "With the lead" })).getByRole("link", { name: /Which image ratio/ })).toBeVisible();
    await later(600);
    await tap(page.getByRole("button", { name: "Take back from foreman" }));
    await waitFor(() => expect(server.sent.some((request) => request.path === "/api/asks/61/takeback")).toBe(true));
  },
};

/** While away: what autopilot, an auto level and the lead answered, by whom, with Overturn where the server still takes one. */
export const Away = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=away%3Asince" },
  parameters: { server: { ...reads(deskOf()), "POST /api/asks/71/overturn": { ok: "overturned" }, "POST /api/asks/73/overturn": fail(422, { error: "ask 73 was answered by a person since" }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "While you were away" });
    await step("each answer says who gave it, and one already overturned has no Overturn", async () => {
      await expect(page.getAllByRole("button", { name: "Overturn" })).toHaveLength(3);
      await expect(page.getByText(/It was overturned once already\./)).toBeVisible();
    });
    await step("Overturn takes words and a second press", async () => {
      await later(600);
      await tap(page.getAllByRole("button", { name: "Overturn" })[0]);
      await userEvent.keyboard("Use the medium box: mugs chip in the small one.");
      await tap(within(canvasElement.querySelector(".overturn")).getByRole("button", { name: "Overturn" }));
      await page.findByText("Overturned. Its task hears your words.");
    });
    await step("a refused overturn says the server's sentence", async () => {
      const row = page.getByText("Sort sizes S to XL or XL to S?").closest("li");
      row.scrollIntoView({ block: "center" });
      await tap(within(row).getByRole("button", { name: "Overturn" }));
      await userEvent.keyboard("XL first.");
      await tap(within(row).getByRole("button", { name: "Overturn" }));
      await waitFor(() => expect(server.sent.filter((request) => request.method === "POST").map((request) => `${request.path} ${request.body?.text}`)).toEqual(["/api/asks/71/overturn Use the medium box: mugs chip in the small one.", "/api/asks/73/overturn XL first."]));
      await page.findByText("Not overturned: ask 73 was answered by a person since.");
    });
  },
};

/** The list at 1440 px: the away and lead rows above the bands, the causes in Limits, the group in Decide. */
export const Watch = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=blocked%3A7" },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await page.findByRole("link", { name: /4 asks answered for you while away/ });
    await expect(page.getByRole("link", { name: /foreman can take 6/ })).toBeVisible();
    await expect(page.getByText("Holding work, not a turn")).toBeVisible();
  },
};

export const WatchAt1280 = { ...Watch, globals: { viewport: { value: "wide" } } };
export const WatchAt768 = { ...Watch, globals: { viewport: { value: "tablet" } } };
/** A phone lands on the list, whose rows above the bands come first. */
export const WatchAt390 = { globals: { viewport: { value: "phone" } }, args: { href: "/" } };

/** An ask answered on another device while open: the reader says so and offers the next turn. */
export const AnsweredElsewhere = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=ask%3A54" },
  parameters: { server: { ...reads(deskOf({ items: deskOf().items.filter((item) => item.id !== 54), ranked: deskOf().ranked.filter((item) => item.id !== 54) })), "GET /api/asks": { asks: ASKS.map((each) => (each.id === 54 ? { ...each, state: "answered", answer: "per item", answered_by: "serve", answered_at: ago(1) } : each)), bands: [], older: { answered: 0, withdrawn: 0 } } } },
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Round discounts per item or per order?" });
    server.refresh();
    await page.findByText("Answered: per item.");
  },
};

// A fourth plan, at high confidence, that comes in while a page is open.
const LATE = ask(44, { step: "approve-plan", since: ago(1), question: "Approve the plan for a kiln calendar?", options: ["approve", "ask for changes"], recommendation: "approve", rationale: "It reuses the date picker.", confidence: "high", approves_plan: true });
const LATER_DESK = deskOf({ items: [...deskOf().items, asked(LATE)], ranked: [...deskOf().ranked, asked(LATE)], aggregates: [{ ...AGGREGATE, count: 4, members: [...AGGREGATE.members, 44], questions: [...AGGREGATE.questions, LATE.question] }] });
const LATER_READS = { ...reads(LATER_DESK), "GET /api/asks": { asks: [...ASKS, LATE], bands: [], older: { answered: 0, withdrawn: 0 } }, "POST /api/handovers": { handed: [], refused: [], unknown: [], unsent: [] } };
const handedIds = (server) => server.sent.find((request) => request.path === "/api/handovers")?.body.asks.map((each) => each.id);

/** An ask that comes in while the lead's page is open waits below the line, unticked whatever its confidence, and the press hands only what was ticked. */
export const HandLeavesALateAsk = {
  globals: { viewport: { value: "desktop" } },
  args: { href: "/?card=lead%3Aall" },
  parameters: { server: LATER_READS },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "What foreman can take" });
    server.refresh();
    await step("the late ask is drawn below the line, unticked", async () => {
      await expect(await page.findByRole("checkbox", { name: /kiln calendar/ })).not.toBeChecked();
      await expect(page.getByText("1 ask came in since you opened this page.")).toBeVisible();
    });
    await step("Hand counts and sends only the ticked ones", async () => {
      await later(600);
      await tap(page.getByRole("button", { name: "Hand 5 to foreman" }));
      await waitFor(() => expect(handedIds(server)).toEqual([41, 42, 43, 51, 52]));
    });
  },
};

/** A plan that joins the group while its page is open is listed below the line, and Hand all hands only the plans the page first drew. */
export const GroupLeavesALatePlan = {
  globals: { viewport: { value: "desktop" } },
  parameters: { server: LATER_READS },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "3 plans wait at approve-plan" });
    // The person's own act takes the server's order again, so the late plan joins the group.
    resort();
    server.refresh();
    await page.findByText("1 plan came in since you opened this page.");
    await step("Hand all counts and sends the three first drawn", async () => {
      await later(600);
      await tap(page.getByRole("button", { name: /^Hand all 3 to foreman/ }));
      await waitFor(() => expect(handedIds(server)).toEqual([41, 42, 43]));
    });
  },
};
