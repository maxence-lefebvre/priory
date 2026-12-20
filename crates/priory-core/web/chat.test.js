import { afterEach, beforeEach, test } from "node:test";
import assert from "node:assert/strict";

const kept = new Map([["priory.token", "t"]]);
globalThis.localStorage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), removeItem: (key) => kept.delete(key) };
const { chat, draftTo, retry, sendTo } = await import("./chat.js");
const { session, signIn } = await import("./session.js");

let answer;
let posted;
const realFetch = globalThis.fetch;
beforeEach(() => {
  posted = [];
  answer = async () => ({ status: 200, body: { ok: "said to abbot bonjour, on task key abbot:bonjour", heard: "h1" } });
  globalThis.fetch = async (path, options) => {
    posted.push([path, JSON.parse(options.body)]);
    const { status, body } = await answer();
    return new Response(JSON.stringify(body), { status });
  };
  chat.set({ drafts: new Map(), sent: new Map() });
  if (!session.get().token) signIn("t");
});
afterEach(() => {
  globalThis.fetch = realFetch;
});
const sentTo = (abbot) => chat.get().sent.get(abbot) ?? [];

test("a send shows at once as sending, clears the draft, then holds the heard id it waits for", async () => {
  draftTo("bonjour", "  Ready?\n");
  const going = sendTo("bonjour", new Date("2026-12-18T07:00:00Z"));
  assert.deepEqual(sentTo("bonjour").map(({ text, state, at }) => ({ text, state, at })), [{ text: "Ready?", state: "sending", at: "2026-12-18T07:00:00.000Z" }]);
  assert.equal(chat.get().drafts.get("bonjour"), undefined);
  await going;
  assert.deepEqual(posted, [["/api/abbots/bonjour/say", { text: "Ready?" }]]);
  assert.deepEqual(sentTo("bonjour").map(({ state, heard }) => ({ state, heard })), [{ state: "sent", heard: "h1" }]);
});

test("a failed send keeps its text with the reason, and a retry sends the same text again", async () => {
  answer = async () => ({ status: 500, body: { error: "the log cannot be reached" } });
  draftTo("bonjour", "Skip Friday.");
  await sendTo("bonjour");
  const [failed] = sentTo("bonjour");
  assert.deepEqual([failed.state, failed.text, failed.error], ["failed", "Skip Friday.", "the log cannot be reached"]);
  answer = async () => ({ status: 200, body: { ok: "said", heard: "h2" } });
  await retry("bonjour", failed.key);
  assert.deepEqual(sentTo("bonjour").map(({ key, state, heard }) => ({ key, state, heard })), [{ key: failed.key, state: "sent", heard: "h2" }]);
  assert.deepEqual(posted.map(([, body]) => body.text), ["Skip Friday.", "Skip Friday."]);
});

test("a dropped connection fails the send, and a blank draft sends nothing", async () => {
  globalThis.fetch = async () => {
    throw new TypeError("network");
  };
  draftTo("bonjour", "Hello");
  await sendTo("bonjour");
  assert.equal(sentTo("bonjour")[0].error, "the connection dropped");
  draftTo("lookout", "   ");
  assert.equal(sendTo("lookout"), undefined);
  assert.deepEqual(sentTo("lookout"), []);
});
