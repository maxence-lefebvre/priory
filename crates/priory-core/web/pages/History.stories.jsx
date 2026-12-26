import { expect, waitFor } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { keyOf } from "../queries.js";
import { attention } from "../reads/attention.js";
import { costs } from "../reads/costs.js";
import { history } from "../reads/history.js";
import { inbox } from "../reads/inbox.js";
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

// A week of spend whose scores fill every column, and the unrouted events of a task's pull request.
const tokens = { input: 0, output: 0, cache_read: 0, cache_write: 0 };
const total = (cost_usd, merges = 0) => ({ cost_usd, tokens, unpriced: [], unknown: 0, merges });
const COSTS = {
  by: "workflow",
  current: { since: ago(3 * 1440), since_day: "2026-12-21", until: ago(0), ...total(32.33, 6) },
  previous: { since: ago(10 * 1440), since_day: "2026-12-14", until: ago(3 * 1440), ...total(35.1, 6) },
  days: [{ day: "2026-12-21", ...total(4.2, 1) }, { day: "2026-12-22", ...total(5.1, 2) }],
  split: [{ workflow: "implement", ...total(20.36, 4) }, { workflow: "plan-batch", ...total(11.98, 2) }],
  scores: [{ workflow: "implement", scorer: "gate", pass: 11, fail: 3, error: 1, not_applicable: 2 }, { workflow: "implement", scorer: "passed", pass: 11, fail: 2, error: 2, not_applicable: 0 }],
};
const ATTENTION = {
  since: ago(3 * 1440), until: ago(0), by: "workflow", acts: 4, person_minutes: 16, merges: 6, person_minutes_per_merge: 3,
  waits: { acted: 4, open: 0, median_minutes: 45.5, p90_minutes: 61, median_present_minutes: 45.5, p90_present_minutes: 61 }, split: [], tasks: [],
};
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

/** The feed at 1440 px with Costs in its side column: the Scores table fits the column, cut nowhere. */
export const SideColumn = {
  globals: { viewport: { value: "desktop" } },
  parameters: { seed: seeded(page(ITEMS)) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".haside .stbl")).not.toBeNull());
    const box = canvasElement.querySelector(".haside .stbl").closest(".tscroll");
    await expect(box.scrollWidth).toBeLessThanOrEqual(box.clientWidth);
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
