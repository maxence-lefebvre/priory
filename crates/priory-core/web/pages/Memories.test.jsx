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
const { Memories, disarmMemory, memoryActs, pressMemory } = await import("./Memories.jsx");
const { cache } = await import("../data.js");
const { keyOf } = await import("../queries.js");
const { Place } = await import("./place.js");

const CANDIDATE = { id: "c1", name: "release-day", description: "When <b>releases</b> go out.", text: "Tuesdays.", current_text: "Mondays.", replaces: true, task: "ENG-7", runner: "desktop", written: "2026-11-25T10:00:00Z" };
const EMPTY = () => ({ armed: null, busy: null, notices: new Map(), sent: new Set(), open: new Set() });

function draw(t, candidates, size = "wide", { pending = false, error = null } = {}) {
  if (error) cache.getQueryCache().build(cache, { queryKey: keyOf("desk") }).setState({ status: "error", error });
  else if (!pending) cache.setQueryData(keyOf("desk"), { revision: 1, items: candidates ? [{ kind: "memories", candidates }] : [] });
  t.after(() => {
    cache.clear();
    disarmMemory();
    memoryActs.set(EMPTY());
  });
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size }}><Memories /></Place.Provider></QueryClientProvider>);
}

test("each candidate shows its text escaped, its tag, its writer and its actions", (t) => {
  const html = draw(t, [CANDIDATE]);
  assert.match(html, /^<div class="list page"><header class="titlebar"><div class="tbrow"><a class="tback" href="\/menu\?group=memories">.*?Settings<\/a><h1>Memory candidates<\/h1>/);
  assert.match(html, /<h2 class="question">1 memory candidate<\/h2>/);
  assert.match(html, /<section class="sect mem" aria-label="release-day"><div class="sh"><span class="tile wait sm" role="img" aria-label="memories">/);
  assert.match(html, /<span class="tag t-warn">replaces a memory runs get<\/span>/);
  assert.match(html, /<p class="desc">When &lt;b&gt;releases&lt;\/b&gt; go out\.<\/p>/);
  assert.match(html, /<details class="current"><summary>Current text<\/summary>/);
  assert.match(html, /Written by <span class="mono">ENG-7<\/span> on desktop, candidate <span class="mono">c1<\/span>/);
  assert.match(html, /<button type="button" id="memory-accept-c1" class="btn primary act " aria-disabled="false">Accept<\/button><button type="button" id="memory-drop-c1" class="btn secondary act " aria-disabled="false">Drop<\/button>/);
});

test("a candidate's name and description show a hidden character as its code point", (t) => {
  const html = draw(t, [{ ...CANDIDATE, name: "release\u200B-day", description: "When releases go out.\u202E" }]);
  assert.ok(html.includes("release&lt;U+200B&gt;-day</span>"), "the name");
  assert.ok(html.includes(`<p class="desc">When releases go out.&lt;U+202E&gt;</p>`), "the description");
});

test("a candidate a person accepts hides nothing: link addresses and titles, images and hidden characters show", (t) => {
  const text = "Read [the runbook](https://example.com/runbook/v2 \"title\") and [ops](https://example.com/ops/page) first.\n\n![chart](https://example.com/c.png) a\u202Eb";
  const html = draw(t, [{ ...CANDIDATE, text, current_text: text }]);
  assert.equal(html.match(/<div class="md strict">/g)?.length, 2, "both texts, with wrapped code");
  const shown = html.replace(/<[^>]*>/g, "");
  for (const part of ["[the runbook](https://example.com/runbook/v2 &quot;title&quot;)", "ops https://example.com/ops/page", "![chart](https://example.com/c.png)", "a&lt;U+202E&gt;b"]) assert.equal(shown.split(part).length - 1, 2, part);
});

test("a candidate's text and its current text render as markdown, and raw HTML as text", (t) => {
  const html = draw(t, [{ ...CANDIDATE, text: "Ship on **Tuesdays**.\nNot <b>Mondays</b>.", current_text: "- Mondays\n- [docs](javascript:x)" }]);
  assert.match(html, /<div class="text"><div class="md strict"><p>Ship on <strong>Tuesdays<\/strong>\.<br\/>Not &lt;b&gt;Mondays&lt;\/b&gt;\.<\/p><\/div><\/div>/);
  assert.match(html, /<div class="text"><div class="md strict"><ul><li>Mondays<\/li><li>\[docs\]\(javascript:x\)<\/li><\/ul><\/div><\/div>/);
});

test("no candidate says how agents write them, and a phone's page has no box", (t) => {
  const html = draw(t, null, "compact");
  assert.match(html, /^<div class="flat">/);
  assert.match(html, /<h1 class="question">0 memory candidates<\/h1>.*<p class="empty">No memory candidate waits\./);
});

test("while the desk loads the page draws its head and no empty text", (t) => {
  const html = draw(t, null, "wide", { pending: true });
  assert.match(html, /^<div class="list page"><header class="titlebar">.*?<h1>Memory candidates<\/h1><\/div><\/header><\/div>$/);
  assert.doesNotMatch(html, /No memory candidate waits/);
});

test("a desk that failed to load names the memory candidates with a Retry, not the empty text", (t) => {
  const html = draw(t, null, "wide", { error: Object.assign(new Error("/api/desk answered 503"), { path: "/api/desk", status: 503 }) });
  assert.match(html, /<\/header><div class="pagestate" role="alert"><svg[^]*?<\/svg><h2>Could not load memory candidates<\/h2><p>The daemon on this runner did not answer\. Check that <code>priory serve<\/code> or the daemon runs, then retry\.<\/p><div class="acts"><button type="button" class="btn primary">Retry<\/button><a class="btn secondary" href="\/">Open the Desk<\/a><\/div><p class="more">Details: GET \/api\/desk, 503\.<\/p><\/div><\/div>$/);
  assert.doesNotMatch(html, /No memory candidate waits/);
});

test("a first Accept arms with its countdown, an open Current text stays open", (t) => {
  pressMemory("c1", "accept");
  memoryActs.set({ ...memoryActs.get(), open: new Set(["c1"]) });
  const html = draw(t, [CANDIDATE]);
  assert.match(html, /class="btn primary act armed" aria-disabled="false"><span><small>Tap again to accept<\/small>Accept<\/span><svg class="drain" viewBox="0 0 24 24" aria-hidden="true"><circle class="track" cx="12" cy="12" r="9"><\/circle><circle cx="12" cy="12" r="9" pathLength="100" style="animation-delay:-\d+ms"><\/circle><\/svg>/);
  assert.match(html, /<details class="current" open="">/);
});

test("a second Accept sends, keeps the note and leaves the buttons off", async (t) => {
  const sent = [];
  globalThis.fetch = async (path) => {
    sent.push(path);
    return { status: 200, json: async () => ({ ok: "accepted" }) };
  };
  t.after(() => delete globalThis.fetch);
  pressMemory("c1", "accept");
  await pressMemory("c1", "accept");
  assert.deepEqual(sent, ["/api/memories/c1/accept"]);
  const html = draw(t, [CANDIDATE]);
  assert.equal(html.match(/aria-disabled="true"/g).length, 2);
  assert.match(html, /<p class="note acts-note" role="status">.*<span>Accepted, then it leaves this list\.<\/span><\/p>/);
});
