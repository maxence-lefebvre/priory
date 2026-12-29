import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";

const kept = new Map();
let wrote = [];
globalThis.localStorage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => { kept.set(key, value); wrote.push(key); }, removeItem: (key) => kept.delete(key) };
kept.set("priory.token", "t");
const { session, signIn, signOut } = await import("./session.js");
const { shown } = await import("./shown.js");
const hide = () => {
  shown.set(false);
  shown.set(true);
};

// A page load: data.js runs again over what this device kept.
let loads = 0;
const load = () => import(`./data.js?load=${++loads}`);
const OLD = JSON.stringify({ updated: 5, data: { views: {}, links: [], desk: { items: [{ id: 1 }] }, queue: {}, reports: [] } });
const NEW = JSON.stringify({ reads: [[["desk"], { items: [{ id: 2 }] }, 9]] });
const pause = (ms = 10) => new Promise((resolve) => setTimeout(resolve, ms));
beforeEach(() => {
  // An earlier load's copy, kept as its tab hides, is no part of the next test.
  hide();
  kept.clear();
  if (!session.get().token) signIn("t");
  kept.set("priory.token", "t");
  wrote = [];
});

test("what an earlier version kept draws, and its own key stays as that version wrote it", async () => {
  kept.set("priory.snapshot", OLD);
  const { cache } = await load();
  assert.deepEqual(cache.getQueryData(["desk"]), { items: [{ id: 1 }] });
  cache.setQueryData(["desk"], { items: [{ id: 3 }] });
  hide();
  assert.equal(kept.get("priory.snapshot"), OLD);
  assert.equal(JSON.parse(kept.get("priory.snapshot.2")).reads.length, 5);
});

test("this version's copy wins over the earlier one's, and a broken one is dropped", async () => {
  kept.set("priory.snapshot", OLD);
  kept.set("priory.snapshot.2", NEW);
  assert.deepEqual((await load()).cache.getQueryData(["desk"]), { items: [{ id: 2 }] });
  kept.set("priory.snapshot.2", "{");
  await load();
  assert.equal(kept.has("priory.snapshot.2"), false);
});

test("a sign-out drops both copies, and a start without a token draws neither", async () => {
  kept.set("priory.snapshot", OLD);
  kept.set("priory.snapshot.2", NEW);
  signOut(null);
  assert.deepEqual([...kept.keys()], []);
  kept.set("priory.snapshot.2", NEW);
  const { cache } = await load();
  assert.deepEqual([cache.getQueryData(["desk"]), kept.size], [undefined, 0]);
});

test("a refresh is kept in one write once the tab hides, not as its reads land", async () => {
  const { cache } = await load();
  const late = (ms, end) => new Promise((resolve, reject) => setTimeout(() => end(resolve, reject), ms));
  await Promise.all([
    cache.fetchQuery({ queryKey: ["desk"], queryFn: () => late(5, (land) => land({ items: [] })) }),
    cache.fetchQuery({ queryKey: ["queue"], queryFn: () => late(20, (land) => land({})) }),
    cache.fetchQuery({ queryKey: ["runs", false], queryFn: () => late(40, (_, fail) => fail(new Error("no"))) }).catch(() => {}),
  ]);
  await pause();
  assert.deepEqual(wrote, []);
  hide();
  hide();
  assert.deepEqual(wrote, ["priory.snapshot.2"]);
  assert.deepEqual(JSON.parse(kept.get("priory.snapshot.2")).reads.map(([[name]]) => name).sort(), ["desk", "queue"]);
  const { cache: next } = await load();
  assert.deepEqual(next.getQueryData(["desk"]), { items: [] });
});

test("a shown tab keeps its reads every 30 s, once no read is in flight", async (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const { cache } = await load();
  const waits = cache.fetchQuery({ queryKey: ["task", 7], queryFn: ({ signal }) => new Promise((_, reject) => signal.addEventListener("abort", () => reject(new Error("left")))) }).catch(() => {});
  cache.setQueryData(["desk"], { items: [] });
  t.mock.timers.tick(30000);
  await pause();
  assert.deepEqual(wrote, []);
  await cache.cancelQueries({ queryKey: ["task", 7] });
  await waits;
  t.mock.timers.tick(29999);
  await pause();
  assert.deepEqual(wrote, []);
  t.mock.timers.tick(1);
  await pause();
  assert.deepEqual(wrote, ["priory.snapshot.2"]);
  t.mock.timers.tick(30000);
  await pause();
  assert.deepEqual(wrote, ["priory.snapshot.2"]);
});

test("the browser going offline says so at once, and coming back reads again", async () => {
  const heard = new Map();
  globalThis.window = { addEventListener: (name, run) => heard.set(name, run) };
  try {
    await load();
  } finally {
    delete globalThis.window;
  }
  session.set({ ...session.get(), failed: null });
  heard.get("offline")();
  assert.equal(session.get().failed, "the connection dropped");
  assert.equal(typeof heard.get("online"), "function", "coming back reads again");
});

