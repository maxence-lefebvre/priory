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
  const page = draw(t, "/journals/daily");
  assert.doesNotMatch(page, /<img|<script|<b>/);
  assert.match(page, /<p class="jsum">&lt;b&gt;bold&lt;\/b&gt; claim<\/p>/);
  assert.match(page, /<p class="jsum">&lt;script&gt;alert\(2\)&lt;\/script&gt;<\/p>/, "a summary falls back to the first line");
  // A string body is markdown, and a raw HTML block shows as its text.
  assert.match(page, /<div class="jbody jmd"><div class="md"><p>&lt;script&gt;alert\(2\)&lt;\/script&gt;<\/p><p>second line<\/p><\/div><\/div><button type="button" class="ghost" aria-pressed="false">Source<\/button>/);
});

test("a trigger's page shows its usage near the limit, keep, reads, tabs and kind chips", (t) => {
  const html = draw(t, "/journals/daily");
  assert.match(html, /<span class="jbar near wide" role="img" aria-label="7.2 MB of 8 MB used">/);
  assert.match(html, /<p class="note warn">7.2 MB of 8 MB. Writes past 8 MB fail\./);
  assert.match(html, /Keeps its newest 500 entries\. Also reads the journal of <span><a class="mono" href="\/journals\/ci-report">ci-report<\/a><\/span>\./);
  assert.match(html, /<a role="tab" href="\/journals\/daily" aria-selected="true">Entries <span class="num">2<\/span><\/a>/);
  assert.match(html, /<button type="button" class="kind" aria-pressed="true">All kinds<\/button><button type="button" class="kind mono" aria-pressed="false">note<\/button>/);
  assert.match(html, /<a class="mono" href="\/tasks\/4">task github:o\/r#1<\/a>/);
  assert.match(html, /imported by a person/);
});

test("no journal and no entry each say how one is written", (t) => {
  assert.match(draw(t, "/journals", { listed: [] }), /No journals yet\. An automation writes one with <code>journal_append<\/code>/);
  assert.match(draw(t, "/journals/daily", { entries: [] }), /No entries in daily\. Its runs add one each time they call <code>journal_append<\/code>/);
});
