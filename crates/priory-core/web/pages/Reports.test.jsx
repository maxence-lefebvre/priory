import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";
import fixture from "../fixtures/report.json";

// The data modules, whose store of what to read this page shares, read these as they load.
const element = { addEventListener() {}, open: false };
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => element, documentElement: { dataset: {} } },
  addEventListener() {},
});
const { client, keyOf } = await import("../queries.js");
const { setFailed } = await import("../session.js");
const { askFor } = await import("../data.js");
const { Place } = await import("./place.js");
const { Reports } = await import("./Reports.jsx");
const { where } = await import("../frame.js");

const thread = { id: 5, author: "person", created: "2026-11-20T08:00:00Z", text: "why later?", resolved: false, replies: [{ id: 6, author: "agent", created: "2026-11-20T08:10:00Z", text: "needs a <b>repro</b>" }] };
const done = { id: 7, author: "lead", created: "2026-11-20T07:00:00Z", text: "seen", resolved: true, replies: [] };
const withThreads = (read) => structuredClone({
  ...read,
  report: { ...read.report, sections: read.report.sections.map((section) => ({ ...section, rows: section.rows.map((row) => (row.id === "eng-2413" ? { ...row, comments: [thread, done] } : row)) })) },
});
const READ = withThreads(fixture);

const REPORTS = [{ task: 1, date: "2026-11-20", put: "2026-11-20T07:00:00Z", greeting: "Bonjour, Sam" }, { task: 0, date: "2026-11-19", put: "2026-11-19T07:00:00Z", greeting: "Hi" }];

// The shelf counts its days from the real clock, held here at a day of its own.
const NOW = Date.parse("2026-11-25T09:00:00Z");
process.env.TZ = "UTC";
const held = new WeakSet();

function draw(t, { size = "wide", read = READ, reports = REPORTS, shown = "1", href = `/reports/${encodeURIComponent(shown)}`, pending = false, error = null, tasks = [{ id: 1, key: "cli:bonjour-1" }] } = {}) {
  const cache = client({ api: async () => ({}) });
  t.after(() => cache.clear());
  if (!held.has(t)) t.mock.timers.enable({ apis: ["Date"], now: NOW });
  held.add(t);
  askFor({ reportShown: shown });
  t.after(() => askFor({ reportShown: null }));
  const key = keyOf("report", { all: {}, reportShown: shown });
  if (error) cache.getQueryCache().build(cache, { queryKey: key }).setState({ status: "error", error });
  else if (!pending) cache.setQueryData(key, read);
  cache.setQueryData(["reports"], reports);
  cache.setQueryData(keyOf("tasks"), { tasks });
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size, href, at: where(href) }}><Reports /></Place.Provider></QueryClientProvider>);
}

