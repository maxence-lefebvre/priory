import { Framed } from "../.storybook/framed.jsx";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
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

const seeded = (read, reports = REPORTS) => (cache) => {
  cache.setQueryData(keyOf("links"), []);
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
