import { useLayoutEffect, useState } from "react";
import { expect, waitFor } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { keyOf } from "../queries.js";
import { attention } from "../reads/attention.js";
import { costs } from "../reads/costs.js";
import { history } from "../reads/history.js";
import { inbox } from "../reads/inbox.js";
import { sinceOf } from "../history.js";
import { history as address } from "../router.js";
import { History } from "./History.jsx";

// History over seeded reads, whose reads never answer: the night's feed with long titles and keys,
// an empty one, one that failed, and one still read.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const ITEMS = [
  { kind: "failed", at: ago(120), task: 25, key: "schedule:cleanup-of-the-very-long-named-nightly-maintenance-job@2026-12-25T01:00:00Z", line: "failed at deploy: staging refused the image because the registry rejected a manifest list", times: 2 },
  { kind: "merge", at: ago(30), task: 19, key: "ENG-219", line: "acme/shop#211 merged: Show the VAT number on the invoice PDF", title: "Show the VAT number on the invoice PDF", pull_request: "acme/shop#211", runner: null },
  { kind: "merge", at: ago(50), task: null, key: "ENG-201", line: "acme/shop#209 merged: Keep the cart when a session expires", title: "Keep the cart when a session expires", pull_request: "acme/shop#209", runner: "desktop" },
  { kind: "autopilot", at: ago(200), task: 12, key: "linear:ENG-231", line: "Return the first page when a client sends no cursor, and keep the old behaviour for every client that pins the previous version", ask: 41, answer: "first page", by: "autopilot", why: "The plan names this default and the tests cover it." },
  { kind: "lead", at: ago(240), task: 13, key: "github:acme/shop#219", line: "Open the pull request for ENG-219", ask: 42, answer: "open", by: "agent:lead-7", why: null },
  { kind: "journal", at: ago(10), task: null, key: null, line: "note: deps upgrade, 11 patches merged, 2 majors held", trigger: "deps-upgrade", entry: 3 },
];
const REPORTS = [{ task: 21, date: "2026-12-25", greeting: "Good morning, 3 picks wait on you", put: ago(60), runner: null, key: null }];
// The server sends the range's failures whole, apart from the paged items.
const page = (items, more = false) => {
  const failures = items.filter((item) => item.kind === "failed");
  return { since: ago(560), visit: ago(560), failures, failed: failures.length, items: items.filter((item) => item.kind !== "failed"), more, next: more ? "c1" : null, spend: { usd: 6.12, caps: [] }, revision: 1 };
};

