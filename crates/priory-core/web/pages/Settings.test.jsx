import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup as markup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules read the device's storage and the page as they load.
const kept = new Map();
const root = { dataset: { mode: "dark", theme: "ink" } };
Object.assign(globalThis, {
  document: { getElementById: () => ({ addEventListener() {} }), addEventListener() {}, querySelector: () => null, querySelectorAll: () => [], documentElement: root, hidden: false },
  localStorage: { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), removeItem: (key) => kept.delete(key) },
  addEventListener() {},
  location: { origin: "http://localhost" },
});
const { Settings } = await import("./Settings.jsx");
const { AppearanceRows, themesOpen } = await import("./Appearance.jsx");
const { KindBoxes, push } = await import("./Notifications.jsx");
const { keysOn, setKeys } = await import("../components/KeysSheet.jsx");
const { PUSH_KINDS } = await import("../push.js");
const { Place } = await import("./place.js");
const { client } = await import("../queries.js");
const { cache } = await import("../data.js");
const { where } = await import("../frame.js");
const { abbotOwners } = await import("../reads/abbots.js");
const { keyOf } = await import("../queries.js");

// The theme previews read the Desk's listings.
const renderToStaticMarkup = (part) => markup(<QueryClientProvider client={client({ api: async () => ({}) })}>{part}</QueryClientProvider>);
const DEFAULTS = { ask: true, stopped: true, intake: true, uncertain: true, cap: true, landed: false, stall: false, jam: true };
const checked = (html) => [...html.matchAll(/id="push-kind-(\w+)"[^>]*checked=""/g)].map(([, kind]) => kind);
const ABBOTS = [{ id: "lookout", name: "Lookout", avatar: null }];
const TASKS = [
  { id: 1, key: "ENG-1", state: "running", workflow: "build", step: "code", since: "2026-12-28T10:00:00Z" },
  { id: 2, key: "ENG-2", state: "blocked", workflow: "build", step: "review", since: "2026-12-28T10:00:00Z", turn: { party: "you", why: "Tests failed" } },
  { id: null, key: "ENG-3", runner: "laptop", state: "running", workflow: "build", step: "code", since: "2026-12-28T10:00:00Z", last_seen: "2020-01-01T10:00:00Z" },
];

const step = (id) => ({ id, kind: "read", decides: "code", edges: [] });

function draw(t, { href = "/menu", size = "wide", factory = "shop", seed = {}, fails = [] } = {}) {
  t.after(() => cache.clear());
  const data = {
    desk: { autopilot: null, items: [{ kind: "memories", candidates: [{ id: "c1", name: "release-day", description: "When **releases** go out." }] }] },
    journals: { journals: [{ trigger: "abbot-lookout", summary: "**40 lines** read" }, { trigger: "weekly-retro", summary: "Ranked 5 fixes" }] },
    tasks: { tasks: TASKS },
    queue: { runner: "", unheard: [] },
    flows: { workflows: [{ name: "build", steps: ["code", "review", "merge"].map(step) }, { name: "wake", steps: [step("triage")] }], paths: [], irreversible: [] },
    request: { repos: ["example/shop"] },
    views: { factory, abbots: ABBOTS },
    ...seed,
  };
  for (const [key, value] of Object.entries(data)) if (!fails.includes(key)) cache.setQueryData(keyOf(key), value);
  for (const key of fails) cache.getQueryCache().build(cache, { queryKey: keyOf(key) }).setState({ status: "error", error: new Error("the server answered 500"), fetchStatus: "idle" });
  cache.setQueryData(abbotOwners(ABBOTS.map(({ id }) => id)).queryKey, [{ id: "lookout", journal: "abbot-lookout", automations: [], projects: [] }]);
  const place = { size, href, at: where(href), factory, factoryAbbots: ABBOTS, abbots: ABBOTS };
  return markup(<QueryClientProvider client={cache}><Place.Provider value={place}><Settings /></Place.Provider></QueryClientProvider>);
}
const headings = (html) => [...html.matchAll(/<h2 id="set-\w+-h">([^<]+)<\/h2>/g)].map(([, name]) => name);

test("a wide Settings is one page: the index beside every group, in order, under the title bar", (t) => {
  const html = draw(t);
  assert.match(html, /^<div class="list page setpage"><header class="titlebar"><div class="tbrow"><h1>Settings<\/h1><\/div><\/header>/, "the top bar names the factory, so the title stands alone");
  assert.deepEqual([...html.matchAll(/<a href="\/menu\?group=(\w+)">/g)].map(([, key]) => key), ["appearance", "factory", "notifications", "workflows", "journals", "memories", "signout"]);
  assert.deepEqual(headings(html), ["Appearance", "Factory", "Notifications", "Workflows", "Journals", "Memories", "Sign out"]);
  assert.match(draw(t, { href: "/menu?group=journals" }), /<a href="\/menu\?group=journals" aria-current="location">Journals<\/a>/, "the group the address names is current");
});

