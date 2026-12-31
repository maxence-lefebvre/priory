import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";

// Add's sheet, which the page top opens, reads these as it loads.
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => null, documentElement: { dataset: {} } },
  addEventListener() {},
});
const { BackTop, PageTop, Panel } = await import("./PhonePage.jsx");
const { Place } = await import("../pages/place.js");

test("a panel keeps a class of its own", () => {
  assert.equal(renderToStaticMarkup(<Panel label="Reports" kind="report" />), '<div class="panel report" role="region" aria-label="Reports"></div>');
});

test("a phone's page top holds Search, then Add, as the bottom bar no longer does", () => {
  const phone = (part) => renderToStaticMarkup(<Place.Provider value={{ size: "compact", factory: "shop" }}>{part}</Place.Provider>);
  for (const html of [phone(<PageTop title="Reports" />), phone(<BackTop href="/reports" label="Reports" />)]) {
    assert.match(html, /data-action="search-open"[^]*<\/button><button type="button" class="iconbtn" data-action="add-open" aria-label="Add task" aria-keyshortcuts="N" aria-haspopup="dialog">/);
  }
});