// A busy week from Monday 21 December, read on Sunday 27 at 14:00, on three runners. The laptop's
// lease ran out on Thursday evening, so its costs since Friday have not reached this machine.
const tokens = { input: 0, output: 0, cache_read: 0, cache_write: 0 };
const total = (cost_usd, merges = 0) => ({ cost_usd, tokens, unpriced: [], unknown: 0, merges });
const local = (day, hour = 0) => new Date(2026, 11, day, hour).toISOString();
const merged = (number, title) => ({ pull_request: `acme/shop#${number}`, title });
const LANDED = [
  [merged(201, "Merge winter shipping rates"), merged(202, "Refresh the test catalog")],
  [merged(204, "Stop invoice delivery during an outage")],
  [merged(206, "Add gift receipt links"), merged(207, "Verify refund emails"), merged(208, "Export packing lists")],
  [merged(210, "Fix a tax rounding error")],
  [merged(212, "Update the stock feed")],
  [],
  [merged(215, "Ship the glaze filter"), merged(216, "Rebuild the studio catalog")],
];
const day = (date, cost_usd, rest = {}) => ({ day: `2026-12-${date}`, ...total(cost_usd, rest.landed?.length ?? 0), missing: [], landed: [], landed_more: 0, added: null, deleted: null, lines_unknown: 0, done: null, dropped: null, requested: null, cost_per_1k_added_usd: null, ...rest });
const LAST = [13.55, 13.26, 18.25, 14.15, 14.84, 8.65, 13.5];
const window = (sinceDay, untilDay, untilHour, cost, merges, missing = []) => ({ since: local(sinceDay), since_day: `2026-12-${sinceDay}`, until: local(untilDay, untilHour), ...total(cost, merges), missing });
const RUNNERS = [
  { runner: "desktop", last_seen: ago(1), last_cost: ago(20) },
  { runner: "laptop", last_seen: local(24, 18), last_cost: local(24, 17) },
  { runner: "workstation", last_seen: ago(0), last_cost: ago(5) },
];
/** `/api/costs` for the week, on every machine, `by` a dimension, with `split` its rows. */
const week = ({ costs: these = [13.63, 13.88, 22.35, 17.25, 3.97, 0, 15], away = [false, false, false, false, true, true, true], who = "laptop", split = [], by = "workflow", rest = {} } = {}) => ({
  by,
  current: window(21, 27, 14, these.reduce((sum, each) => sum + (each ?? 0), 0), 10, away.some(Boolean) ? [who] : []),
  previous: window(14, 21, 0, LAST.reduce((sum, each) => sum + each, 0), 8),
  days: [...LAST.map((cost, at) => day(14 + at, cost)), ...these.map((cost, at) => day(21 + at, cost, { landed: LANDED[at], missing: away[at] ? [who] : [] }))],
  split,
  split_rest: by === "task" ? { tasks: 31, ...total(41.2) } : null,
  scores: by === "workflow" ? [{ workflow: "build", scorer: "gate", pass: 11, fail: 3, error: 1, not_applicable: 2 }] : [],
  caps: [],
  held: [],
  runners: RUNNERS,
  ...rest,
});
const WORKFLOWS = [{ workflow: "build", ...total(55.42, 6) }, { workflow: "review", ...total(19.6, 3) }, { workflow: "investigate", ...total(11.06, 1) }];
const TASKS = [
  ["linear:ENG-320", "Export invoices as PDF", 9.86], ["linear:ENG-323", "Track returns by parcel", 7.56], ["linear:ENG-317", "Retry failed invoice emails", 6.26],
  ["linear:ENG-219", "Show the VAT number on the invoice PDF", 5.48], ["github:acme/shop#209", "Keep the cart when a session expires", 4.12], ["linear:ENG-301", null, 3.9],
].map(([task, title, cost]) => ({ task, title, machines: ["desktop"], ...total(cost) }));
const COSTS = week({ split: WORKFLOWS });
const ATTENTION = {
  since: local(21), until: local(27, 14), by: "workflow", acts: 14, person_minutes: 52, merges: 10, person_minutes_per_merge: 5.2,
  waits: { acted: 14, open: 2, median_minutes: 45.5, p90_minutes: 61, median_present_minutes: 12, p90_present_minutes: 30 }, split: [],
  tasks: [{ id: 3, key: "ENG-320", workflow: "build", lane: "web", state: "done", since: local(26, 8), until: local(26, 12), wall_minutes: 240, working_minutes: 110, person_wait_minutes: 30, world_wait_minutes: 90, queued_minutes: 10 }],
};
// The laptop's own week: its days after Thursday have no record, until its costs arrive.
const LAPTOP = { costs: [2.1, 1.4, 3.2, 2.6, null, null, null], split: [{ workflow: "build", ...total(9.3, 1) }] };
const LAPTOP_BACK = { costs: [2.1, 1.4, 3.2, 2.6, 1.2, 0, 0.8], away: [false, false, false, false, false, false, false], split: [{ workflow: "build", ...total(11.3, 1) }] };
const costRoutes = (extra = {}) => ({
  "/api/costs?by=workflow": COSTS,
  "/api/costs?by=task": week({ by: "task", split: TASKS }),
  "/api/attention": ATTENTION,
  ...extra,
});

const event = (subject) => ({ type: "github.pr_review", subject, time: ago(30), line: "Please also cover the empty cart" });
const INBOX = {
  revision: 1,
  unrouted: { owned: [{ resource: "example/shop#212", task: { id: 12, key: "ENG-212", state: "done", workflow: "implement" }, events: [event("review")] }], other: [], unheard: [], dropped: [] },
};

