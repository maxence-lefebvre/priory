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
const TABS = placed(tabs("desk", "asks", "tasks", "runs", "inbox"));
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

const TREE = { row: [{ panel: "desk" }, { column: [{ panel: "history" }, { tabs: [{ panel: "work" }, { panel: "workflow" }] }] }] };
// A part not read yet draws its head and, for 300 ms, nothing under it. A drawer with no ask needs no read.
const DESK = '<div class="list desklist" role="region" aria-label="Desk"><div class="lhead"><h1 tabindex="-1">Your turn</h1></div></div>';
// The Desk's card waits for its reads, in its drawer.
const DRAWER = '<aside class="drawer" aria-label="Your turn"></aside>';
const later = (label) => `<div class="list" role="region" aria-label="${label}"><div class="lhead"><h1>${label}</h1></div><p class="empty">The ${label} panel comes in a later version of the web view. Meanwhile run <code></code>.</p></div>`;

test("a panel with only a page says it comes later, the retired ones draw History once, and a list loads beside its drawer", () => {
  const row = draw("/", { layout: placed({ row: [{ panel: "workflow" }, { panel: "costs" }, { panel: "reports" }] }) });
  assert.ok(row.startsWith(`<div class="tree tree-row">${later("Workflows")}<div class="list" role="region" aria-label="History">`), row);
  assert.equal(row.match(/aria-label="History"/g).length, 1);
  assert.match(draw("/work"), /^<div class="flat"><div class="work wide-board"><header class="titlebar whead"><div class="tbrow"><h1>Work<\/h1>/, "Work loads in its own place, under its title");
  assert.equal(draw("/"), DESK + DRAWER);
  assert.equal(draw("/asks/4", { size: "compact" }), '<div class="flat"><h1 class="sr">Ask #4</h1></div>');
});

test("a tree draws its wrappers, its tab strip and one element per panel", () => {
  const html = draw("/", { layout: TREE }).replace(/<svg.*?<\/svg>/g, "");
  assert.ok(html.startsWith(`<div class="tree tree-row">${DESK}<div class="tree tree-column"><div class="list" role="region" aria-label="History">`), html);
  assert.match(html, /<div class="tree-tabs"><nav class="tabbar" aria-label="Tabs"><a href="\/work" aria-current="page">Work<\/a><a href="\/menu\/workflows" aria-current="false">Workflows<\/a><\/nav><div class="flat"><div class="work wide-board">/);
  assert.ok(html.endsWith(`</div></div></div>${DRAWER}`));
});

test("a tree's Tasks, Runs, Queue and Terminal tabs draw Work once, and the strip opens the first tab", () => {
  const layout = placed({ column: [{ panel: "desk" }, { tabs: [{ panel: "runs" }, { panel: "queue" }, { panel: "tasks" }, { panel: "terminal" }, { panel: "workflow" }] }] });
  const html = draw("/", { layout }).replace(/<svg.*?<\/svg>/g, "");
  assert.match(html, /<nav class="tabbar" aria-label="Tabs"><a href="\/work" aria-current="page">Work<\/a><a href="\/menu\/workflows" aria-current="false">Workflows<\/a><\/nav>/);
  assert.ok(!/href="\/(runs|queue|tasks|terminal)"/.test(html));
});

test("a list sits in its place in the tree", (t) => {
  t.after(() => register(all));
  register(all.map((entry) => (entry.name === "work" ? { name: "work", List: () => <p>Work list</p>, Page: () => <p>Work page</p> } : entry)));
  assert.match(draw("/", { layout: TREE }), /aria-label="Tabs">.*?<\/nav><p>Work list<\/p><\/div>/);
  assert.equal(draw("/work"), "<p>Work list</p>");
});

test("a drawer takes the ask's id and the panels beside it", (t) => {
  t.after(() => register(all));
  register(all.map((entry) => (entry.name === "asks" ? { ...entry, Drawer: ({ id, panels }) => <aside>{`${id} ${panels}`}</aside> } : entry)));
  assert.equal(draw("/asks/4", { list: "desk" }), `${DESK}<aside>4 desk</aside>`);
});

test("Settings draws the Desk in each theme's previews, empty until its listings are read", async (t) => {
  const { themesOpen } = await import("./Appearance.jsx");
  themesOpen.set(true);
  t.after(() => themesOpen.set(false));
  const html = draw("/menu?group=appearance");
  assert.equal(html.match(/<div class="preview" data-theme="\w+" data-mode="(light|dark)"><div><\/div><\/div>/g).length, 14);
});

test("every entry draws a part", () => {
  assert.deepEqual(all.filter((entry) => !["List", "Page", "Detail", "Drawer"].some((part) => entry[part])).map((entry) => entry.name), []);
});

test("an address without a page says so", () => assert.match(draw("/batches/x"), /Page not found/));
