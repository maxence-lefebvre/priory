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
const { edits, typeDraft } = await import("../runbookedits.js");
const { forms, openForm } = await import("../runbookform.js");
const { followSheet } = await import("./RunbookStep.jsx");

const pull = (number, state, review, checks) => ({ entry: "e1", pull_request: `github:acme/api#${number}`, number, url: `https://github.com/acme/api/pull/${number}`, title: "t", state, review, checks });
const STEPS = [
  { position: 1, kind: "stack", title: "The quota model", status: "merged", entries: [{ entry: "e1", issue: "ENG-1", title: "The quota model", task: 3, key: "ENG-1", stage: "merged" }], pull_requests: [pull(2190, "merged", "approved", [])] },
  { position: 2, kind: "stack", title: "Enforcement", status: "ready to merge", entries: [{ entry: "e2", issue: "ENG-2", title: "Enforcement", task: 4, key: "ENG-2", stage: "waiting" }, { entry: "e3", issue: "ENG-3", title: "<b>Banner</b>", task: null, key: null, stage: "planned" }], pull_requests: [pull(2198, "open", "approved", [{ name: "test", conclusion: "success" }, { name: "lint", conclusion: "success" }])] },
];
const RUNBOOK = { batch: { id: 4, key: "batch:2026-11-21-1", title: "Daily quotas", repo: "acme/api", lane: null, went: "2026-11-21T09:00:00Z" }, done: 1, total: 2, updated: "2026-11-21T16:35:00Z", steps: STEPS };

function draw(t, listed, href = "/work/runbooks", { error = null, size = "wide" } = {}) {
  if (error) cache.getQueryCache().build(cache, { queryKey: runbooks().queryKey }).setState({ status: "error", error });
  else if (listed) cache.setQueryData(runbooks().queryKey, { revision: 1, runbooks: listed });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size, href }}><Runbooks /></Place.Provider></QueryClientProvider>);
}