test("a report draws its bar, its head, its section chips and its rows", (t) => {
  const html = draw(t);
  assert.match(html, /<div class="rread"><div class="panel report" role="region" aria-label="Report"><div class="rbar"><span class="rdate">Nov 20<\/span><span class="sp">/);
  assert.match(html, /<span class="sp"><\/span><button type="button" class="btn secondary">Next pick<\/button><button type="button" class="iconbtn" data-search-toggle="" aria-label="Search this report" aria-keyshortcuts="\/" aria-pressed="false">/);
  assert.match(html, /<div class="scroll" data-sections=""><header class="rhead"><p class="rgreet">Bonjour, Sam<\/p><div class="rp rhl"><h1 class="greet">Two fixes ship today, one pick waits<\/h1><\/div><p class="meta"><a class="mono" href="\/tasks\/1" title="task 1">[^<]+<\/a>\. Since /);
  assert.equal(html.match(/>Nov 20</g).length, 1, "the bar says the report's date, and the head does not say it again");
  assert.match(html, /<p class="prog"><progress max="4" value="2" aria-label="Picks agreed"><\/progress><span class="num">2 of 4 agreed<\/span><\/p><\/header>/);
  assert.match(html, /<nav class="jump" aria-label="Sections"><a href="#report-0" aria-current="true">Reading<span class="num">2<\/span><\/a><a href="#report-1" aria-current="false">/);
  assert.match(html, /<section class="sect" id="report-2" aria-labelledby="report-2-title"><h2 class="sh" id="report-2-title">Sentry<span class="meta num">3<\/span><\/h2><div class="rfilter"><div role="group" aria-label="Show in Sentry"><button type="button" aria-pressed="true">All<span class="num">2<\/span><\/button>/);
  assert.match(html, /<div role="group" aria-label="Recommends in Sentry"><span class="cap">Recommends<\/span><button type="button" aria-pressed="false">Take<span class="num">1<\/span><\/button><button type="button" aria-pressed="false">Later<span class="num">1<\/span><\/button><\/div><button type="button" class="btn primary" aria-disabled="false">Pick all recommended<span class="num">1<\/span><\/button>/);
  assert.match(html, /<h2 class="sh" id="report-4-title">Blocked<span class="meta num">2<\/span><\/h2><ol class="rrows">/, "a section without a pick has no chips");
  assert.match(html, /<div class="rl1"><div class="rtext"><span class="mdl">Yesterday: merged the MCP v2 plan review[^<]*<br\/?>Today: [^<]*&lt;b&gt;not html&lt;\/b&gt;<\/span><\/div><\/div>/, "agent text stays text");
  assert.match(html, /<p class="rl2"><span class="rmeta" title="opentelemetry.io, 8 min">opentelemetry.io, 8 min<\/span><\/p>/, "the meta keeps its full text in its title");
});

test("a pick is open, agreed with a Change, or applied", (t) => {
  const html = draw(t);
  const id = (...parts) => encodeURIComponent(JSON.stringify(parts)).replace(/[%()]/g, (c) => `\\${c}`);
  assert.match(html, /<p class="note rpicked"><svg class="ico s15"[^>]*>.*?<\/svg><span><b>Picked Take\.<\/b> <span class="mdl">requested task cli:ENG-2409<\/span><\/span><\/p>/);
  assert.match(html, new RegExp(`<div class="rpick" role="group" aria-label="Pick for ENG-2413"><button type="button" id="${id("pick", "2026-11-20_sentry_eng-2413", "Take")}" class="" aria-pressed="false" aria-disabled="false">Take</button>`));
  assert.match(html, new RegExp(`id="${id("pick", "2026-11-20_sentry_eng-2413", "Later")}" class="rec" aria-label="Later, recommended" aria-pressed="false"`), "the recommended option is marked, with no note");
  assert.match(html, /<span><b>Picked Take\.<\/b> <span class="mdl">Waiting for the workflow to apply it\.<\/span><\/span><button type="button" id="[^"]+" class="ghost">Change<\/button><\/p>/);
});

test("a person's comment in a thread shows as typed, and an agent's as markdown", (t) => {
  const typed = ["Fix __init__.py", "src/**/*.ts", String.raw`C:\_tmp\*.log`, "two\nlines"];
  const said = { ...thread, text: typed[0], replies: [...typed.slice(1).map((text, at) => ({ id: 20 + at, author: "person", created: thread.created, text })), { id: 30, author: "agent", created: thread.created, text: "Fixed in **one** place." }] };
  const read = structuredClone({ ...READ, report: { ...READ.report, sections: READ.report.sections.map((section) => ({ ...section, rows: section.rows.map((row) => (row.id === "eng-2413" ? { ...row, comments: [said] } : row)) })) } });
  const html = draw(t, { read });
  for (const text of typed) assert.ok(html.includes(`<p class="rsay typed">${text.replace("\n", "<br/>")}</p>`) || html.includes(`<p class="rsay typed">${text}</p>`), text);
  assert.match(html, /<div class="rsay"><div class="md"><p>Fixed in <strong>one<\/strong> place\.<\/p><\/div><\/div>/);
});

