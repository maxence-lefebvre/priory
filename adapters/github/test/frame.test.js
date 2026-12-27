import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import "./idb.js";
import { DOMParser, Node, parse } from "./dom.js";
import { clear, put } from "../lib/store.js";

// The React frame, dist/frame.js, as the strip or the docked panel on octo/demo#1, with the daemon behind a stubbed fetch.
class Channel extends BroadcastChannel {
  constructor(name) {
    super(name);
    this.unref();
  }
}
Object.defineProperty(navigator, "locks", { configurable: true, value: { request: () => new Promise(() => {}) } });

const PR = "github:octo/demo#1";
const TASK = { id: 7, key: PR, workflow: "build", step: "implement", state: "running", lane: "cli", runs: [{ step: "implement" }], asks: [] };
const HOLDER = { id: 7, key: PR, workflow: "build", step: "implement", state: "running", holds: ["key"] };
const FLOWS = { workflows: [{ name: "build", steps: [{ id: "implement", decides: "model" }] }] };
const reply = (status, body) => Promise.resolve({ status, json: async () => body });
const ok = (holders) => (url) =>
  url.includes("/api/tasks?pr=") ? reply(200, { tasks: holders }) : url.endsWith("/api/flows") ? reply(200, FLOWS) : reply(200, TASK);

const settle = async (check, what) => {
  for (let i = 0; i < 200; i += 1) {
    if (check()) return;
    await new Promise((resolve) => setImmediate(resolve));
  }
  assert.fail(`timed out waiting for ${what}`);
};

let run = 0;
/** Boots the frame as `view` and returns the calls it made. `daemon(url, init)` answers each one. */
async function boot(view, daemon, cached) {
  await clear();
  await put("config", { origin: "http://127.0.0.1:7340", token: "t" });
  if (cached) await put(`last:${PR}`, cached);
  const calls = [];
  // The page's own events, such as pagehide, on a target each boot makes afresh.
  const page = new EventTarget();
  Object.assign(globalThis, {
    window: globalThis,
    addEventListener: page.addEventListener.bind(page),
    dispatchEvent: page.dispatchEvent.bind(page),
    Node,
    DOMParser,
    BroadcastChannel: Channel,
    document: parse(readFileSync(new URL("../frame.html", import.meta.url), "utf8")),
    location: new URL(`chrome-extension://x/frame.html?view=${view}&mode=light`),
    chrome: {
      tabs: {
        getCurrent: async () => ({ id: 1, url: "https://github.com/octo/demo/pull/1" }),
        sendMessage: async () => ({ json: null, head: null, failed: false }),
      },
    },
    fetch: (url, init) => {
      calls.push([url, init.method, init.body && JSON.parse(init.body)]);
      return daemon(url, init);
    },
  });
  await import(`../dist/frame.js?run=${(run += 1)}`);
  return calls;
}
const text = () => document.body.textContent;

test("the strip shows a cached empty list as a read in progress, not as no task, until the daemon answers", async () => {
  let answer;
  await boot("strip", (url) => (url.includes("/api/tasks?pr=") ? new Promise((resolve) => (answer = resolve)) : ok([HOLDER])(url)), { holders: [], task: null, readAt: Date.now() - 60000 });
  await settle(() => answer, "the read");
  assert.match(text(), /Reading Priory/);
  assert.doesNotMatch(text(), /No Priory task/);
  answer({ status: 200, json: async () => ({ tasks: [HOLDER] }) });
  await settle(() => /task 7/.test(text()), "the task");
});

test("a 503, a timeout or a network failure reads as retrying, never as no task, and the read is tried again", async (t) => {
  for (const failure of [() => reply(503, { error: "busy" }), () => Promise.reject(new DOMException("timed out", "TimeoutError")), () => Promise.reject(new TypeError("fetch failed"))]) {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    let failing = true;
    const calls = await boot("panel", (url) => (failing && url.includes("/api/tasks?pr=") ? failure() : ok([HOLDER])(url)), { holders: [], task: null, readAt: Date.now() - 60000 });
    await settle(() => /Retrying/.test(text()), "the retrying state");
    assert.doesNotMatch(text(), /No Priory task/);
    assert.doesNotMatch(text(), /Add a task/);
    failing = false;
    t.mock.timers.tick(2000);
    await settle(() => /task 7/.test(text()), "the task after the retry");
    assert.equal(calls.filter(([url]) => url.includes("/api/tasks?pr=")).length, 2);
    t.mock.timers.reset();
  }
});

