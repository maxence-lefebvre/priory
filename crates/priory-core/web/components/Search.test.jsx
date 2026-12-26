import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";

// The data modules read the device's storage and the page as they load.
Object.assign(globalThis, {
  document: { getElementById: () => null, addEventListener() {}, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} }, hidden: false },
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  addEventListener() {},
  location: { origin: "http://localhost" },
});
const { Option } = await import("./Search.jsx");
const { SearchButton, chord } = await import("./SearchButton.jsx");
const { findLocal, serverItem, wordsOf } = await import("../search.js");

const row = (item, active = false) => renderToStaticMarkup(<Option item={item} at={3} active={active} text="invoice" onPoint={() => {}} />);
const HOSTILE = { kind: "task", task: 7, key: "linear:ENG-7", title: "<img src=x onerror=alert(1)> invoice", state: "running", href: "/tasks/7", turn: { party: "agent", why: "implement, run 3" }, passage: [{ text: "<b>renders</b> the ", match: false }, { text: "invoice", match: true }, { text: " row", match: false }] };

test("a task's row marks the words typed in its title and its passage's spans, as text, with its turn and key", () => {
  const html = row(serverItem(HOSTILE, wordsOf("invoice")), true);
  assert.match(html, /^<div id="search-3" role="option" tabindex="-1" aria-selected="true" class="sopt">/);
  assert.match(html, /<span class="st">&lt;img src=x onerror=alert\(1\)&gt; <b class="hit">invoice<\/b><\/span>/);
  assert.match(html, /<span class="sm"><span class="mono">ENG-7<\/span>, implement, run 3<\/span>/);
  assert.match(html, /<span class="sp2">“&lt;b&gt;renders&lt;\/b&gt; the <b class="hit">invoice<\/b> row”<\/span>/);
  assert.match(html, /<span class="hint">Enter<\/span><\/div>$/);
  assert.doesNotMatch(html, /<img|<b>/);
});

test("a row that is not the current one shows no Enter, and a command shows its key", () => {
  assert.doesNotMatch(row(serverItem(HOSTILE, [])), /Enter/);
  const add = findLocal([], "refund flow").find((item) => item.act === "add");
  const keys = findLocal([], "keyboard").find((item) => item.act === "keys");
  assert.match(row(add), /<span class="st">Add a task: &quot;refund flow&quot;<\/span><\/span><kbd>N<\/kbd><\/div>$/);
  assert.match(row(keys, true), /Keyboard shortcuts<\/span><\/span><kbd>\?<\/kbd><\/div>$/);
});

test("Ctrl K and Cmd K open the search, and Alt or Shift with K, or K alone, do not", (t) => {
  let shown = 0;
  const dialog = { open: false, showModal: () => { shown += 1; }, dispatchEvent() {} };
  t.mock.method(document, "getElementById", (id) => (id === "search" ? dialog : null));
  const key = (init) => { let stopped = false; chord({ key: "k", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...init, preventDefault: () => { stopped = true; } }); return stopped; };
  assert.equal(key({ ctrlKey: true }), true);
  assert.equal(key({ metaKey: true, key: "K" }), true);
  assert.equal(key({ ctrlKey: true, shiftKey: true }), false);
  assert.equal(key({ ctrlKey: true, altKey: true }), false);
  assert.equal(key({}), false);
  assert.equal(key({ ctrlKey: true, key: "j" }), false);
  assert.equal(shown, 2);
});

test("the wide button names the search and its key, and the phone's is an icon with a name", () => {
  assert.match(renderToStaticMarkup(<SearchButton />), /aria-keyshortcuts="Control\+K Meta\+K">.*<span>Search or run<\/span><kbd>Ctrl K<\/kbd><\/button>$/);
  assert.match(renderToStaticMarkup(<SearchButton compact />), /^<button type="button" class="iconbtn srchbtn" data-action="search-open" aria-label="Search"/);
});

test("Ctrl K over the menu or the shortcuts closes that sheet and opens the search, and over the Add sheet does nothing", (t) => {
  const opened = [];
  const dialog = { open: false, showModal: () => opened.push("search"), dispatchEvent() {} };
  const open = { id: "menu", close: () => opened.push(`${open.id} closed`) };
  t.mock.method(document, "getElementById", (id) => (id === "search" ? dialog : null));
  t.mock.method(document, "querySelector", () => open);
  const press = () => chord({ key: "k", ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, preventDefault() {} });
  press();
  open.id = "shortcuts";
  press();
  open.id = "add";
  press();
  assert.deepEqual(opened, ["menu closed", "search", "shortcuts closed", "search"]);
});
