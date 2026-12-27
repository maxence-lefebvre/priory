import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

const kept = new Map();
// The data modules read the device's storage and the page as they load.
Object.assign(globalThis, {
  document: { getElementById: () => ({ addEventListener() {} }), addEventListener() {}, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: { theme: "slate", mode: "system" } }, hidden: false },
  localStorage: { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), removeItem: (key) => kept.delete(key) },
  addEventListener() {},
  location: { origin: "http://localhost" },
});
const { Menu } = await import("./Menu.jsx");
const { cache } = await import("../data.js");
const { placed, where } = await import("../frame.js");
const { Place } = await import("./place.js");
const { abbotOwners } = await import("../reads/abbots.js");

const LAYOUT = placed({ tabs: ["desk", "asks", "tasks", "runs", "inbox", "queue", "workflow"].map((panel) => ({ panel })) });
const ABBOTS = [{ id: "bonjour", name: "Bonjour", avatar: null }, { id: "lookout", name: "Lookout", avatar: null }, { id: "scribe", name: "Scribe", avatar: null }];
const PANEL = (id, triggers) => ({ id, journal: `abbot-${id}`, automations: triggers.map((trigger) => ({ trigger })), projects: [] });

function draw(t, { href = "/menu", size = "compact", abbots = ABBOTS, read = true, editing = false, autopilot = null, counts } = {}) {
  t.after(() => cache.clear());
  cache.setQueryData(["desk"], { autopilot, abbots: counts, items: [{ kind: "memories", candidates: [{ id: "c1" }, { id: "c2" }] }] });
  cache.setQueryData(["journals"], { journals: [{ trigger: "daily-report", summary: "Sent" }, { trigger: "weekly-retro", summary: "Ranked 5 fixes" }, { trigger: "abbot-lookout", summary: "Woke" }] });
  cache.setQueryData(["views"], { abbots });
  if (read) cache.setQueryData(abbotOwners(abbots.map(({ id }) => id)).queryKey, [PANEL("bonjour", []), PANEL("lookout", ["daily-report"]), PANEL("scribe", [])]);
  const place = { size, layout: LAYOUT, abbots, factoryAbbots: abbots, factory: "shop", href, at: where(href), section: href.split("/")[2] };
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={place}><Menu editing={editing} /></Place.Provider></QueryClientProvider>);
}
const hrefs = (html) => [...html.matchAll(/<a href="([^"]+)">/g)].map(([, href]) => href);

test("the menu lists the factory's own pages, then the abbots, then the journals no abbot owns and the sign-out", (t) => {
  const html = draw(t);
  assert.match(html, /^<div class="flat"><div class="scroll menu-page"><div class="fhead"><div class="ftitle"><h1 id="menu-title">Settings<\/h1><span class="fac">shop<\/span><\/div><button type="button" class="iconbtn srchbtn" data-action="search-open" aria-label="Search"[^>]*>.*?<\/button><\/div>/);
  assert.deepEqual(hrefs(html), ["/menu/workflows", "/menu/memories", "/work/runbooks", "/", "/menu/appearance", "/menu/notifications", "/menu/journals", "/abbots/bonjour", "/abbots/lookout", "/abbots/scribe", "/menu/journals/weekly-retro"], "the Desk holds the asks, so Work is the fourth tab");
  assert.match(html, /Memories<\/span><span class="mmeta">2 candidates on your Desk<\/span>/);
  assert.match(html, /<a href="\/">.*Autopilot<\/span><span class="mmeta">Off<\/span>/);
  assert.match(html, /Appearance<\/span><span class="mmeta">Slate, follows the system<\/span>/);
  assert.match(html, /<h2 id="free-head">Journals with no abbot<\/h2>.*<span class="mono">weekly-retro<\/span><span class="mmeta">Ranked 5 fixes<\/span>/);
  assert.match(html, /<div class="signout"><button type="button" class="btn secondary">.*Sign out of this device<\/button><\/div><\/div><\/div>$/);
});

test("a wide screen's menu lists the abbots too, and no journal until what the abbots own is read", (t) => {
  const html = draw(t, { size: "wide", read: false });
  assert.deepEqual(hrefs(html), ["/menu/workflows", "/menu/memories", "/work/runbooks", "/", "/menu/appearance", "/menu/notifications", "/menu/journals", "/abbots/bonjour", "/abbots/lookout", "/abbots/scribe"]);
  assert.doesNotMatch(html, /Journals with no abbot/);
});

test("each abbot in the menu says how many of its items wait on the person, as the rail did", (t) => {
  const rows = [...draw(t, { size: "wide", counts: { lookout: 2 } }).matchAll(/href="\/abbots\/(\w+)">([^]*?)<\/a>/g)];
  assert.deepEqual(rows.map(([, id, row]) => [id, row.match(/class="tag yours num">([^<]+)</)?.[1] ?? null]), [["bonjour", null], ["lookout", "2 yours"], ["scribe", null]]);
});

test("the abbots sit under their own head with Edit order, and in edit mode each has 44 px up and down buttons, with the ends disabled, and Done", (t) => {
  assert.match(draw(t), /<div class="ghead"><h2>Abbots<\/h2><button type="button" class="ghost">Edit order<\/button><\/div>/);
  const html = draw(t, { editing: true });
  assert.match(html, /<button type="button" class="ghost">Done<\/button>/);
  assert.doesNotMatch(html, /href="\/abbots\//);
  const buttons = [...html.matchAll(/<button type="button" class="step" aria-label="([^"]+)"( disabled="")?/g)].map(([, label, off]) => `${label}${off ? " off" : ""}`);
  assert.deepEqual(buttons, ["Move Bonjour up off", "Move Bonjour down", "Move Lookout up", "Move Lookout down", "Move Scribe up", "Move Scribe down off"]);
});

test("each address under the menu draws its page, with a back link to the menu on a phone, and another says it is not found", (t) => {
  assert.match(draw(t, { href: "/menu/appearance" }), /^<div class="flat"><div class="top"><a class="back" href="\/menu">.*<h1>Appearance<\/h1>/);
  assert.match(draw(t, { href: "/menu/memories" }), /<a class="back" href="\/menu">.*<h1 class="question">2 memory candidates<\/h1>/);
  assert.match(draw(t, { href: "/menu/journals" }), /<a class="back" href="\/menu">.*<h1>Journals<\/h1>.*<a href="\/abbots\/lookout\?journal=daily-report#journal">.*<a href="\/menu\/journals\/weekly-retro">/);
  assert.match(draw(t, { href: "/menu/journals/weekly-retro/documents" }), /<a class="back" href="\/menu\/journals">.*<h1 class="mono">weekly-retro<\/h1>.*<h2 class="ah" id="documents">Documents/);
  assert.match(draw(t, { href: "/menu/workflows" }), /<a class="back" href="\/menu">.*<h1>Flows<\/h1>/);
  assert.match(draw(t, { href: "/menu/other" }), /Page not found/);
  for (const href of ["/menu/constructor", "/menu/toString"]) assert.match(draw(t, { href }), /Page not found/, href);
});

test("while autopilot is on, its row says until when, at what level and how it went, and leads to the Desk, where it turns off", (t) => {
  const autopilot = { window: 3, since: "2026-12-26T01:00:00Z", until: "2026-12-26T09:00:00Z", level: "high", lanes: [], answered: 4, left: 1 };
  assert.match(draw(t, { size: "wide", autopilot }), /<a href="\/">.*Autopilot<\/span><span class="mmeta">Autopilot is on until \d\d:00 \(high, every lane\)\. It answered 4 and left 1\.<\/span>/);
});
