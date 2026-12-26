import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";
import { placed, where, shellOf } from "../frame.js";

// The data modules read the device's storage as they load.
Object.assign(globalThis, {
  document: { getElementById: () => null, addEventListener() {}, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} }, hidden: false },
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  addEventListener() {},
  location: { origin: "http://localhost" },
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { PageGrid } = await import("./PageGrid.jsx");
const { cache } = await import("../data.js");
const { PANELS } = await import("../pages.js");
const { entries, entryOf, register } = await import("../registry.js");
const { Place } = await import("./place.js");
await import("../entries/index.js");
const all = [...entries];

const tabs = (...panels) => ({ tabs: panels.map((panel) => ({ panel })) });
const TABS = tabs("desk", "asks", "tasks", "runs", "inbox");
const trail = (list) => ({ list, listUrl: "/", from: null });

function place(href, { size = "wide", list = "desk", layout = TABS } = {}) {
  const at = where(href);
  return { href, entry: {}, trail: trail(list), at, size, section: href.split("/")[2], layout, shell: shellOf(at, { size, list, layout }) };
}
const draw = (href, options) => renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={place(href, options)}><PageGrid /></Place.Provider></QueryClientProvider>);

test("every panel of a view has an entry with a list and a page", () => {
  for (const panel of Object.keys(PANELS)) {
    const entry = entryOf(panel);
    assert.ok(entry?.List, panel);
    assert.ok(entry?.Page, panel);
  }
  assert.equal(new Set(all.map((entry) => entry.name)).size, all.length);
});

const TREE = { row: [{ panel: "desk" }, { column: [{ panel: "queue" }, { tabs: [{ panel: "runs" }, { panel: "tasks" }] }] }] };
// A part not read yet draws its head and, for 300 ms, nothing under it. A drawer with no ask needs no read.
const loading = (label) => `<div class="list" role="region" aria-label="${label}"><div class="lhead"><h1>${label}</h1></div><div class="scroll"></div></div>`;
const DESK = '<div class="list" role="region" aria-label="Desk"><div class="lhead"><h1 tabindex="-1">Desk</h1></div></div>';
// The Desk's card waits for its reads, in its drawer.
const DRAWER = '<aside class="drawer" aria-label="Your turn"></aside>';
const later = (label) => `<div class="list" role="region" aria-label="${label}"><div class="lhead"><h1>${label}</h1></div><p class="empty">The ${label} panel comes in a later version of the web view. Meanwhile run <code></code>.</p></div>`;

test("a panel with only a page says it comes later, the retired ones draw History once, and a list loads beside its drawer", () => {
  const row = draw("/", { layout: placed({ row: [{ panel: "workflow" }, { panel: "costs" }, { panel: "reports" }] }) });
  assert.ok(row.startsWith(`<div class="tree tree-row">${later("Flows")}<div class="list" role="region" aria-label="History">`), row);
  assert.equal(row.match(/aria-label="History"/g).length, 1);
  assert.equal(draw("/tasks"), loading("Tasks"), "a list loads in its own place, under its title");
  assert.equal(draw("/queue"), loading("Queue"));
  assert.equal(draw("/"), DESK + DRAWER);
  assert.equal(draw("/asks/4", { size: "compact" }), '<div class="flat"><h1 class="sr">Ask #4</h1></div>');
});

test("a tree draws its wrappers, its tab strip and one element per panel", () => {
  const html = draw("/", { layout: TREE }).replace(/<svg.*?<\/svg>/g, "");
  assert.equal(html, `<div class="tree tree-row">${DESK}<div class="tree tree-column">${loading("Queue")}<div class="tree-tabs"><nav class="tabbar" aria-label="Tabs"><a href="/tasks" aria-current="page">Tasks</a></nav>${loading("Tasks")}</div></div></div>${DRAWER}`);
});

test("a tree's tab strip offers no Runs tab, as the nav offers none, and opens the next tab", () => {
  const layout = { column: [{ panel: "desk" }, { tabs: [{ panel: "runs" }, { panel: "queue" }, { panel: "tasks" }] }] };
  const html = draw("/", { layout }).replace(/<svg.*?<\/svg>/g, "");
  assert.match(html, /<nav class="tabbar" aria-label="Tabs"><a href="\/queue" aria-current="page">Queue<\/a><a href="\/tasks" aria-current="false">Tasks<\/a><\/nav>/);
  assert.ok(!html.includes('href="/runs"'));
  assert.ok(!html.includes('aria-label="Runs"'), "the Runs panel never opens in the tree");
});

test("a list sits in its place in the tree", (t) => {
  t.after(() => register(all));
  register(all.map((entry) => (entry.name === "queue" ? { name: "queue", List: () => <p>Queue list</p>, Page: () => <p>Queue page</p> } : entry)));
  assert.match(draw("/", { layout: TREE }), /tree-column"><p>Queue list<\/p><div class="tree-tabs">/);
  assert.equal(draw("/queue"), "<p>Queue list</p>");
});

test("a drawer takes the ask's id and the panels beside it", (t) => {
  t.after(() => register(all));
  register(all.map((entry) => (entry.name === "asks" ? { ...entry, Drawer: ({ id, panels }) => <aside>{`${id} ${panels}`}</aside> } : entry)));
  assert.equal(draw("/asks/4", { list: "desk" }), `${DESK}<aside>4 desk</aside>`);
});

test("Settings draws the Desk in each theme's previews, empty until its listings are read", () => {
  const html = draw("/menu/appearance");
  assert.equal(html.match(/<div class="preview" data-theme="\w+" data-mode="(light|dark)"><div><\/div><\/div>/g).length, 12);
});

test("every entry draws a part", () => {
  assert.deepEqual(all.filter((entry) => !["List", "Page", "Detail", "Drawer"].some((part) => entry[part])).map((entry) => entry.name), []);
});

test("an address without a page says so", () => assert.match(draw("/batches/x"), /Page not found/));
