import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules these pages import read the device's storage and the page as they load.
const sheet = { addEventListener() {}, open: false };
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => sheet, documentElement: { dataset: {} } },
  addEventListener() {},
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { client, keyOf } = await import("../queries.js");
const { history } = await import("../reads/history.js");
const { History } = await import("./History.jsx");
const { Place } = await import("./place.js");

const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const ITEMS = [
  { kind: "autopilot", at: ago(20), task: 12, key: "linear:ENG-231", line: "Which page size?", ask: 41, answer: "50", by: "autopilot", why: "The plan says so." },
  { kind: "merge", at: ago(10), task: 19, key: "ENG-219", line: "acme/shop#211 merged", pull_request: "acme/shop#211", runner: null },
  { kind: "merge", at: ago(30), task: null, key: "ENG-201", line: "acme/shop#209 merged", pull_request: "acme/shop#209", runner: "desktop" },
];
const page = (items, more = false) => ({ since: ago(120), visit: ago(120), items, more, next: more ? "c1" : null, spend: { usd: 6.12, caps: [] }, revision: 1 });

function draw(t, { href = "/history", pages = [page(ITEMS)], size = "medium", reports = [] } = {}) {
  const cache = client({ api: () => new Promise(() => {}) });
  t.after(() => cache.clear());
  if (pages) cache.setQueryData(history(null).queryKey, { pages, pageParams: pages.map((_, at) => (at ? `c${at}` : null)) });
  cache.setQueryData(keyOf("reports"), reports);
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size, href, at: { here: "history" } }}><History /></Place.Provider></QueryClientProvider>);
}

test("what autopilot answered carries the double chevron and opens its ask, never the done check", (t) => {
  const html = draw(t);
  const answers = html.match(/<section><h2 class="gh">Answered for you.*?<\/section>/)[0];
  assert.match(answers, /<div class="row hrow" data-href="\/asks\/41"><svg class="mk auto" viewBox="0 0 16 16" role="img" aria-label="Answered by autopilot">/);
  assert.ok(!answers.includes("mk done"));
  assert.match(html, /<section><h2 class="gh">Landed<span class="count">2<\/span><\/h2><div class="row hrow" data-href="\/tasks\/19"><svg class="mk done"/);
});

test("the head says since when, counts what landed, and the foot says what another runner keeps", (t) => {
  const html = draw(t);
  assert.match(html, /<header class="hhead"><div><h2>Since \d\d:\d\d[^<]*<\/h2><p>\d h \d+ min\.<\/p><\/div><ul class="tally"><li><b class="num">2<\/b>merged<\/li><li><b class="num">1<\/b>answered for you<\/li><li><b class="num">0<\/b>failed<\/li><li><b class="num">\$6\.12<\/b>spent<\/li><\/ul>/);
  assert.match(html, /<span>on desktop<\/span>/, "another runner's merge names it");
  assert.match(html, /<p class="note hfoot">Another runner&#x27;s answers, failures and posted notes stay on that runner/);
});

test("with no older page to load, a report older than every row still joins its group", (t) => {
  const html = draw(t, { reports: [{ task: 21, date: "2026-12-25", greeting: "Good morning", put: ago(90), runner: null }] });
  assert.match(html, /<h2 class="gh">Reports and journals<span class="count">1<\/span><\/h2><div class="row hrow" data-href="\/history\?report=21">/);
  assert.ok(!html.includes(">Earlier<"));
});

test("an older page's rows go under the groups, with a button for the next", (t) => {
  const older = { kind: "merge", at: ago(300), task: 5, key: "ENG-5", line: "acme/shop#5 merged", pull_request: "acme/shop#5", runner: null };
  const html = draw(t, { pages: [page(ITEMS, true), page([older], true)] });
  assert.match(html, /Landed<span class="count">2<\/span>.*<section><h2 class="gh">Earlier<span class="count">1<\/span><\/h2><div class="row hrow" data-href="\/tasks\/5">/);
  assert.match(html, /<b class="num">3\+<\/b>merged/, "each page is since the visit, and more wait");
  assert.match(html, /<button type="button" class="btn secondary hmore">Show older entries<\/button>/);
});

test("nothing since the visit says what shows here; a read not answered yet draws nothing for 300 ms", (t) => {
  assert.match(draw(t, { pages: [page([])] }), /<p class="empty">Nothing happened for you since \d\d:\d\d[^.]*\. Merges, answers made for you, failures, reports and journal entries show here\.<\/p>/);
  assert.match(draw(t, { pages: null }), /<nav class="views" aria-label="Filters">.*<\/nav><div class="scroll"><\/div><\/div>$/);
});

test("each filter and lens lives in the address and marks its chip", (t) => {
  const chips = (href) => [...draw(t, { href }).matchAll(/<a href="([^"]+)" aria-current="true">/g)].map(([, link]) => link);
  assert.deepEqual(chips("/history"), ["/history"]);
  assert.deepEqual(chips("/history?kind=snoozed"), ["/history?kind=snoozed"]);
  assert.deepEqual(chips("/history?lens=attention"), ["/history?lens=attention"]);
  assert.match(draw(t, { href: "/history?kind=report", reports: [{ task: 21, date: "2026-12-25", greeting: "Good morning", put: ago(60), runner: "laptop" }] }), /<div class="row hrow" data-href="\/history\?report=21"><svg class="ico s15".*<a href="\/history\?report=21">Good morning<\/a>.*<span>on laptop<\/span>/);
  assert.match(draw(t, { href: "/history?report=21" }), /<h1>Report<\/h1>/);
});