test("a row's threads take a reply, a resolve or a reopen, and the toolbar's one Comment button replaces each row's", (t) => {
  const html = draw(t);
  assert.match(html, /<details class="rthreads"><summary><svg[^>]*>.*?<\/svg>2 comments<\/summary><div class="rthread" aria-label="Thread 5" data-thread="5"><ol><li><p class="rwho"><b>person<\/b> <span>[^<]+<\/span><\/p><p class="rsay typed">why later\?<\/p><\/li><li><p class="rwho"><b>agent<\/b> <span>[^<]+<\/span><\/p><div class="rsay"><div class="md"><p>needs a &lt;b&gt;repro&lt;\/b&gt;<\/p><\/div><\/div><\/li><\/ol>/);
  assert.match(html, /<p class="racts"><button type="button" id="reply-5" class="ghost" aria-disabled="false">Reply<\/button><button type="button" id="resolve-5" class="ghost" aria-disabled="false">Resolve<\/button><\/p><\/div>/);
  assert.match(html, /<p class="note rresolved"><svg[^>]*>.*?<\/svg><span>Resolved: seen<\/span><button type="button" id="reopen-7" class="ghost" aria-disabled="false">Reopen<\/button><\/p>/);
  assert.match(html, /<button type="button" class="btn secondary rcmt" aria-pressed="false" aria-keyshortcuts="C" aria-disabled="false"><svg[^>]*>.*?<\/svg>Comment<kbd aria-hidden="true">C<\/kbd><\/button><\/div>/);
  assert.equal(html.match(/>Comment</g).length, 1, "no row has a Comment button of its own");
});