const seeded = (read, reports = REPORTS) => (cache) => {
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(costs("workflow").queryKey, COSTS);
  cache.setQueryData(attention().queryKey, ATTENTION);
  cache.setQueryData(inbox().queryKey, INBOX);
  cache.setQueryData(keyOf("reports"), reports);
  if (read instanceof Error) cache.getQueryCache().build(cache, { queryKey: history(null).queryKey }).setState({ status: "error", error: read, data: undefined });
  else if (read) cache.setQueryData(history(null).queryKey, { pages: [read], pageParams: [null] });
};

export default {
  title: "History",
  render: ({ href }) => <Framed href={href}><History /></Framed>,
  args: { href: "/history" },
  parameters: { layout: "fullscreen" },
};

/** The night in one feed: what went wrong, what a machine answered, what landed, the notes. */
export const Night = { parameters: { seed: seeded(page(ITEMS, true)) } };

export const Empty = { parameters: { seed: seeded(page([]), []) } };

export const Failed = { parameters: { seed: seeded(Object.assign(new Error("/api/history answered 503"), { status: 503, path: "/api/history" })) } };

/** A read that has not answered yet. */
export const Slow = { parameters: { seed: seeded(null) } };

export const Reports = { args: { href: "/history?kind=report" }, parameters: { seed: seeded(null) } };

/** The feed at 1440 px with Machine coverage beside it: the offline laptop is named once, with what reaches here. */
export const Coverage = {
  globals: { viewport: { value: "desktop" } },
  parameters: { seed: seeded(page(ITEMS)) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".haside .offline")).not.toBeNull());
    await expect(canvasElement.querySelectorAll(".offline")).toHaveLength(1);
    await expect(canvasElement.querySelector(".haside .offline").textContent).toMatch(/^laptop is offline, last seen /);
    await expect(canvasElement.querySelector(".haside").textContent).toContain("only its merges, reports and journal entries reach here");
  },
};

const many = Array.from({ length: 500 }, (_, at) => ({ kind: at % 4 ? "merge" : "autopilot", at: ago(at * 9 + 1), task: 1000 + at, key: `ENG-${1000 + at}`, line: `acme/shop#${1000 + at} merged: Change number ${at} of the week`, pull_request: `acme/shop#${1000 + at}`, runner: at % 3 ? null : "desktop", ask: at, answer: "yes", by: "autopilot", why: "The plan says so." }));

/** A week of 500 entries in one read: every row draws, and the page scrolls. */
export const FiveHundred = {
  args: { href: "/history?range=week" },
  parameters: { seed: (cache) => { seeded(null, [])(cache); cache.setQueryData(history(sinceOf("week", Date.now())).queryKey, { pages: [page(many)], pageParams: [null] }); } },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelectorAll(".hrow")).toHaveLength(500));
  },
};

// History as the app draws it, following the router: a tab or a machine picked moves the address.
const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(`${location.pathname}${new URL(href, "http://here").search}`);
    const stop = address.subscribe(() => setAt(`/history${address.location.search}`));
    return () => {
      stop();
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><History /></Framed>;
};

const costsAt = (href, routes, viewport = "desktop") => ({ args: { href }, render: ({ href: at }) => <Following href={at} />, globals: { viewport: { value: viewport } }, parameters: { server: routes } });

/** The busy week on every machine: the chart against last week, By day, the shares and the costliest tasks. The laptop's late days say so. */
export const CostsWeek = {
  ...costsAt("/history?lens=costs", costRoutes()),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".ctotal")).not.toBeNull());
    await expect(canvasElement.querySelector(".chead .cgap").textContent).toBe("laptop's costs since Friday have not reached this machine.");
    await expect(canvasElement.querySelectorAll(".wday")).toHaveLength(7);
    await expect([...canvasElement.querySelectorAll(".byday tbody th")].map((cell) => cell.textContent)[0]).toBe("Sun 27");
    await expect(canvasElement.querySelectorAll(".shares [role=meter]")).toHaveLength(3);
    await expect(canvasElement.querySelectorAll(".dear li")).toHaveLength(5);
  },
};