test("Factory names its repositories, each machine with its counts in words, and autopilot for every machine", (t) => {
  const autopilot = { window: 3, since: "2026-12-28T01:00:00Z", until: "2026-12-28T09:00:00Z", level: "high", lanes: [], answered: 4, left: 1 };
  const html = draw(t, { seed: { desk: { autopilot, items: [] } } });
  assert.match(html, /<b>shop<\/b><span class="setline">Tasks, asks and history come from this factory, on each machine below\. Its repositories: example\/shop\.<\/span>/);
  const machines = [...html.matchAll(/<div class="setrow (setmachine[^"]*)"><div class="setbody"><b><i class="sig" aria-hidden="true"><\/i>([^<]+)<\/b><span class="setline">([^<]+)<\/span><\/div><div class="setctl"><span class="setval">([^<]+)<\/span>/g)].map((found) => found.slice(1).join(" / ").replace(/\d\d:\d\d/, "HH:MM"));
  assert.deepEqual(machines, ["setmachine / This machine / The machine this page is served from / 1 running, 1 stopped", "setmachine away / laptop / Away since HH:MM / 1 running"]);
  assert.match(html, /Autopilot · On<\/b><span class="setline">Autopilot is on until \d\d:00 \(high, every lane\)\. It answered 4 and left 1\. It runs for every machine of this factory\.<\/span>/);
  assert.match(html, /<div class="setrow setapart"><div class="setbody"><b>Autopilot · On<\/b>.*?<button type="button" id="set-autopilot-off" class="btn secondary setdanger" aria-disabled="false">Turn off<\/button>/, "a hard act stands apart, at the end of its group");
  assert.match(draw(t), /Autopilot · Off<\/b><span class="setline">It answers eligible asks/);
});

test("Workflows chain their steps and count the active tasks that use each; none says how to add one", (t) => {
  const html = draw(t);
  assert.match(html, /<a href="\/menu\/workflows#flow-build">build<\/a><\/b><span class="setline">3 tasks use it now\.<\/span><\/div><div class="setctl"><span class="setchain" aria-label="Steps: code, then review, then merge">/);
  assert.match(html, /wake<\/a><\/b><span class="setline">No task uses it now\.<\/span>/);
  assert.match(html, /<a class="setmore" href="\/menu\/workflows">Open the workflows, drawn step by step/);
  assert.match(draw(t, { seed: { flows: { workflows: [], paths: [], irreversible: [] } } }), /<b>No workflow yet<\/b>/);
});

test("a journal's words sit under its abbot's face and name, as text; a waiting memory candidate opens its page", (t) => {
  const html = draw(t);
  assert.match(html, /<a class="setrow setjournal" href="\/abbots\/lookout#journal"><span class="setbody"><span class="by"><span class="face pix "[^>]*>.*?<\/span><b>Lookout<\/b><span class="mono">abbot-lookout<\/span><\/span><span class="setline">40 lines read<\/span>/);
  assert.match(html, /<a class="setrow setjournal" href="\/menu\/journals\/weekly-retro"><span class="setbody"><b class="mono">weekly-retro<\/b><span class="setline">Ranked 5 fixes<\/span>/);
  assert.match(html, /<div class="setrow setmemory setwide"><div class="setbody"><b><a class="mono" href="\/menu\/memories">release-day<\/a><\/b><span class="setline">When \*\*releases\*\* go out\.<\/span>/, "a candidate's text is shown as written, as its page shows it");
  assert.match(draw(t, { seed: { desk: { items: [] } } }), /<b>No memory candidate waits<\/b>/);
});

test("a read that failed says so in its own group, with Retry, and the other groups still draw", (t) => {
  const html = draw(t, { fails: ["flows", "tasks"] });
  assert.match(html, /<h2 id="set-workflows-h">Workflows<\/h2><p class="setrow setfail" role="alert"><svg[^>]*>.*?<\/svg><span>Could not read the workflows: the server answered 500\.<\/span><button type="button" class="ghost">Retry<\/button><\/p>/);
  assert.match(html, /<span>Could not read the machines: the server answered 500\.<\/span>/);
  assert.match(html, /<h2 id="set-memories-h">Memories<\/h2><div class="setrow setmemory setwide"/);
});

test("Sign out stands apart at the end of its group, and the whole sign-out takes a second press", (t) => {
  assert.match(draw(t), /<h2 id="set-signout-h">Sign out<\/h2><div class="setrow setapart"><div class="setbody"><b>Sign out of this device<\/b><span class="setline">This browser forgets its token\. Every other device stays signed in\.<\/span><\/div><div class="setctl"><button type="button" id="sign-out" class="btn secondary setdanger" aria-disabled="false">Sign out<\/button>/);
});