test("a report whose task ended says comments are closed before anyone types, and stays readable", (t) => {
  const html = draw(t, { tasks: [{ id: 1, key: "cli:bonjour-1", state: "done" }] });
  assert.match(html, /<span class="rclosed"><svg[^>]*>.*?<\/svg><span>Comments closed<\/span><\/span><\/div>/);
  assert.match(html, /<div class="rnote"><svg[^>]*>.*?<\/svg><p><b>Comments are closed\.<\/b> This report&#x27;s task is done, so no agent reads new comments or replies\. The report stays readable\.<\/p><\/div>/);
  assert.ok(!html.includes(">Reply</button>"), "a reply would be refused too");
  assert.match(html, />Resolve<\/button>/, "resolving wakes no one, so it stays");
});

test("another runner's report links to its task there, and one cut on the log says where its sections are", (t) => {
  const remote = structuredClone({ ...READ, report: { ...READ.report, task: "desktop:41", runner: "desktop", key: "schedule:bonjour" } });
  const html = draw(t, { read: remote, shown: "desktop:41", reports: [{ ...REPORTS[0], task: "desktop:41", runner: "desktop" }] });
  assert.match(html, /<p class="meta"><a class="mono" href="\/tasks\/desktop:schedule%3Abonjour" title="task desktop:41">schedule:bonjour<\/a>\. Since /);
  assert.ok(!html.includes("more than the log carries"));
  const cut = structuredClone({ ...remote, report: { ...remote.report, sections: [], cut: 82000 } });
  assert.match(draw(t, { read: cut, shown: "desktop:41", reports: [{ ...REPORTS[0], task: "desktop:41", runner: "desktop" }] }), /<p class="empty">This report is 81 KB, more than the log carries, so its sections are only on runner desktop\.<\/p>/);
});

test("offline, nothing can be picked, changed or sent", (t) => {
  t.after(() => setFailed(null));
  setFailed("the connection dropped");
  const html = draw(t);
  assert.match(html, /<p class="note"><svg[^>]*>.*?<\/svg><span>Reconnect to pick\.<\/span><\/p>/);
  assert.ok(!html.includes(">Change</button>"));
  assert.ok(!html.includes('aria-disabled="false">Reply'));
});

test("a phone draws the report in the shelf's place, back to the shelf, and an address with no report links to every report", (t) => {
  assert.match(draw(t, { size: "compact", href: "/reports/1?day=2026-11-20" }), /^<div class="top"><a class="back" href="\/reports\?day=2026-11-20"><svg[^]*?<\/svg>Reports<\/a><span class="sp"><\/span><button[^]*?data-action="search-open"[^]*?<\/button><button type="button" class="iconbtn" data-action="add-open"[^]*?<\/button><\/div><div class="panel report"/);
  assert.match(draw(t, { read: null }), /<div class="rread"><div class="panel" role="region" aria-label="Report"><p class="empty">No report has this address\. <a href="\/reports">See every report<\/a>\.<\/p><\/div><\/div><\/div>$/);
});

test("the shelf lists the reports by day beside the reader, marks the one shown, and keeps the day picked", (t) => {
  const html = draw(t, { href: "/reports?week=2026-11-21" });
  assert.match(html, /^<div class="reports"><div class="list" role="region" aria-label="Reports">/);
  assert.match(html, /<nav aria-label="Days, Sun 15 Nov to Sat 21 Nov"><a class="iconbtn" href="\/reports\?week=2026-11-14" data-step="earlier" aria-label="Earlier week" aria-keyshortcuts="\[">/);
  assert.match(html, /<li><a href="\/reports\?day=2026-11-20&amp;week=2026-11-21"><span class="wd">Fri<\/span> <b class="num">20<\/b><span class="num cnt" aria-hidden="true">1<\/span><span class="visually-hidden">, 1 report<\/span><\/a><\/li>/, "a day's name is its words, then its count");
  assert.match(html, /<section aria-label="Fri 20 Nov"><h2 class="gh">Fri 20 Nov<span class="count">1<\/span><\/h2><a class="srow" href="\/reports\/1\?week=2026-11-21" aria-current="page" data-rank="0"><span class="stile none" aria-hidden="true"><\/span><span class="sl1"><b><span class="udot" aria-hidden="true"><\/span><span class="visually-hidden">Unread: <\/span>Bonjour, Sam<\/b><time [^>]*>07:00<\/time><\/span><\/a><\/section><section aria-label="Thu 19 Nov">/, "with no report named, the reader shows the shelf's first, unread");
  assert.match(html, /<div class="rread"><div class="panel report"/);
  const picked = draw(t, { href: "/reports/0?day=2026-11-19&week=2026-11-21" });
  assert.deepEqual([...picked.matchAll(/<a class="srow" href="([^"]+)"( aria-current="page")?/g)].map(([, link, current]) => `${link}${current ? " current" : ""}`), ["/reports/0?day=2026-11-19&amp;week=2026-11-21 current"]);
  assert.match(picked, /<a class="wall" href="\/reports\?week=2026-11-21">Show every day<\/a>/);
  assert.match(draw(t, { size: "compact", href: "/reports" }), /^<div class="top"><h1>Reports<\/h1>[^]*<a class="srow" href="\/reports\/1"[ >]/, "a phone draws the shelf alone");
  assert.match(draw(t, { reports: [], href: "/reports" }), /<p class="empty">No report yet\./);
});

test("a report not read yet draws no empty text, and a failed first read names the report with a Retry", (t) => {
  const loading = draw(t, { pending: true });
  assert.match(loading, /<div class="rread"><div class="panel" role="region" aria-label="Report"><\/div><\/div><\/div>$/);
  const failed = draw(t, { error: Object.assign(new Error("/api/reports/latest answered 503"), { path: "/api/reports/latest", status: 503 }) });
  assert.match(failed, /<div class="panel" role="region" aria-label="Report"><div class="pagestate" role="alert"><svg[^]*?<\/svg><h2>Could not load the report<\/h2><p>The daemon on this runner did not answer\. Check that <code>priory serve<\/code> or the daemon runs, then retry\.<\/p><div class="acts"><button type="button" class="btn primary">Retry<\/button><a class="btn secondary" href="\/">Open the Desk<\/a><\/div><p class="more">Details: GET \/api\/reports\/latest, 503\.<\/p><\/div><\/div><\/div><\/div>$/);
  assert.doesNotMatch(failed, /No report has this address/);
});
