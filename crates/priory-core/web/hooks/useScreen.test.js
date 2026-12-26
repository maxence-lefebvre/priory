import { test } from "node:test";
import assert from "node:assert/strict";

Object.assign(globalThis, { document: { hidden: false, addEventListener() {} }, addEventListener() {} });
const { watchWidth } = await import("./useScreen.js");

test("a panel's width is its scroller's border box, so the scrollbar a side column brings cannot take it away", () => {
  const seen = [];
  globalThis.ResizeObserver = class {
    constructor(changed) { seen.push(changed); }
    observe(target, options) { seen.push([target, options]); }
    disconnect() { seen.push("gone"); }
  };
  const scroller = {};
  const feed = { closest: (selector) => (selector === ".scroll" ? scroller : null) };
  const wide = [];
  const stop = watchWidth(feed, 940, (value) => wide.push(value));
  const [changed, [target, options]] = seen;
  assert.equal(target, scroller);
  assert.deepEqual(options, { box: "border-box" });
  // The scrollbar narrows the content box to 937 px, under 940; the border box stays 952 px.
  changed([{ contentRect: { width: 937 }, borderBoxSize: [{ inlineSize: 952 }] }]);
  changed([{ contentRect: { width: 900 }, borderBoxSize: [{ inlineSize: 920 }] }]);
  assert.deepEqual(wide, [true, false]);
  stop();
  assert.equal(seen.at(-1), "gone");
});