/** The same week on a phone: coverage first, then the total and the chart, in few rows. */
export const CostsPhone = { ...costsAt("/history?lens=costs", costRoutes(), "phone"), play: CostsWeek.play };

/** Saturday cost nothing and landed nothing: picking its column reads it, and its row lights up, with nothing moving. */
export const EmptyDay = {
  ...costsAt("/history?lens=costs", costRoutes(), "tablet"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelectorAll(".wday")).toHaveLength(7));
    const saturday = canvasElement.querySelectorAll(".wday")[5];
    const before = saturday.getBoundingClientRect().top;
    await tap(saturday);
    await waitFor(() => expect(canvasElement.querySelector(".wchart figcaption").textContent).toBe("Saturday 26 cost $0.00 without laptop, $8.65 less than the Saturday before. Nothing landed."));
    await expect(saturday.getAttribute("aria-pressed")).toBe("true");
    await expect(canvasElement.querySelector(".byday tr.picked th").textContent).toBe("Sat 26");
    await expect(saturday.getBoundingClientRect().top).toBe(before);
  },
};

const MONDAY = { costs: [3.1, null, null, null, null, null, null], away: [false, false, false, false, false, false, false] };
const firstWeek = (body) => ({ ...body, current: window(21, 21, 9, 3.1, 0), previous: { ...window(14, 21, 0, null, 0) }, days: body.days.filter((row) => row.day === "2026-12-21") });

/** A factory's first day: no last week to draw or compare, and the days ahead wait. */
export const FirstDay = {
  ...costsAt("/history?lens=costs", costRoutes({ "/api/costs?by=workflow": firstWeek(week({ ...MONDAY, split: WORKFLOWS.slice(0, 1) })), "/api/costs?by=task": firstWeek(week({ ...MONDAY, by: "task", split: TASKS.slice(0, 1) })) })),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".chead p")).not.toBeNull());
    await expect(canvasElement.querySelector(".chead p").textContent).toBe("This week on every machine. There is no last week to compare yet.");
    await expect(canvasElement.querySelectorAll(".wchart .last")).toHaveLength(0);
    await expect(canvasElement.querySelectorAll(".wday:disabled")).toHaveLength(6);
  },
};

/** The laptop's own week: its days since Friday say No record, never $0, and fill in once its costs arrive. */
export const OfflineMachine = {
  ...costsAt("/history?lens=costs&machine=laptop", costRoutes({
    "/api/costs?by=workflow&machine=laptop": [week(LAPTOP), week(LAPTOP_BACK)],
    "/api/costs?by=task&machine=laptop": [week({ ...LAPTOP, by: "task", split: TASKS.slice(2, 3) }), week({ ...LAPTOP_BACK, by: "task", split: TASKS.slice(2, 3) })],
  })),
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelectorAll(".byday td.nr")).toHaveLength(3));
    await expect(canvasElement.querySelectorAll(".wday i.this.none")).toHaveLength(3);
    await expect(canvasElement.querySelector(".chead .cgap").textContent).toBe("laptop's costs since Friday have not reached this machine.");
    const row = canvasElement.querySelector(".byday tbody tr");
    const top = row.getBoundingClientRect().top;
    server.refresh();
    await waitFor(() => expect(canvasElement.querySelectorAll(".byday td.nr")).toHaveLength(0));
    await expect(canvasElement.querySelector(".byday tbody td").textContent).toBe("$0.80");
    await expect(row.getBoundingClientRect().top).toBe(top);
  },
};

/** Picking a machine reads its week: a slow read shows the loading shape, never another machine's numbers. */
export const PickMachine = {
  ...costsAt("/history?lens=costs", costRoutes({ "/api/costs?by=workflow&machine=desktop": late(week({ costs: [6, 7, 8, 9, 2, 0, 5], away: Array(7).fill(false), split: WORKFLOWS.slice(0, 2) })), "/api/costs?by=task&machine=desktop": week({ by: "task", split: TASKS.slice(0, 2) }) })),
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector(".ctabs")).not.toBeNull());
    await tap([...canvasElement.querySelectorAll(".ctabs [role=radio]")].find((each) => each.textContent === "desktop"));
    await waitFor(() => expect(canvasElement.querySelector(".ctotal")).toBeNull());
    server.release();
    await waitFor(() => expect(canvasElement.querySelector(".chead p")?.textContent).toMatch(/^This week on desktop\./));
    await expect(canvasElement.querySelector(".ctabs [aria-checked=true]").textContent).toBe("desktop");
  },
};