test("an empty page is the New runbook form, with Start off until the list reads a step", (t) => {
  const html = draw(t, []);
  assert.match(html, /<form class="rbnew" aria-labelledby="rbnew-title"><h2 id="rbnew-title">Start a runbook<\/h2>/);
  assert.match(html, /<label for="rbnew-name">Title<\/label><input id="rbnew-name"/);
  assert.match(html, /<label for="rbnew-repo">Repository for #12<\/label>/);
  assert.match(html, /<button type="submit" id="rbnew-start" class="btn primary" data-sendkey="" aria-keyshortcuts="Control\+Enter Meta\+Enter" aria-disabled="true">Start runbook<kbd class="sendkbd" aria-hidden="true">Ctrl Enter<\/kbd><\/button>/);
  assert.match(html, /Or from a terminal: <code>priory runbook new --title &quot;TITLE&quot; &lt; list\.txt<\/code>\. A batch gets its own runbook once it goes\./);
  assert.doesNotMatch(html, /role="tablist"|No runbooks yet/);
});

test("the preview lists every step it counts, and a refused line shows in place of the list", (t) => {
  const pull = (n, title) => ({ kind: "pull_request", pull_request: `github:acme/shop#${n}`, title });
  const steps = [pull(301, "Split the invoice model"), pull(302, null), pull(303, "Store tax lines"), { kind: "command", title: "bin/rails backfill", command: "bin/rails backfill" }, pull(304, "Read invoices"), pull(305, "Write invoices")];
  const lines = "#301\n#302\n#303\n$ bin/rails backfill\n#304\n#305";
  edits.set({ ...edits.get(), draft: { title: "Invoice API review", lines, repo: "acme/shop" }, preview: { steps }, previewed: `${lines}\nacme/shop` });
  t.after(() => edits.set({ ...edits.get(), draft: { title: "", lines: "", repo: "" }, preview: null, previewed: null }));
  const html = draw(t, []);
  assert.match(html, /<p class="rbcount">6 steps: 5 pull requests and 1 command\.<\/p>/);
  assert.equal(html.match(/<li><span class="num">/g).length, 6);
  assert.match(html, /<li><span class="num">4<\/span><span class="mono">command<\/span><span>bin\/rails backfill<\/span><\/li>/);
  assert.match(html, /<li><span class="num">6<\/span><span class="mono">acme\/shop#305<\/span><span>Write invoices<\/span><\/li>/);
  assert.match(html, /aria-disabled="false">Start runbook/);

  edits.set({ ...edits.get(), preview: { error: "Line 7 names acme/shop#304 again, after line 5." } });
  const refused = draw(t, []);
  assert.match(refused, /<p class="field-error"><svg[^]*?<\/svg>Line 7 names acme\/shop#304 again, after line 5\.<\/p>/);
  assert.match(refused, /aria-disabled="true">Start runbook/);
});

test("each row with an id has a menu button, and its open menu moves, picks a place and removes by focus and Enter alone", (t) => {
  const op = (position, title) => ({ position, id: `s1-${position}`, kind: "operational", operation: "command", title, status: "to do", command: null, environment: null, gates: [], entries: [], pull_requests: [] });
  const opened = { runbook: { key: "runbook:flags", title: "Flags", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: 2, updated: null, steps: [op(1, "Turn the flag on"), op(2, "Check the totals")] };
  edits.set({ ...edits.get(), open: { runbook: "flags", step: "s1-1" } });
  t.after(() => edits.set({ ...edits.get(), open: null }));
  const html = draw(t, [opened], "/work/runbooks/flags");
  assert.equal(html.match(/<button type="button" class="iconbtn menu"/g).length, 2);
  assert.match(html, /class="iconbtn menu" id="[^"]+" aria-expanded="true" aria-label="Change step 1"/);
  assert.match(html, /aria-disabled="true"><svg[^]*?<\/svg>Move up<\/button>/, "the first step cannot move up");
  assert.match(html, /aria-disabled="false"><svg[^]*?<\/svg>Move down<\/button>/);
  assert.match(html, /<option value="top" disabled="">To the top<\/option><option value="s1-2">After step 2, Check the totals<\/option>/);
  assert.match(html, /aria-disabled="false"><svg[^]*?<\/svg>Remove<\/button>/);
  assert.doesNotMatch(html, /tabindex="-1"|\sdisabled=""[^>]*>(Move|Remove)/);
});

test("an armed Remove says to tap again, and a stack step offers no Remove", (t) => {
  edits.set({ ...edits.get(), open: { runbook: "4", step: "e1" }, armed: null });
  t.after(() => edits.set({ ...edits.get(), open: null }));
  const stack = { ...RUNBOOK, steps: STEPS.map((step, at) => ({ ...step, id: `e${at + 1}` })) };
  assert.doesNotMatch(draw(t, [stack]), />Remove</);
  const step = { position: 1, id: "s1-1", kind: "operational", operation: "command", title: "Run", status: "to do", gates: [], entries: [], pull_requests: [] };
  const opened = { runbook: { key: "runbook:flags", title: "Flags", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: 1, updated: null, steps: [step] };
  edits.set({ ...edits.get(), open: { runbook: "flags", step: "s1-1" }, armed: { act: "remove", runbook: "flags", step: "s1-1", at: Date.now(), timer: null } });
  t.after(() => edits.set({ ...edits.get(), armed: null }));
  assert.match(draw(t, [opened], "/work/runbooks/flags"), /<button type="button" class="btn secondary act armed" id="[^"]+"><span><small>Tap again to remove<\/small>Remove<\/span><svg class="drain"/);
});

test("while the runbooks load the page draws its head and no empty text", (t) => {
  const html = draw(t, null);
  assert.match(html, /<header class="titlebar"><div class="tbrow"><a class="tback" href="\/work">.*Work<\/a><h1>Runbooks<\/h1><\/div><\/header><div class="scroll"><div><div class="rbmain"><\/div><\/div><\/div>/);
  assert.doesNotMatch(html, /No runbooks yet/);
});

test("a read that failed names the runbooks with a detail line and Retry, not the empty text", (t) => {
  const html = draw(t, null, "/work/runbooks", { error: Object.assign(new Error("/api/runbooks answered 503"), { path: "/api/runbooks", status: 503 }) });
  assert.match(html, /<div class="scroll"><div class="pagestate" role="alert"><svg[^]*?<\/svg><h2>Could not load the runbooks<\/h2><p>The daemon on this runner did not answer\. Check that <code>priory serve<\/code> or the daemon runs, then retry\.<\/p><div class="acts"><button type="button" class="btn primary">Retry<\/button><a class="btn secondary" href="\/">Open the Desk<\/a><\/div><p class="more">Details: GET \/api\/runbooks, 503\.<\/p><\/div><div><div class="rbmain"><\/div><\/div><\/div>/);
  assert.doesNotMatch(html, /No runbooks yet|role="tablist"/);
});

test("a runbook shows its tab with its steps done, its header, its progress and each stack step as a rung with its pull requests", (t) => {
  const html = draw(t, [RUNBOOK]);
  assert.match(html, /<span class="meta">1 runbook, 1 step left, 1 ready<\/span>/);
  assert.match(html, /<div role="tablist" aria-label="Runbooks" aria-orientation="vertical"><a role="tab" href="\/work\/runbooks\/4" aria-selected="true"><span class="tname">Daily quotas<\/span><span class="rbdone"><span class="segments" aria-hidden="true"><i data-state="done"><\/i><i data-state="yours"><\/i><\/span><span class="num">1 of 2 steps done<\/span><\/span><\/a>/);
  assert.match(html, /<h2>Daily quotas <span class="mono">batch 4<\/span><\/h2><p class="meta">Updated <time/);
  assert.match(html, /role="progressbar" aria-valuemin="0" aria-valuemax="2" aria-valuenow="1" aria-label="1 of 2 steps done, step 2 is your turn">/);
  assert.match(html, /<ol class="ladder rbsteps" aria-label="Steps of Daily quotas"><li class="rung rbstep" data-state="done"><span class="rnode" aria-hidden="true">.*?<\/span><div class="rgbody"><div class="rghead"><span class="rtitle"><span class="tt">The quota model<\/span><\/span><span class="rword">Merged<\/span>/);
  assert.match(html, /<li class="rung rbstep ready" data-state="yours">.*?<span class="tt">Enforcement<\/span><\/span><span class="rword">Ready to merge<\/span><span class="lk">1 PR<\/span><\/div><p class="rbprs"><span><a class="mono" href="https:\/\/github.com\/acme\/api\/pull\/2198"[^>]*>api#2198<\/a> approved, 2\/2<\/span><\/p>/);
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

test("a done step reads ok with a check, apart from a step to do", () => {
  assert.deepEqual(statusLook("done"), ["ok", "check"]);
  assert.deepEqual(statusLook("to do"), ["dim", "circle-dashed"]);
});

test("a runbook that belongs to no batch is addressed by its slug and says who opened it", (t) => {
  const step = { position: 1, id: "s3f9a1c-1", kind: "operational", operation: "command", title: "Run the backfill", status: "to do", command: "make backfill", environment: "prod", gates: [], entries: [], pull_requests: [] };
  const opened = { runbook: { key: "runbook:invoice-review", title: "Review the invoice API", issue: "linear:ENG-412", by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: 1, updated: "2026-11-21T08:00:00Z", steps: [step] };
  const html = draw(t, [RUNBOOK, opened], "/work/runbooks/invoice-review");
  assert.match(html, /<a role="tab" href="\/work\/runbooks\/4" aria-selected="false"><span class="tname">Daily quotas/);
  assert.match(html, /<a role="tab" href="\/work\/runbooks\/invoice-review" aria-selected="true"><span class="tname">Review the invoice API<\/span><span class="rbdone">.*?<span class="num">0 of 1 steps done<\/span><\/span><\/a>/);
  assert.match(html, /<h2>Review the invoice API <span class="mono">runbook:invoice-review<\/span><\/h2><p class="meta">Updated <time[^]*?<\/time>\. Opened by ana\. <span class="mono">linear:ENG-412<\/span><\/p>/);
  assert.match(html, /Run the backfill/);
});

test("a done operational step is not left to do and shows no pull request count", (t) => {
  const done = { position: 1, id: "s3f9a1c-1", kind: "operational", operation: "command", title: "Run the backfill", status: "done", command: null, environment: null, gates: [], entries: [], pull_requests: [] };
  const todo = { ...done, position: 2, id: "s3f9a1c-2", title: "Turn the flag on", status: "to do" };
  const opened = { runbook: { key: "runbook:flags", title: "Flags", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 1, total: 2, updated: null, steps: [done, todo] };
  assert.equal(left(opened), 1);
  const html = draw(t, [opened], "/work/runbooks/flags");
  assert.match(html, /Flags<\/span><span class="rbdone">.*?<span class="num">1 of 2 steps done<\/span>/);
  assert.match(html, /<span class="meta">1 runbook, 1 step left<\/span>/);
  assert.doesNotMatch(html, /no PR yet|class="lk"/);
});

test("a runbook with no step says so, not that a filter missed", (t) => {
  const empty = { runbook: { key: "runbook:empty", title: "Empty", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: 0, updated: null, steps: [] };
  const html = draw(t, [empty], "/work/runbooks/empty");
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
  const html = draw(t, [opened], "/work/runbooks/review");
  assert.match(html, /<button type="button" class="tt" id="[^"]+">Split the invoice model<\/button><\/span><span class="rword">Ready to merge<\/span>.*?<p class="rbprs"><span><a class="mono" href="https:\/\/github.com\/acme\/shop\/pull\/301"[^>]*>shop#301<\/a> approved, 4\/4<\/span><\/p>/);
  assert.match(html, /<li class="rung rbstep" data-state="waiting">.*?Rename the endpoint<\/button><\/span><span class="rword">Waits on step 1<\/span>/);
  assert.match(html, /<button type="button" class="tt" id="[^"]+">acme\/shop#303<\/button><\/span><span class="rword">Not seen yet<\/span>.*?<p class="rbprs"><span><a class="mono" href="https:\/\/github.com\/acme\/shop\/pull\/303"[^>]*>shop#303<\/a> <\/span>/);
  assert.doesNotMatch(html, /class="lk"/);
});

const reset = () => edits.set({ ...edits.get(), draft: { title: "", lines: "", repo: "" }, warning: null, preview: null, previewed: null, newing: false, open: null, armed: null, busy: false, note: null, pending: [] });

test("a form a person types in on the empty page stays in its place when someone else opens a runbook", (t) => {
  t.after(reset);
  typeDraft({ title: "Invo" });
  const empty = draw(t, []);
  const listed = draw(t, [RUNBOOK]);
  for (const html of [empty, listed]) assert.match(html, /<div class="scroll"><div( class="rbcols")?>(<div class="rbtabs">[^]*?<\/button><\/div>)?<div class="rbmain"><form class="rbnew"/);
  assert.match(listed, /aria-selected="false"><span class="tname">Daily quotas/);
  assert.doesNotMatch(listed, /class="rbook"/);
});

test("the address of a runbook just started says it is opening, and a start the list never shows says so", (t) => {
  t.after(reset);
  edits.set({ ...edits.get(), pending: [{ id: 1, runbook: "review", kind: "start", title: "Review", timer: null }] });
  const html = draw(t, [RUNBOOK], "/work/runbooks/review");
  assert.match(html, /<p class="rbopening" role="status">Opening Review…<\/p>/);
  assert.doesNotMatch(html, /aria-selected="true"|class="rbook"|class="rbnew"/);
  assert.match(draw(t, [], "/work/runbooks/review"), /Opening Review…/);
  edits.set({ ...edits.get(), pending: [], note: { runbook: "review", text: "Review has not reached the list after 10 s." } });
  assert.match(draw(t, [], "/work/runbooks/review"), /<p class="note" role="status">Review has not reached the list after 10 s\.<\/p>/);
});

test("an address that names a runbook the list lacks says so, and shows no other runbook or its menus", (t) => {
  t.after(reset);
  const html = draw(t, [RUNBOOK], "/work/runbooks/nothing-here");
  assert.match(html, /<p class="rbopening" role="status">There is no runbook nothing-here here\.<\/p>/);
  assert.doesNotMatch(html, /aria-selected="true"|class="rbook"|iconbtn menu/);
  assert.match(draw(t, [RUNBOOK], "/work/runbooks"), /class="rbook"/, "the bare address shows the first");
});

test("the list of places keeps its focus while a write runs, and the CLI line quotes the title for the shell", (t) => {
  t.after(reset);
  const op = { position: 1, id: "s1-1", kind: "operational", operation: "command", title: "Run", status: "to do", gates: [], entries: [], pull_requests: [] };
  const opened = { runbook: { key: "runbook:flags", title: "Flags", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: 1, updated: null, steps: [op] };
  edits.set({ ...edits.get(), open: { runbook: "flags", step: "s1-1" }, busy: true });
  const html = draw(t, [opened], "/work/runbooks/flags");
  assert.match(html, /<select id="[^"]+" aria-disabled="true">/);
  edits.set({ ...edits.get(), open: null, busy: false, newing: true, draft: { title: 'a"; rm -rf ~; "', lines: "", repo: "" } });
  assert.match(draw(t, [opened], "/work/runbooks/flags"), /<code>priory runbook new --title &#x27;a&quot;; rm -rf ~; &quot;&#x27; &lt; list\.txt<\/code>/);
});

test("a runbook an agent's task opened names the task and offers Talk: Say while it runs, Add once it ended", (t) => {
  const opened = (talk) => ({ runbook: { key: "runbook:review", title: "Review", issue: null, task: "cli:review", by: "ana", opened: "2026-11-21T09:00:00Z", closed: null, talk }, done: 0, total: 0, updated: "2026-11-21T09:00:00Z", steps: [], notes: [] });
  const active = draw(t, [opened({ id: 7, active: true })], "/work/runbooks/review");
  assert.match(active, /Opened by ana through task <a class="mono" href="\/tasks\/7">cli:review<\/a>\.<\/p><\/div><div class="rbacts"><a class="btn secondary" href="\/tasks\/7#say">Talk<\/a><button type="button" class="btn secondary" id="rb-add"/);
  cache.clear();
  const ended = draw(t, [opened({ id: 7, active: false })], "/work/runbooks/review");
  assert.match(ended, /cli:review<\/a>, which ended\.<\/p><\/div><div class="rbacts"><button type="button" class="btn secondary">Talk<\/button><button type="button" class="btn secondary" id="rb-add"/);
  cache.clear();
  const elsewhere = draw(t, [opened(null)], "/work/runbooks/review");
  assert.match(elsewhere, /Opened by ana through task <span class="mono">cli:review<\/span>\.<\/p><\/div>/);
  assert.doesNotMatch(elsewhere, /Talk/);
});

test("a runbook a person opened has no Talk", (t) => {
  const html = draw(t, [{ runbook: { key: "runbook:backfill", title: "Backfill", issue: null, task: null, by: "bo", opened: "2026-11-21T09:00:00Z", closed: null, talk: null }, done: 0, total: 0, updated: "2026-11-21T09:00:00Z", steps: [], notes: [] }], "/work/runbooks/backfill");
  assert.match(html, /Opened by bo\.<\/p><\/div><div class="rbacts"><button type="button" class="btn secondary" id="rb-add"/);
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

const op = (position, title, extra = {}) => ({ position, id: `s1-${position}`, kind: "operational", operation: "command", title, status: "to do", command: null, environment: null, by: "ana", gates: [], entries: [], pull_requests: [], ...extra });
const backfill = (steps, notes = []) => ({ runbook: { key: "runbook:invoice", title: "Invoice API review", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: steps.length, updated: null, steps, notes });
const gated = [
  op(1, "Split the invoice model", { status: "done", done_by: "ana" }),
  op(2, "Backfill invoice numbers", { command: "bin/rails invoices:backfill_numbers", environment: "prod" }),
  op(3, "Read invoices", { gates: [{ after: "s1-2", after_position: 2, moment: "start", met: false }] }),
  op(4, "Write invoices", { gates: [{ after: "s1-1", after_position: 1, moment: "start", met: true }] }),
];

test("a gate that holds is a line in the rung it holds, whose word waits on it; one that is met turns quiet", (t) => {
  const html = draw(t, [backfill(gated)], "/work/runbooks/invoice");
  assert.match(html, /<li class="rung rbstep" data-state="waiting">.*?Read invoices<\/button><\/span><span class="rword">Waits on step 2<\/span>.*?<p class="rbgate"><svg[^]*?<\/svg>Waits on step 2, Backfill invoice numbers<\/p>/);
  assert.match(html, /Write invoices<\/button><\/span><span class="rword">To do<\/span>.*?<p class="rbgate met"><svg[^]*?<\/svg>Waits on step 1, Split the invoice model<\/p>/);
  assert.match(html, /<p class="rbprs"><code class="cmd">bin\/rails invoices:backfill_numbers<\/code><span class="tag">prod<\/span><\/p>/);
  assert.match(html, /1 of 4 steps done/);
  assert.match(html, /<button type="button" class="btn secondary" id="rb-close" aria-disabled="false">Close runbook<\/button>/);
});

test("once every step is done the progress says All N steps done, and Close runbook is the primary; a batch's runbook has no Close", (t) => {
  const html = draw(t, [backfill([op(1, "A", { status: "done" }), op(2, "B", { status: "merged" })])], "/work/runbooks/invoice");
  assert.match(html, /<p class="meta">Opened by ana\.<\/p>/);
  assert.match(html, /aria-label="All 2 steps done"/);
  assert.match(html, /<button type="button" class="btn primary" id="rb-close" aria-disabled="false">Close runbook<\/button>/);
  cache.clear();
  assert.doesNotMatch(draw(t, [RUNBOOK], "/work/runbooks/4"), /rb-close/);
});

test("a picked step opens the panel: Step N of M, its command with Copy and Edit, who waits on it, and Done at its foot", (t) => {
  edits.set({ ...edits.get(), side: { runbook: "invoice", step: "s1-2" } });
  t.after(() => edits.set({ ...edits.get(), side: null, armed: null }));
  const html = draw(t, [backfill(gated)], "/work/runbooks/invoice");
  assert.match(html, /<div class="list page rbpage rbopen">/);
  assert.match(html, /<li class="rung rbstep picked" data-state="next">/);
  assert.match(html, /<aside class="rbside" aria-labelledby="rbside-title"><div class="shead"><h2 id="rbside-title" tabindex="-1"><small>Step 2 of 4<\/small>Backfill invoice numbers<\/h2><button type="button" class="iconbtn" aria-label="Close">/);
  assert.match(html, /<pre class="rbcmd">bin\/rails invoices:backfill_numbers<\/pre><div class="rbrow"><button type="button" class="btn secondary"><svg[^]*?<\/svg>Copy<\/button><button type="button" class="btn secondary" id="[^"]+" aria-disabled="false"><svg[^]*?<\/svg>Edit<\/button><\/div>/);
  assert.match(html, /<p class="gateinfo"><svg[^]*?<\/svg>Step 3, Read invoices, waits on this step\.<\/p>/);
  assert.match(html, /<dt>Kind<\/dt><dd>command<\/dd><dt>Written by<\/dt><dd>ana<\/dd>/);
  assert.match(html, /<div class="foot"><button type="button" class="btn primary" id="[^"]+" aria-disabled="false"><svg[^]*?<\/svg>Done<\/button><\/div><\/aside>/);
  edits.set({ ...edits.get(), armed: { act: "done", runbook: "invoice", step: "s1-2", at: Date.now(), timer: null } });
  cache.clear();
  assert.match(draw(t, [backfill(gated)], "/work/runbooks/invoice"), /class="btn primary act armed" id="[^"]+"><span><small>Tap again to mark it done<\/small>Done<\/span><svg class="drain"/);
});

test("Copy says Copied for the step and command it copied, and Copy at the first draw of another step or command", (t) => {
  const steps = [...gated, op(5, "Check invoice numbers", { command: "bin/rails invoices:check_numbers" })];
  const copy = (html) => html.match(/<pre class="rbcmd">[^<]*<\/pre><div class="rbrow"><button type="button" class="btn secondary"><svg[^]*?<\/svg>(Copy|Copied)<\/button>/)?.[1];
  const panel = (step, listed = steps) => {
    edits.set({ ...edits.get(), side: { runbook: "invoice", step } });
    cache.clear();
    return copy(draw(t, [backfill(listed)], "/work/runbooks/invoice"));
  };
  edits.set({ ...edits.get(), copied: { runbook: "invoice", step: "s1-2", command: "bin/rails invoices:backfill_numbers" } });
  t.after(() => edits.set({ ...edits.get(), side: null, copied: null }));
  assert.equal(panel("s1-2"), "Copied");
  assert.equal(panel("s1-5"), "Copy");
  assert.equal(panel("s1-2", steps.map((step) => (step.id === "s1-2" ? { ...step, command: "bin/rails invoices:backfill_all" } : step))), "Copy");
});

test("a step done by hand offers Undo done, and on a phone the panel is a sheet over the page", (t) => {
  edits.set({ ...edits.get(), side: { runbook: "invoice", step: "s1-1" } });
  t.after(() => edits.set({ ...edits.get(), side: null }));
  const html = draw(t, [backfill(gated)], "/work/runbooks/invoice", { size: "compact" });
  assert.doesNotMatch(html, /rbopen|<aside/);
  assert.match(html, /<dialog class="sheet rbsheet" aria-labelledby="rbside-title"><div class="shead"><h2 id="rbside-title" tabindex="-1"><small>Step 1 of 4<\/small>Split the invoice model<\/h2>/);
  assert.match(html, /<dt>Done by<\/dt><dd>ana<\/dd>/);
  assert.match(html, /<div class="foot"><button type="button" class="btn secondary" id="[^"]+" aria-disabled="false"><svg[^]*?<\/svg>Undo done<\/button><\/div><\/dialog>/);
});

test("Undo done stays off until the Done it replaces has folded", (t) => {
  edits.set({ ...edits.get(), side: { runbook: "invoice", step: "s1-1" }, pending: [{ id: 1, runbook: "invoice", kind: "done", step: "s1-1", body: {}, message: "00000000-0000-4000-8000-000000000001", late: false }] });
  t.after(() => edits.set({ ...edits.get(), side: null, pending: [] }));
  const html = draw(t, [backfill(gated)], "/work/runbooks/invoice");
  assert.match(html, /aria-disabled="true"><svg[^]*?<\/svg>Undo done<\/button>/);
});

// A dialog as the browser has it: Escape cancels, then closes unless the page prevents it.
class Dialog extends EventTarget {
  open = true;
  showModal() {
    this.open = true;
  }
  close() {
    if (!this.open) return;
    this.open = false;
    this.dispatchEvent(new Event("close"));
  }
  escape() {
    const cancel = new Event("cancel", { cancelable: true });
    this.dispatchEvent(cancel);
    if (!cancel.defaultPrevented) this.close();
  }
}

test("the phone's sheet and the page's state close together, by Escape, a tap outside or the browser", (t) => {
  globalThis.requestAnimationFrame = (run) => run();
  t.after(() => delete globalThis.requestAnimationFrame);
  const sheet = new Dialog();
  // The Edit form opened from a step's detail: closing it shows the detail again.
  const state = { open: true, keep: false, shows: "form" };
  const close = () => {
    state.shows = state.shows === "form" ? "detail" : null;
    state.open = Boolean(state.shows);
    if (!state.open) sheet.close();
  };
  const stop = followSheet(sheet, () => ({ ...state, close }));
  t.after(stop);
  sheet.escape();
  assert.deepEqual([state.shows, sheet.open], ["detail", true], "Escape closes the form and the sheet shows the step");
  sheet.escape();
  assert.deepEqual([state.shows, sheet.open], [null, false]);

  Object.assign(state, { open: true, keep: true, shows: "form" });
  sheet.showModal();
  const tap = new Event("click");
  Object.defineProperty(tap, "target", { value: sheet });
  sheet.dispatchEvent(tap);
  assert.deepEqual([state.shows, sheet.open], ["form", true], "a tap outside keeps a form the person typed in");
  state.keep = false;
  const again = new Event("click");
  Object.defineProperty(again, "target", { value: sheet });
  sheet.dispatchEvent(again);
  assert.deepEqual([state.shows, sheet.open], ["detail", true]);

  Object.assign(state, { shows: "form" });
  sheet.close();
  assert.deepEqual([state.shows, sheet.open], ["detail", true], "a close by the browser is followed, and the sheet opens again on the step");
});

test("Edit opens the step form in the panel: the kind, its fields, the place, the box for the step after it, Cancel and Save step", (t) => {
  openForm("invoice", gated, gated[1]);
  t.after(() => forms.set({ ...forms.get(), drafts: {} }));
  const html = draw(t, [backfill(gated)], "/work/runbooks/invoice");
  assert.match(html, /<aside class="rbside" aria-labelledby="rbside-title"><form class="rbform" aria-labelledby="rbside-title"><div class="shead"><h2 id="rbside-title" tabindex="-1"><small>Step 2 of 4<\/small>Edit step 2<\/h2>/);
  assert.match(html, /<div class="seg" role="radiogroup" aria-label="Kind"><button type="button" role="radio" aria-checked="false" tabindex="-1">Pull request<\/button><button type="button" role="radio" aria-checked="true" tabindex="0">Command<\/button><button type="button" role="radio" aria-checked="false" tabindex="-1">Other…<\/button><\/div>/);
  assert.match(html, /<textarea id="rbform-command" autoComplete="off" class="mono" rows="3" spellCheck="false" autoCapitalize="off">bin\/rails invoices:backfill_numbers<\/textarea>/);
  assert.match(html, /<option value="top">At the top<\/option><option value="s1-1" selected="">After step 1, Split the invoice model<\/option>/);
  assert.doesNotMatch(html, /At the end/, "an edit keeps the step in the list");
  assert.match(html, /<label class="check"><input type="checkbox" id="rbform-waits" checked=""\/>Step 3, Read invoices, waits on this step<\/label>/, "the box names the step it gates");
  assert.match(html, /<div class="foot"><button type="button" class="btn secondary">Cancel<\/button><button type="submit" class="btn primary" data-sendkey="" aria-keyshortcuts="Control\+Enter Meta\+Enter" aria-disabled="false">Save step<kbd class="sendkbd" aria-hidden="true">Ctrl Enter<\/kbd><\/button><\/div><\/form><\/aside>/);
});

test("the notes list each note with who wrote it and a Remove, and the note field keeps what was typed", (t) => {
  forms.set({ ...forms.get(), notes: { invoice: "Half a note" } });
  t.after(() => forms.set({ ...forms.get(), notes: {} }));
  const html = draw(t, [backfill(gated, [{ id: "n1", text: "Run the backfill after 11:00", by: "ana", written: null }])], "/work/runbooks/invoice");
  assert.match(html, /<div class="rbnotes"><h3>Notes<\/h3><ul><li><p>Run the backfill after 11:00<small>ana<\/small><\/p><button type="button" class="ghost" id="[^"]+" aria-disabled="false">Remove<\/button><\/li><\/ul>/);
  assert.match(html, /<textarea id="rbnote-invoice" rows="2" placeholder="Add a note" autoComplete="off">Half a note<\/textarea><button type="submit" class="btn secondary" data-sendkey="" aria-keyshortcuts="Control\+Enter Meta\+Enter" aria-disabled="false">Add note<kbd class="sendkbd" aria-hidden="true">Ctrl Enter<\/kbd><\/button>/);
});

test("no runbook key acts in a field or under an open sheet, and the device setting turns each off but Enter", async (t) => {
  const { pressed } = await import("../hooks/useShortcuts.js");
  const { entries, register } = await import("../registry.js");
  const { work: entry } = await import("../entries/work.js");
  const { cursor, showRunbook } = await import("../runbookkeys.js");
  const { setKeys } = await import("../components/KeysSheet.jsx");
  const op = (position, title) => ({ position, id: `s1-${position}`, kind: "operational", operation: "command", title, status: "to do", gates: [], entries: [], pull_requests: [] });
  const steps = [op(1, "Turn the flag on"), op(2, "Check the totals")];
  const was = [...entries];
  const { querySelector } = document;
  globalThis.requestAnimationFrame = () => {};
  location.pathname = "/work/runbooks/flags";
  register([entry]);
  showRunbook({ tabs: ["flags"], at: "flags", title: "Flags", batch: false, order: steps, steps, compact: false });
  t.after(() => {
    register(was);
    setKeys(true);
    showRunbook(null);
    cursor.set({});
    edits.set({ ...edits.get(), side: null, armed: null });
    document.querySelector = querySelector;
    delete location.pathname;
  });
  const body = { closest: () => null };
  const press = (key, target = body) => pressed(null, "/", null)({ key, target, preventDefault() {} });
  const nothing = () => assert.deepEqual([cursor.get(), edits.get().armed, edits.get().open, forms.get().drafts.flags], [{}, null, null, undefined]);

  for (const key of ["j", "a", "x", "D", "J", "m", "e", "]"]) press(key, { closest: (selector) => (selector.includes("input") ? {} : null) });
  nothing();
  document.querySelector = (selector) => (selector === "dialog[open]" ? {} : null);
  for (const key of ["j", "a", "x", "D", "m"]) press(key);
  nothing();
  document.querySelector = querySelector;
  for (const held of ["ctrlKey", "altKey", "metaKey"]) for (const key of ["j", "a", "x", "D", "J", "m", "Enter"]) pressed(null, "/", null)({ key, target: body, [held]: true, preventDefault() {} });
  nothing();
  setKeys(false);
  for (const key of ["j", "a", "x", "D", "J", "m", "e", "["]) press(key);
  nothing();

  cursor.set({ flags: "s1-1" });
  press("Enter");
  assert.deepEqual(edits.get().side, { runbook: "flags", step: "s1-1" }, "Enter is no character key, so the setting leaves it on");
  setKeys(true);
  press("j");
  assert.deepEqual(cursor.get(), { flags: "s1-2" });
});

test("the step under the cursor has a ring, and a wide screen ends with the runbook's key hint bar", async (t) => {
  const { cursor } = await import("../runbookkeys.js");
  const op = (position, title) => ({ position, id: `s1-${position}`, kind: "operational", operation: "command", title, status: "to do", command: null, environment: null, gates: [], entries: [], pull_requests: [] });
  const opened = { runbook: { key: "runbook:flags", title: "Flags", issue: null, by: "ana", opened: "2026-11-21T08:00:00Z", closed: null }, done: 0, total: 2, updated: null, notes: [], steps: [op(1, "Turn the flag on"), op(2, "Check the totals")] };
  cursor.set({ flags: "s1-2" });
  t.after(() => cursor.set({}));
  const html = draw(t, [opened], "/work/runbooks/flags");
  assert.equal(html.match(/class="rung rbstep cursor"/g).length, 1);
  assert.match(html, /<li class="rung rbstep cursor" data-state="next"><span class="rnode" aria-hidden="true">.*?<\/span><div class="rgbody"><div class="rghead"><span class="rtitle"><button type="button" class="tt" id="[^"]+">Check the totals</);
  assert.match(html, /<input type="search" data-search="true"/);
  const bar = html.match(/<div class="keys">(.*?)<\/div>/)[1];
  const hints = [...bar.matchAll(/<(?:span|button[^>]*)>(.*?)<\/(?:span|button)>/g)].map(([, hint]) => hint.replace(/<kbd>([^<]+)<\/kbd>/g, "$1 "));
  assert.deepEqual(hints, ["J K move", "A add", "E edit", "X done", "Shift J K reorder", "M menu", "/ filter", "? all keys"]);
  assert.doesNotMatch(draw(t, [opened], "/work/runbooks/flags", { size: "compact" }), /class="keys"/);
});
