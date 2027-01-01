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
  const [{ key }] = sentTo("bonjour");
  assert.match(key, /^[0-9a-f-]{36}$/);
  assert.deepEqual(posted, [["/api/abbots/bonjour/say", { text: "Ready?", key }]]);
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
  assert.deepEqual(posted.map(([, body]) => body), [{ text: "Skip Friday.", key: failed.key }, { text: "Skip Friday.", key: failed.key }]);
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

test("a send that failed after the server heard it leaves once its heard entry, keyed by it, arrives", async () => {
  const { conversation } = await import("./abbots.js");
  answer = async () => ({ status: 500, body: { error: "the reply was lost" } });
  draftTo("bonjour", "Skip Friday.");
  await sendTo("bonjour");
  const [failed] = sentTo("bonjour");
  const heard = [{ id: failed.key, kind: "heard", body: "Skip Friday.", written: "2026-12-18T07:00:00Z", seq: 4 }];
  assert.deepEqual(conversation({ needs: [] }, [], [], sentTo("bonjour")).map(({ state }) => state), ["failed"]);
  assert.deepEqual(conversation({ needs: [] }, [], heard, sentTo("bonjour")).map(({ id, state }) => [id, state ?? null]), [[failed.key, null]]);
});

test("a draft is kept on the device until it is sent", async () => {
  draftTo("bonjour", "Is the report ready?");
  assert.equal(localStorage.getItem("priory.drafts.talk"), JSON.stringify([["bonjour", "Is the report ready?"]]));
  await sendTo("bonjour");
  assert.equal(localStorage.getItem("priory.drafts.talk"), null);
});

test("a message about a report posts the report, and a retry after a failed send posts the same one", async () => {
  answer = async () => ({ status: 500, body: { error: "the log cannot be reached" } });
  draftTo("bonjour", "Why did this jump?");
  const about = { report: "desk:7", words: "About Nightly, Tue 29 Dec" };
  await sendTo("bonjour", new Date(), about);
  const [failed] = sentTo("bonjour");
  assert.deepEqual(failed.about, about);
  answer = async () => ({ status: 200, body: { ok: "said", heard: "h3" } });
  await retry("bonjour", failed.key);
  assert.deepEqual(posted.map(([, body]) => body), [
    { text: "Why did this jump?", key: failed.key, about: "desk:7" },
    { text: "Why did this jump?", key: failed.key, about: "desk:7" },
  ]);
});