/** A machine whose read fails says why, with Retry, and draws no number. */
export const CostsFailed = {
  ...costsAt("/history?lens=costs&machine=desktop", costRoutes({ "/api/costs?by=workflow&machine=desktop": [fail(503), week({ split: WORKFLOWS })], "/api/costs?by=task&machine=desktop": fail(503) })),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.textContent).toContain("Could not load costs"));
    await expect(canvasElement.querySelector(".ctotal")).toBeNull();
    await tap([...canvasElement.querySelectorAll("button")].find((each) => each.textContent === "Retry"));
    await waitFor(() => expect(canvasElement.querySelector(".ctotal")).not.toBeNull());
  },
};

/** The tabs: Costs opens from the Feed, and Feed comes back. */
export const Tabs = {
  ...costsAt("/history", costRoutes()),
  parameters: { server: costRoutes(), seed: seeded(page(ITEMS)) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".htabs")).not.toBeNull());
    await tap([...canvasElement.querySelectorAll(".htabs [role=radio]")].find((each) => each.textContent === "Costs"));
    await waitFor(() => expect(canvasElement.querySelector(".ctotal")).not.toBeNull());
    await tap([...canvasElement.querySelectorAll(".htabs [role=radio]")].find((each) => each.textContent === "Feed"));
    await waitFor(() => expect(canvasElement.querySelector(".hhead")).not.toBeNull());
  },
};

// The route line's link sits inside its sentence, and the line starts at the page's margin.
const routeLine = async ({ canvasElement }) => {
  await waitFor(() => expect(canvasElement.querySelector('a[href^="/?card=unrouted"]')).not.toBeNull());
  const link = canvasElement.querySelector('a[href^="/?card=unrouted"]');
  const line = link.parentElement;
  // The words after the link wrap to the paragraph's left, where the link starts, not to a column beside it.
  const range = document.createRange();
  range.selectNodeContents(link.nextSibling);
  const [first, ...rest] = range.getClientRects();
  const start = link.getClientRects()[0].left;
  for (const box of rest.filter((each) => each.top > first.bottom - 2)) await expect(Math.round(box.left - start)).toBe(0);
  const probe = line.parentElement.appendChild(document.createElement("div"));
  probe.style.paddingLeft = "var(--gutter)";
  const gutter = parseFloat(getComputedStyle(probe).paddingLeft);
  probe.remove();
  const page = line.closest(".scroll").getBoundingClientRect();
  await expect(line.getBoundingClientRect().left + parseFloat(getComputedStyle(line).paddingLeft) - page.left).toBeGreaterThanOrEqual(gutter);
};

/** Unrouted on a phone: the route line reads as one sentence inside the margin. */
export const UnroutedPhone = { args: { href: "/history?kind=unrouted" }, globals: { viewport: { value: "phone" } }, parameters: { seed: seeded(page(ITEMS)) }, play: routeLine };

/** Unrouted on a wide screen. */
export const UnroutedWide = { args: { href: "/history?kind=unrouted" }, globals: { viewport: { value: "wide" } }, parameters: { seed: seeded(page(ITEMS)) }, play: routeLine };

/** On a phone the feed scrolls inside its panel: its rows' screen-reader words never make the page taller than the screen. */
export const PhoneFits = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded(page(ITEMS, true)) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelectorAll(".hfeed .hrow").length).toBeGreaterThan(3));
    const scroller = canvasElement.querySelector(".scroll:has(> .hbody)");
    await expect(scroller.scrollHeight).toBeGreaterThan(scroller.clientHeight);
    await expect(document.documentElement.scrollHeight).toBeLessThanOrEqual(innerHeight + 1);
  },
};
