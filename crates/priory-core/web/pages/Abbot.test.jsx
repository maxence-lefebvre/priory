import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

const kept = new Map();
// The data modules read the device's storage and the page as they load.
Object.assign(globalThis, {
  document: { getElementById: () => ({ addEventListener() {} }), addEventListener() {}, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} }, hidden: false },
  localStorage: { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), removeItem: (key) => kept.delete(key) },
  addEventListener() {},
  location: { origin: "http://localhost" },
});
const { Abbot } = await import("./Abbot.jsx");
const { More } = await import("./More.jsx");
const { cache } = await import("../data.js");
const { Place } = await import("./place.js");
const { abbot } = await import("../reads/abbots.js");
const { conversation, keepView, keptView } = await import("../abbots.js");
const { roved } = await import("../components/Segmented.jsx");

const HOSTILE = '<img src=x onerror="alert(1)">';
const ASK = { kind: "ask", id: 4, task: 1, key: "schedule:standup@2026-12-18T06:00:00Z", step: "implement", what: "Post the summary to the team channel?", since: "2026-12-18T06:05:00Z" };
const CLOSED = { id: 3, key: "schedule:standup@2026-12-17T06:00:00Z", state: "done", since: "2026-12-17T06:30:00Z", title: "Standup", tldr: HOSTILE };
const STANDUP = { trigger: "standup", source: "schedule", on: null, workflow: "day", when: "Weekdays at 07:00", next: "2026-12-21T06:00:00Z", held: false, paused: false, journal: true };
const FULL = { id: "bonjour", name: "Bonjour", avatar: null, description: "Runs the morning standup.", lane: "me/standup", agent: "bonjour", needs: [ASK], closed: [CLOSED], closed_count: 3, automations: [STANDUP] };
const EMPTY = { ...FULL, description: null, needs: [], closed: [], closed_count: 0, automations: [] };

function draw(t, panel, href = "/abbots/bonjour") {
  cache.setQueryData(abbot("bonjour").queryKey, panel);
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size: "wide", href }}><Abbot /></Place.Provider></QueryClientProvider>);
}

test("the control room shows the count, the ask, what closed with how many more, and what it watches", (t) => {
  kept.clear();
  const html = draw(t, FULL);
  assert.match(html, /<h1>Bonjour<\/h1><span class="acount">1 needs you<\/span>/);
  assert.match(html, /<span class="face l" aria-hidden="true">B<\/span>/, "a missing avatar draws the first letter");
  assert.match(html, /Post the summary to the team channel\?/);
  assert.match(html, /Closed this week<span class="t-dim">2 more<\/span>/);
  assert.match(html, /href="\/tasks\/3"/);
  assert.match(html, /<a class="mono" href="\/journals\/standup">standup<\/a>/);
  assert.match(html, /Weekdays at 07:00/);
  assert.match(html, /role="radio" aria-checked="true" tabindex="0">Control room</);
  assert.doesNotMatch(html, /<img src=x/, "an agent's text renders as text");
});

test("each section says what fills it when it is empty", (t) => {
  kept.clear();
  const html = draw(t, EMPTY);
  assert.match(html, /<span class="t-muted">Nothing needs you<\/span>/);
  assert.match(html, /Nothing needs you\. Its asks and stopped items land here\./);
  assert.match(html, /Nothing closed in the last 7 days\./);
  assert.match(html, /It owns no trigger yet\./);
});

test("the conversation, kept by this browser, lists its items oldest first with an Answer on the open one", (t) => {
  kept.clear();
  keepView("conversation");
  assert.equal(keptView(), "conversation");
  const html = draw(t, FULL);
  assert.match(html, /role="radio" aria-checked="true" tabindex="0">Conversation</);
  const closed = html.indexOf("&lt;img src=x");
  const open = html.indexOf("Post the summary");
  assert.ok(closed > 0 && open > closed, "the closed item, older, comes first");
  assert.match(html, /<a class="btn secondary" href="\/tasks\/1">Answer<\/a>/);
  assert.equal(draw(t, EMPTY).includes("Bonjour has said nothing this week."), true);
});

test("a browser that refuses storage keeps the control room", () => {
  const was = globalThis.localStorage;
  globalThis.localStorage = { getItem() { throw new Error("denied"); }, setItem() { throw new Error("denied"); } };
  try {
    keepView("conversation");
    assert.equal(keptView(), "control");
  } finally {
    globalThis.localStorage = was;
  }
});

test("the conversation sorts messages by time", () => {
  assert.deepEqual(conversation(FULL).map((message) => message.id), ["c3", "n4-ask"]);
});

test("More lists each abbot with its face before Runbooks", (t) => {
  t.after(() => cache.clear());
  const html = renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size: "compact", layout: { tabs: [] }, abbots: [{ id: "bonjour", name: "Bonjour", avatar: null }] }}><More /></Place.Provider></QueryClientProvider>);
  assert.match(html, /<a href="\/abbots\/bonjour"><span class="face " aria-hidden="true">B<\/span>Bonjour<span class="chev">.*<a href="\/runbooks">/);
});

test("the view switch is one tab stop, and the arrow keys, Home and End move the choice", (t) => {
  kept.clear();
  const html = draw(t, FULL);
  assert.equal(html.match(/role="radio"[^>]*tabindex="0"/g).length, 1, "only the checked option is a tab stop");
  assert.match(html, /aria-checked="false" tabindex="-1">Conversation</);
  assert.equal(roved("ArrowRight", 0, 2), 1);
  assert.equal(roved("ArrowDown", 1, 2), 0, "it wraps past the last option");
  assert.equal(roved("ArrowLeft", 0, 2), 1, "it wraps past the first option");
  assert.equal(roved("ArrowUp", 1, 2), 0);
  assert.equal(roved("Home", 1, 2), 0);
  assert.equal(roved("End", 0, 2), 1);
  assert.equal(roved("Enter", 0, 2), null, "another key moves nothing");
});
