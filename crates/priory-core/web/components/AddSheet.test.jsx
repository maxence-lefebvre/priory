import { test } from "node:test";
import assert from "node:assert/strict";

// The Add sheet is a dialog; the data modules read the device's storage and the page as they load.
const dialog = { open: false, showModal() { this.open = true; }, close() { this.open = false; }, addEventListener() {}, removeEventListener() {} };
Object.assign(globalThis, {
  document: { getElementById: (id) => (id === "add" ? dialog : { addEventListener() {}, focus() {} }), addEventListener() {}, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} }, hidden: false },
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  addEventListener() {},
  location: { origin: "http://localhost" },
});
const { openAdd } = await import("./AddSheet.jsx");
const { cache } = await import("../data.js");
const { history } = await import("../router.js");

const BODIES = { "/api/desk": { revision: 1, items: [] }, "/api/request": { workflows: ["implement"], workflow: "implement", bands: [] }, "/api/tasks": { revision: 1, tasks: [] }, "/api/queue": { revision: 1, waiting: [] } };
// Answers each read after `late` ms, and fails the paths `fails` names.
function serve(t, { late = 0, fails = [] } = {}) {
  const read = [];
  globalThis.fetch = async (path) => {
    read.push(path);
    await new Promise((done) => setTimeout(done, late));
    if (fails.includes(path)) return { ok: false, status: 503, headers: { get: () => null } };
    return { ok: true, status: 200, headers: { get: () => null }, json: async () => BODIES[path] };
  };
  t.after(() => {
    delete globalThis.fetch;
    cache.clear();
    dialog.open = false;
  });
  return read;
}

test("Add pressed on a cold page before the Desk's first read lands opens the sheet once it lands", async (t) => {
  const read = serve(t, { late: 50 });
  await openAdd();
  assert.equal(dialog.open, true);
  assert.ok(read.includes("/api/desk"));
});

test("Add pressed on a cold page whose Desk read fails opens nothing", async (t) => {
  serve(t, { fails: ["/api/desk"] });
  await openAdd();
  assert.equal(dialog.open, false);
});

test("Back, or any change of page, closes the open sheet rather than change the page under it", async (t) => {
  serve(t);
  await openAdd();
  assert.equal(dialog.open, true);
  history.push("/history");
  assert.equal(dialog.open, false);
});