test("a 4xx read says Priory refused it and is not tried again", async (t) => {
  for (const [status, said] of [[403, /extension_origins/], [404, /The server answered 404/], [400, /bad pr/]]) {
    t.mock.timers.enable({ apis: ["setTimeout"] });
    const calls = await boot("panel", (url) => (url.includes("/api/tasks?pr=") ? reply(status, status === 400 ? { error: "bad pr" } : {}) : ok([HOLDER])(url)));
    await settle(() => /Priory refused this read/.test(text()), `the ${status} refusal`);
    assert.match(text(), said);
    assert.doesNotMatch(text(), /Retrying/);
    t.mock.timers.tick(60000);
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(calls.filter(([url]) => url.includes("/api/tasks?pr=")).length, 1);
    t.mock.timers.reset();
  }
});

test("a newer read waits for an older one, so the older read's late failure never hides the newer success", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const answers = [() => reply(503, {})];
  let older;
  answers.push(() => new Promise((resolve) => (older = resolve)));
  const calls = await boot("panel", (url) => (url.includes("/api/tasks?pr=") ? (answers.shift() ?? (() => reply(200, { tasks: [HOLDER] })))() : ok([HOLDER])(url)));
  const reads = () => calls.filter(([url]) => url.includes("/api/tasks?pr=")).length;
  await settle(() => /Retrying/.test(text()), "the first failure");
  const retry = () => [...document.body.querySelectorAll("button")].find((button) => button.textContent === "Retry").click();
  retry();
  await settle(() => older, "the older read");
  retry();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(reads(), 2, "the newer read starts only once the older one ends");
  older({ status: 503, json: async () => ({}) });
  await settle(() => reads() === 3 || (t.mock.timers.tick(0), false), "the newer read");
  await settle(() => /task 7/.test(text()), "the newer read's task");
  assert.doesNotMatch(text(), /Cannot reach Priory/);
  t.mock.timers.reset();
});

test("an empty list the daemon confirms says no task holds the pull request, with Add a task", async () => {
  await boot("strip", ok([]));
  await settle(() => /No Priory task owns this pull request/.test(text()), "no task");
  assert.match(text(), /Add a task/);
  const review = [...document.querySelectorAll("a")].find((link) => link.textContent === "Review in Priory");
  assert.equal(review?.getAttribute("href"), "http://127.0.0.1:7340/review/octo/demo/1", "the review page of this pull request, with no GitHub read");
});

test("a pull request a task holds offers no Review in Priory link", async () => {
  await boot("strip", ok([HOLDER]));
  await settle(() => /task 7/.test(text()), "the task");
  assert.doesNotMatch(text(), /Review in Priory/);
});

test("with a task and no review guide, the Guide tab offers Generate guide, which says the fixed text to the task", async () => {
  const calls = await boot("panel", (url, init) => (init.method === "POST" ? reply(200, {}) : ok([HOLDER])(url)));
  await settle(() => /task 7/.test(text()), "the task");
  const tab = [...document.body.querySelectorAll('[role="tab"]')].find((button) => button.textContent === "Guide");
  assert.ok(tab, "the Guide tab shows");
  tab.click();
  await settle(() => /Generate guide/.test(text()), "Generate guide");
  assert.match(text(), /This description has no review guide/);
  const generate = [...document.body.querySelectorAll("button")].find((button) => button.textContent.includes("Generate guide"));
  assert.equal(generate.disabled, false);
  generate.click();
  await settle(() => calls.some(([, method]) => method === "POST"), "the say");
  const [url, , body] = calls.find(([, method]) => method === "POST");
  assert.equal(url, "http://127.0.0.1:7340/api/tasks/7/say");
  assert.equal(body.pull_request, PR);
  assert.match(body.text, /review guide/);
  assert.match(body.text, /https:\/\/github\.com\/octo\/demo\/pull\/1/);
  await settle(() => /Guide requested/.test(text()), "the requested state");
  const requested = [...document.body.querySelectorAll("button")].find((button) => button.textContent.includes("Guide requested"));
  assert.equal(requested.disabled, true);
  requested.click();
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(calls.filter(([, method]) => method === "POST").length, 1, "a second press sends no second say");
});

test("with no task, the Guide tab stays hidden when the description has no guide", async () => {
  await boot("panel", ok([]));
  await settle(() => /No Priory task owns this pull request/.test(text()), "no task");
  assert.equal([...document.body.querySelectorAll('[role="tab"]')].some((button) => button.textContent === "Guide"), false);
});

