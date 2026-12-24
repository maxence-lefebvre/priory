import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules read the device's storage and the page as they load.
Object.assign(globalThis, {
  document: { getElementById: () => ({ addEventListener() {} }), addEventListener() {}, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} }, hidden: false },
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  addEventListener() {},
  location: { origin: "http://localhost" },
});
const { Runbooks, prefill } = await import("./Runbooks.jsx");
const { adding } = await import("../components/AddSheet.jsx");
const { cache } = await import("../data.js");
const { Place } = await import("./place.js");
const { runbooks } = await import("../reads/runbooks.js");
const { filtered, left, statusLook } = await import("../runbooks.js");

const pull = (number, state, review, checks) => ({ entry: "e1", pull_request: `github:acme/api#${number}`, number, url: `https://github.com/acme/api/pull/${number}`, title: "t", state, review, checks });
const STEPS = [
  { position: 1, kind: "stack", title: "The quota model", status: "merged", entries: [{ entry: "e1", issue: "ENG-1", title: "The quota model", task: 3, key: "ENG-1", stage: "merged" }], pull_requests: [pull(2190, "merged", "approved", [])] },
  { position: 2, kind: "stack", title: "Enforcement", status: "ready to merge", entries: [{ entry: "e2", issue: "ENG-2", title: "Enforcement", task: 4, key: "ENG-2", stage: "waiting" }, { entry: "e3", issue: "ENG-3", title: "<b>Banner</b>", task: null, key: null, stage: "planned" }], pull_requests: [pull(2198, "open", "approved", [{ name: "test", conclusion: "success" }, { name: "lint", conclusion: "success" }])] },
];
const RUNBOOK = { batch: { id: 4, key: "batch:2026-11-21-1", title: "Daily quotas", repo: "acme/api", lane: null, went: "2026-11-21T09:00:00Z" }, done: 1, total: 2, updated: "2026-11-21T16:35:00Z", steps: STEPS };

function draw(t, listed, href = "/runbooks", { error = null } = {}) {
  if (error) cache.getQueryCache().build(cache, { queryKey: runbooks().queryKey }).setState({ status: "error", error });
  else if (listed) cache.setQueryData(runbooks().queryKey, { revision: 1, runbooks: listed });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size: "wide", href }}><Runbooks /></Place.Provider></QueryClientProvider>);
}

test("no going batch says how a runbook starts", (t) => {
  const html = draw(t, []);
  assert.match(html, /<p class="empty">No runbooks yet\. Start one with <code>priory runbook new --title TEXT<\/code>\. A batch gets its own runbook once it goes\.<\/p>/);
  assert.doesNotMatch(html, /role="tablist"/);
});

test("while the runbooks load the page draws its head and no empty text", (t) => {
  const html = draw(t, null);
  assert.match(html, /<div class="jhead"><h1>Runbooks<\/h1><\/div><div class="scroll"><\/div>/);
  assert.doesNotMatch(html, /No runbooks yet/);
});

test("a read that failed names the runbooks with a detail line and Retry, not the empty text", (t) => {
  const html = draw(t, null, "/runbooks", { error: Object.assign(new Error("/api/runbooks answered 503"), { path: "/api/runbooks", status: 503 }) });
  assert.match(html, /<div class="scroll"><div class="pagestate" role="alert"><svg[^]*?<\/svg><h2>Could not load the runbooks<\/h2><p>The daemon on this runner did not answer\. Check that <code>priory serve<\/code> or the daemon runs, then retry\.<\/p><div class="acts"><button type="button" class="btn primary">Retry<\/button><a class="btn secondary" href="\/">Open the Desk<\/a><\/div><p class="more">Details: GET \/api\/runbooks, 503\.<\/p><\/div><\/div>/);
  assert.doesNotMatch(html, /No runbooks yet|role="tablist"/);
});

