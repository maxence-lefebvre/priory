import { test } from "node:test";
import assert from "node:assert/strict";

// The data modules the pages import read the device's storage and the page as they load.
const sheet = { addEventListener() {}, open: false };
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => sheet, documentElement: { dataset: {} } },
  addEventListener() {},
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { createMemoryHistory } = await import("@tanstack/react-router");
const { makeRouter } = await import("../routes.jsx");
// A browser's router reads the window's origin.
globalThis.window ??= { origin: "null", addEventListener() {}, removeEventListener() {} };
globalThis.self ??= globalThis.window;

test("the router replaces a retired address with its new one, so Back never lands on it", async () => {
  for (const [old, now] of [["/history?report=7", "/reports/7"], ["/history?kind=report", "/reports"], ["/costs?view=attention", "/history?lens=attention"], ["/inbox?view=unrouted#dropped", "/history?kind=unrouted#dropped"], ["/tasks?view=changed&q=eng", "/history?q=eng"]]) {
    const from = createMemoryHistory({ initialEntries: [old] });
    const router = makeRouter(from);
    await router.load();
    for (let tries = 0; from.location.href === old && tries < 50; tries++) await new Promise((done) => setTimeout(done, 10));
    assert.equal(from.location.href, now, old);
    assert.equal(from.length, 1, `${old} is replaced, not pushed`);
  }
});