test("a phone lists the groups, each with what it holds, and opens one at a time under a back link", (t) => {
  const index = draw(t, { size: "compact" });
  assert.deepEqual([...index.matchAll(/<a href="\/menu\?group=(\w+)">.*?<span class="mmeta">([^<]+)<\/span>/g)].map(([, key, line]) => `${key}: ${line}`), ["appearance: Ink, Dark", "factory: shop, its machines and autopilot", "notifications: Reading this device…", "workflows: 2 workflows", "journals: 2 journals", "memories: 1 candidate waiting"]);
  assert.match(index, /<div class="setgroup setphonegroup"><div class="setrow setapart"><div class="setbody"><b>Sign out of this device/);
  const group = draw(t, { size: "compact", href: "/menu?group=factory" });
  assert.match(group, /^<div class="flat"><div class="top"><a class="back" href="\/menu">.*?Settings<\/a>.*?<h1 id="set-group-h">Factory<\/h1>/);
  assert.doesNotMatch(group, /set-group-h">Appearance/);
});

test("the pages under Settings draw at their old addresses, a group's old path draws the group, and another is not found", (t) => {
  assert.match(draw(t, { href: "/menu/workflows" }), /<h1>Workflows<\/h1>/);
  assert.match(draw(t, { href: "/menu/memories" }), /<h1>Memory candidates<\/h1>/);
  assert.match(draw(t, { href: "/menu/journals" }), /<h1>Journals<\/h1>/);
  assert.match(draw(t, { href: "/menu/appearance", size: "compact" }), /<h1 id="set-group-h">Appearance<\/h1>/);
  for (const href of ["/menu/other", "/menu/constructor", "/menu/toString"]) assert.match(draw(t, { href }), /Page not found/, href);
});

test("each kind the daemon has draws a named checkbox row, checked as it is stored", () => {
  const html = renderToStaticMarkup(<KindBoxes kinds={DEFAULTS} busy={false} />);
  assert.equal(html.match(/type="checkbox"/g).length, PUSH_KINDS.length);
  for (const [, name] of PUSH_KINDS) assert.ok(html.includes(`<b>${name}</b>`), name);
  assert.deepEqual(checked(html), ["ask", "stopped", "intake", "uncertain", "cap", "jam"]);
  assert.ok(!html.includes("Nothing is chosen"));
  assert.ok(renderToStaticMarkup(<KindBoxes kinds={DEFAULTS} busy />).includes('aria-disabled="true"'));
  const none = Object.fromEntries(Object.keys(DEFAULTS).map((kind) => [kind, false]));
  assert.ok(renderToStaticMarkup(<KindBoxes kinds={none} busy={false} />).includes("Nothing is chosen, so this device gets no notification."));
  assert.equal(renderToStaticMarkup(<KindBoxes kinds={null} busy={false} />), "");
});

test("Notifications says plainly when this browser blocks them, and offers the kinds once on", (t) => {
  t.after(() => push.set({ ...push.get(), status: null, kinds: null, error: null }));
  push.set({ ...push.get(), status: "blocked" });
  assert.match(draw(t), /<b>This device<\/b><span class="setline setwarn" role="status"><svg[^>]*>.*?<\/svg><span>This browser blocks notifications for this site\./);
  push.set({ ...push.get(), status: "on", kinds: DEFAULTS, error: "Could not save <this>" });
  const html = draw(t);
  assert.match(html, /<span>Could not save &lt;this&gt;<\/span>/);
  assert.match(html, /<fieldset class="setkinds">/);
  assert.match(html, /<button type="button" class="btn secondary" aria-disabled="false">Turn off<\/button>/);
});

test("Appearance checks the mode as one tab stop, and draws the theme cards only once opened, two previews each", (t) => {
  t.after(() => themesOpen.set(false));
  const html = renderToStaticMarkup(<AppearanceRows />);
  const group = html.match(/<div class="seg" role="radiogroup"[^>]*>(.*?)<\/div>/);
  assert.ok(group[0].includes('aria-labelledby="mode-label"'), group[0]);
  assert.deepEqual([...group[1].matchAll(/tabindex="(-?\d)"[^>]*>(\w+)</g)].map(([, index, name]) => [name, index]), [["System", "-1"], ["Light", "-1"], ["Dark", "0"]]);
  assert.match(html, /<b>Theme<\/b><span class="setline">Ink\. /);
  assert.doesNotMatch(html, /class="preview"/, "closed, the cards draw nothing, so a refresh redraws no preview");
  themesOpen.set(true);
  const open = renderToStaticMarkup(<AppearanceRows />);
  assert.equal(open.match(/class="preview" data-theme="\w+" data-mode="(light|dark)"/g).length, 14);
  assert.match(open, /aria-checked="true" aria-label="Ink"/);
});

test("Appearance holds the single-key setting, so the keys can come back on from any page", (t) => {
  t.after(() => setKeys(true));
  const box = () => renderToStaticMarkup(<AppearanceRows />).match(/<label class="setrow setcheck"><input type="checkbox"( checked="")?\/><span>Single-key shortcuts on this device<\/span><\/label>/);
  assert.equal(box()[1], ' checked=""');
  setKeys(false);
  assert.deepEqual([keysOn(), kept.get("priory.keys"), box()[1]], [false, "off", undefined]);
});