test("a runbook shows its tab, header, progress and each stack step with its pull requests", (t) => {
  const html = draw(t, [RUNBOOK]);
  assert.match(html, /<span class="meta">1 runbook, 1 step left, 1 ready<\/span>/);
  assert.match(html, /<a role="tab" href="\/runbooks\/4" aria-selected="true">Daily quotas<span class="num">1 to do<\/span><\/a>/);
  assert.match(html, /<h2>Daily quotas <span class="mono">batch 4<\/span><\/h2><p class="meta">1 of 2 done, updated <time/);
  assert.match(html, /role="progressbar" aria-valuemin="0" aria-valuemax="2" aria-valuenow="1" aria-label="1 of 2 done"><span style="width:50%"><\/span>/);
  assert.match(html, /<li class="rbstep"><span class="n num">1<\/span><span class="rbpill t-ok" title="merged">.*?<span class="st">merged<\/span><\/span>/);
  assert.match(html, /<li class="rbstep ready"><span class="n num">2<\/span><span class="rbpill t-wait" title="ready to merge">.*?<span class="st">ready to merge<\/span><\/span><span class="rbtitle"><span class="tt">Enforcement<\/span><span class="rbprs"><span><a class="mono" href="https:\/\/github.com\/acme\/api\/pull\/2198"[^>]*>api#2198<\/a> approved, 2\/2<\/span><\/span>/);
  assert.match(html, /<a class="mono" href="\/tasks\/4">ENG-2<\/a><span class="mono">ENG-3<\/span>/);
  assert.doesNotMatch(html, /<b>Banner/);
});

test("the filter keeps the steps whose title, task or pull request holds the query", () => {
  const titles = (query) => filtered(STEPS, query).map((step) => step.title);
  assert.deepEqual(titles(""), ["The quota model", "Enforcement"]);
  assert.deepEqual(titles("ENFORCE"), ["Enforcement"]);
  assert.deepEqual(titles("eng-1"), ["The quota model"]);
  assert.deepEqual(titles("#2198"), ["Enforcement"]);
  assert.deepEqual(titles("api#2190"), ["The quota model"]);
  assert.deepEqual(titles("nothing"), []);
});

test("a dropped step reads dim and is neither done nor left to do", () => {
  const dropped = { ...STEPS[0], position: 3, title: "Gone", status: "dropped", pull_requests: [pull(2201, "closed", null, [])] };
  assert.deepEqual(statusLook("dropped"), ["dim", "x"]);
  assert.equal(left({ ...RUNBOOK, total: 3, steps: [...STEPS, dropped] }), 1);
});

test("a runbook that belongs to no batch is addressed by its slug and says who opened it", (t) => {
  const step = { position: 1, id: "s3f9a1c-1", kind: "operational", operation: "command", title: "Run the backfill", status: "to do", command: "make backfill", environment: "prod", gates: [], entries: [], pull_requests: [] };
  const opened = { runbook: { key: "runbook:invoice-review", title: "Review the invoice API", issue: "linear:ENG-412", by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: 1, updated: "2026-11-21T08:00:00Z", steps: [step] };
  const html = draw(t, [RUNBOOK, opened], "/runbooks/invoice-review");
  assert.match(html, /<a role="tab" href="\/runbooks\/4" aria-selected="false">Daily quotas/);
  assert.match(html, /<a role="tab" href="\/runbooks\/invoice-review" aria-selected="true">Review the invoice API<span class="num">1 to do<\/span><\/a>/);
  assert.match(html, /<h2>Review the invoice API <span class="mono">runbook:invoice-review<\/span><\/h2><p class="meta">0 of 1 done, updated <time[^]*?<\/time>\. Opened by ana\. <span class="mono">linear:ENG-412<\/span><\/p>/);
  assert.match(html, /Run the backfill/);
});

test("a done operational step is not left to do and shows no pull request count", (t) => {
  const done = { position: 1, id: "s3f9a1c-1", kind: "operational", operation: "command", title: "Run the backfill", status: "done", command: null, environment: null, gates: [], entries: [], pull_requests: [] };
  const todo = { ...done, position: 2, id: "s3f9a1c-2", title: "Turn the flag on", status: "to do" };
  const opened = { runbook: { key: "runbook:flags", title: "Flags", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 1, total: 2, updated: null, steps: [done, todo] };
  assert.equal(left(opened), 1);
  const html = draw(t, [opened], "/runbooks/flags");
  assert.match(html, /Flags<span class="num">1 to do<\/span>/);
  assert.match(html, /<span class="meta">1 runbook, 1 step left<\/span>/);
  assert.doesNotMatch(html, /no PR yet|class="lk"/);
});

test("a runbook with no step says so, not that a filter missed", (t) => {
  const empty = { runbook: { key: "runbook:empty", title: "Empty", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: 0, updated: null, steps: [] };
  const html = draw(t, [empty], "/runbooks/empty");
  assert.match(html, /<p class="empty">No steps yet\.<\/p>/);
  assert.doesNotMatch(html, /No step of/);
});

test("a pull request step shows its title, its name as a link, its review and checks, and a held or unseen status", (t) => {
  const pr = (position, number, status, read) => ({ position, id: `s3f9a1c-${position}`, kind: "operational", operation: "pull_request", pull_request: `github:acme/shop#${number}`, title: read?.title ?? `acme/shop#${number}`, status, gates: [], entries: [],
    pull_requests: [{ pull_request: `github:acme/shop#${number}`, number, url: `https://github.com/acme/shop/pull/${number}`, title: read?.title ?? null, state: read?.state ?? null, review: read?.review ?? null, checks: read?.checks ?? [] }] });
  const green = [1, 2, 3, 4].map((n) => ({ name: `c${n}`, conclusion: "success" }));
  const steps = [
    pr(1, 301, "ready to merge", { title: "Split the invoice model", state: "open", review: "approved", checks: green }),
    pr(2, 302, "waits on step 1", { title: "Rename the endpoint", state: "open", review: null, checks: [] }),
    pr(3, 303, "not seen yet"),
  ];
  const opened = { runbook: { key: "runbook:review", title: "Review", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: 3, updated: null, steps };
  const html = draw(t, [opened], "/runbooks/review");
  assert.match(html, /<span class="tt">Split the invoice model<\/span><span class="rbprs"><span><a class="mono" href="https:\/\/github.com\/acme\/shop\/pull\/301"[^>]*>shop#301<\/a> approved, 4\/4<\/span><\/span>/);
  assert.match(html, /<span class="rbpill t-warn" title="waits on step 1"><svg[^]*?<\/svg><span class="st">waits on step 1<\/span><\/span>/);
  assert.match(html, /<span class="rbpill t-dim" title="not seen yet"><svg[^]*?<\/svg><span class="st">not seen yet<\/span><\/span><span class="rbtitle"><span class="tt">acme\/shop#303<\/span><span class="rbprs"><span><a class="mono" href="https:\/\/github.com\/acme\/shop\/pull\/303"[^>]*>shop#303<\/a> <\/span>/);
  assert.doesNotMatch(html, /class="lk"/);
});

test("a runbook an agent's task opened names the task and offers Talk: Say while it runs, Add once it ended", (t) => {
  const opened = (talk) => ({ runbook: { key: "runbook:review", title: "Review", issue: null, task: "cli:review", by: "ana", opened: "2026-11-21T09:00:00Z", closed: null, talk }, done: 0, total: 0, updated: "2026-11-21T09:00:00Z", steps: [], notes: [] });
  const active = draw(t, [opened({ id: 7, active: true })], "/runbooks/review");
  assert.match(active, /Opened by ana through task <a class="mono" href="\/tasks\/7">cli:review<\/a>\.<\/p><\/div><div class="rbacts"><a class="btn secondary" href="\/tasks\/7#say">Talk<\/a><\/div>/);
  cache.clear();
  const ended = draw(t, [opened({ id: 7, active: false })], "/runbooks/review");
  assert.match(ended, /cli:review<\/a>, which ended\.<\/p><\/div><div class="rbacts"><button type="button" class="btn secondary">Talk<\/button><\/div>/);
  cache.clear();
  const elsewhere = draw(t, [opened(null)], "/runbooks/review");
  assert.match(elsewhere, /Opened by ana through task <span class="mono">cli:review<\/span>\.<\/p><\/div>/);
  assert.doesNotMatch(elsewhere, /Talk/);
});

test("a runbook a person opened has no Talk", (t) => {
  const html = draw(t, [{ runbook: { key: "runbook:backfill", title: "Backfill", issue: null, task: null, by: "bo", opened: "2026-11-21T09:00:00Z", closed: null, talk: null }, done: 0, total: 0, updated: "2026-11-21T09:00:00Z", steps: [], notes: [] }], "/runbooks/backfill");
  assert.match(html, /Opened by bo\.<\/p><\/div><\/div>/);
  assert.doesNotMatch(html, /Talk/);
});

test("Talk on an ended task names the runbook in an empty Add draft and leaves an unsent one as it is", () => {
  adding.set({ ...adding.get(), phase: "empty", draft: { text: " ", lane: "web" } });
  prefill("runbook:review");
  assert.deepEqual(adding.get().draft, { text: "About runbook:review: ", lane: "web" });
  const unsent = { text: "Fix the totals", band: "low" };
  adding.set({ ...adding.get(), phase: "empty", draft: unsent });
  prefill("runbook:review");
  assert.equal(adding.get().draft, unsent);
  adding.set({ ...adding.get(), phase: "unsure", draft: { text: "" } });
  prefill("runbook:review");
  assert.deepEqual([adding.get().phase, adding.get().draft], ["unsure", { text: "" }]);
});