test("an answer pressed twice sends on the pressed option, and the other options take no press meanwhile", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: Date.now() });
  const ask = { id: "a1", task: 7, step: "implement", state: "open", revision: 3, since: "2026-11-26T08:00:00Z", question: "Ship it?", options: ["Merge", "Wait"], recommendation: "Merge" };
  let stored;
  const calls = await boot("panel", (url, init) =>
    init.method === "POST" ? new Promise((resolve) => (stored = resolve)) : url.includes("/api/tasks/7") ? reply(200, { ...TASK, asks: [ask] }) : ok([HOLDER])(url));
  await settle(() => /task 7/.test(text()), "the task");
  [...document.body.querySelectorAll('[role="tab"]')].find((tab) => tab.textContent.startsWith("Ask")).click();
  await settle(() => /Ship it\?/.test(text()), "the ask");
  const option = (label) => [...document.body.querySelectorAll(".opt")].find((button) => button.textContent.startsWith(label));
  option("Merge").click();
  await settle(() => /Press again to send/.test(text()), "the armed option");
  t.mock.timers.tick(300);
  option("Merge").click();
  await settle(() => stored, "the answer");
  assert.equal(option("Merge").getAttribute("aria-busy"), "true");
  assert.match(option("Merge").textContent, /Sending…/);
  assert.equal(option("Wait").getAttribute("aria-disabled"), "true");
  option("Wait").click();
  assert.equal(calls.filter(([, method]) => method === "POST").length, 1);
  const [url, , body] = calls.find(([, method]) => method === "POST");
  assert.equal(url, "http://127.0.0.1:7340/api/asks/a1/answer");
  assert.equal(body.option, "Merge");
  assert.equal(body.revision, 3);
  stored({ status: 200, json: async () => ({}) });
  t.mock.timers.reset();
});

const ASK = { id: "a1", task: 7, step: "implement", state: "open", revision: 3, since: "2026-11-26T08:00:00Z", question: "Ship it?", options: ["Merge", "Wait"], recommendation: "Merge" };
const asking = (url, init) => (url.includes("/api/tasks/7") ? reply(200, { ...TASK, asks: [ASK] }) : ok([HOLDER])(url, init));

test("the strip forgets an answer sending after 20 seconds when the panel never says it ended", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  await boot("strip", asking);
  await settle(() => /1 ask waits on you/.test(text()), "the waiting pill");
  const panel = new Channel("priory-events");
  panel.postMessage({ sending: { pr: PR, text: "Merge" } });
  await settle(() => /Sending "Merge"/.test(text()), "the sending answer");
  assert.doesNotMatch(text(), /ask waits on you/);
  t.mock.timers.tick(19999);
  await new Promise((resolve) => setImmediate(resolve));
  assert.match(text(), /Sending "Merge"/);
  t.mock.timers.tick(1);
  await settle(() => /1 ask waits on you/.test(text()), "the waiting pill again");
  assert.doesNotMatch(text(), /Sending/);
  panel.close();
  t.mock.timers.reset();
});

test("a panel closed while an answer sends tells the strip the answer stopped sending", async (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: Date.now() });
  const heard = [];
  const strip = new Channel("priory-events");
  strip.addEventListener("message", (event) => "sending" in event.data && heard.push(event.data.sending));
  let stored;
  await boot("panel", (url, init) => (init.method === "POST" ? new Promise((resolve) => (stored = resolve)) : asking(url, init)));
  await settle(() => /task 7/.test(text()), "the task");
  [...document.body.querySelectorAll('[role="tab"]')].find((tab) => tab.textContent.startsWith("Ask")).click();
  await settle(() => /Ship it\?/.test(text()), "the ask");
  const merge = () => [...document.body.querySelectorAll(".opt")].find((button) => button.textContent.startsWith("Merge"));
  merge().click();
  await settle(() => /Press again to send/.test(text()), "the armed option");
  t.mock.timers.tick(300);
  merge().click();
  await settle(() => stored && heard.length === 1, "the answer sending");
  assert.deepEqual(heard, [{ pr: PR, text: "Merge" }]);
  dispatchEvent(new Event("pagehide"));
  await settle(() => heard.length === 2, "the end of sending");
  assert.equal(heard[1], null);
  stored({ status: 200, json: async () => ({}) });
  strip.close();
  t.mock.timers.reset();
});
