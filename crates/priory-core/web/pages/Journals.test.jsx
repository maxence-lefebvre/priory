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
const { Journals } = await import("./Journals.jsx");
const { cache } = await import("../data.js");
const { Place } = await import("./place.js");
const { journalEntries, journals } = await import("../reads/journals.js");
const { abbotOwners } = await import("../reads/abbots.js");

const LIMIT = 8 * 1048576;
const HOSTILE = '<img src=x onerror="alert(1)">';
const JOURNAL = { trigger: "daily", entries: 2, documents: 0, bytes: 0.9 * LIMIT, limit: LIMIT, written: "2026-11-28T07:42:00Z", keep: 500, reads: ["ci-report"], summary: HOSTILE };
const ENTRIES = [
  { id: "e2", kind: "note", body: { summary: "<b>bold</b> claim", html: HOSTILE }, task: "", runner: null, written: "2026-11-28T07:42:00Z", task_id: null },
  { id: "e1", kind: "run", body: "<script>alert(2)</script>\nsecond line", task: "github:o/r#1", runner: "a", written: "2026-11-28T07:40:00Z", task_id: 4 },
];

function draw(t, href, { listed = [JOURNAL], entries = ENTRIES } = {}) {
  cache.setQueryData(journals().queryKey, { journals: listed });
  cache.setQueryData(journalEntries("daily", null).queryKey, { pages: [{ trigger: "daily", kinds: ["note", "run"], entries, next: null }], pageParams: [null] });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size: "wide", href }}><Journals /></Place.Provider></QueryClientProvider>);
}

test("HTML-looking bodies and summaries render as text, never as elements", (t) => {
  const list = draw(t, "/journals");
  assert.match(list, /&lt;img src=x onerror=&quot;alert\(1\)&quot;&gt;/);
  const page = draw(t, "/menu/journals/daily");
  assert.doesNotMatch(page, /<img|<script|<b>/);
  assert.match(page, /<p class="jsum">&lt;b&gt;bold&lt;\/b&gt; claim<\/p>/);
  assert.equal(page.match(/class="jsum"/g).length, 1, "a string body is its own summary, so it shows once");
  // A string body is markdown, and a raw HTML block shows as its text.
  assert.match(page, /<div class="jbody jmd"><div class="md"><p>&lt;script&gt;alert\(2\)&lt;\/script&gt;<\/p><p>second line<\/p><\/div><\/div>/);
  assert.match(page, /<time [^>]+>[^<]+<\/time><button type="button" class="ghost jsrc" aria-pressed="false">Source<\/button><\/p>/, "Source ends the entry's head line");
});

test("a trigger's page opens with one line of usage, keep and reads, a kind menu, then its documents", (t) => {
  const html = draw(t, "/menu/journals/daily");
  assert.match(html, /<p class="jline"><span class="t-warn">Journal, 7.2 MB of 8 MB<\/span>, keeps its newest 500 entries\. Also reads <span><a class="mono" href="\/journals\/ci-report">ci-report<\/a><\/span><\/p>/);
  assert.match(html, /<p class="note warn">Writes past 8 MB fail\./);
  assert.match(html, /<h2 class="ah" id="documents">Documents <span class="t-dim num">0<\/span><\/h2>/);
  assert.match(html, /<div class="jmenus"><label class="chip"><span>Kind<\/span><select><option value="" selected="">All kinds<\/option><option value="note">note<\/option>/);
  assert.match(html, /<a class="mono" href="\/tasks\/4">task github:o\/r#1<\/a>/);
  assert.match(html, /imported by a person/);
});

test("no journal and no entry each say how one is written", (t) => {
  assert.match(draw(t, "/journals", { listed: [] }), /No journals yet\. An automation writes one with <code>journal_append<\/code>/);
  assert.match(draw(t, "/menu/journals/daily", { entries: [] }), /No entries in daily\. Its runs add one each time they call <code>journal_append<\/code>/);
});

test("an old journal address draws nothing to open until it moves, and a link to one entry marks that entry", (t) => {
  assert.doesNotMatch(draw(t, "/journals/daily"), /jentry|Source/, "it waits for what the abbots own");
  const html = draw(t, "/menu/journals/daily#entry-e1");
  assert.match(html, /<li class="jentry" data-id="e1" id="entry-e1" aria-current="true">/);
  assert.match(html, /<li class="jentry" data-id="e2" id="entry-e2">/);
});

test("once the abbots' read failed, an old journal address draws its journal, also while it is read again", (t) => {
  // A new observer reads a failed query again, and the read in flight clears its error: the page
  // waited again, unmounted the journal and read again, in a loop.
  cache.setQueryData(["views"], { abbots: [{ id: "lookout" }] });
  const owners = cache.getQueryCache().build(cache, abbotOwners(["lookout"]));
  owners.setState({ status: "pending", fetchStatus: "fetching", error: null, errorUpdatedAt: Date.now(), fetchFailureCount: 1 });
  assert.match(draw(t, "/journals/daily"), /<li class="jentry" data-id="e1"/);
});
