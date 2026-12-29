import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { holdKey, later, pressKey, releaseKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { seedFlows } from "../.storybook/factory.js";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
import { history as address } from "../router.js";
import { inField } from "../shortcuts.js";
import { AskPage, answers, asksKey } from "./Asks.jsx";
import { DeskDrawer, DeskList, deskKey } from "./Desk.jsx";

// A written answer, on the Desk and on an ask's page: held 5 s for Undo as a tapped option is, and
// back in its box with the focus after an Undo or a failed send, by button and by key.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const ask = (fields) => ({ id: 3, task: 3, key: "ENG-412", step: "implement", state: "open", revision: 1, since: ago(40), question: "Ship the limit change in this release?", options: ["ship", "wait"], recommendation: "ship", refused: [], ...fields });
const FIRST = ask({});
const SECOND = ask({ id: 4, task: 4, key: "ENG-413", question: "Retry the flaky export test?", options: ["retry", "skip"], recommendation: "retry" });
const WORDS = "Rename the limit to requests_per_hour first.";
const itemOf = (one) => ({ kind: "ask", id: one.id, task: one.task, key: one.key, step: one.step, what: one.question, since: one.since, priority: "warning", turn: { party: "you", why: "an ask waits" } });

// An outside ask keeps its own page: a task's ask opened from outside the app moves to its task's thread.
const OUTSIDE = ask({ task: null, key: null });
const seedWith = (first) => (cache) => {
  seedFlows(cache);
  const items = [itemOf(first), itemOf(SECOND)];
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), { revision: 4, counts: {}, items, ranked: items, next: null });
  cache.setQueryData(keyOf("asks"), { asks: [first, SECOND], bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), { runner: "desktop", running: [], waiting: [], asleep: [], up_next: [] });
  cache.setQueryData(keyOf("tasks"), { tasks: [], older: 0 });
  cache.setQueryData(history(null).queryKey, { pages: [{ since: Date.now() - 9 * 3600_000, items: [], failures: [], more: false, next: null, revision: 1 }], pageParams: [null] });
};
const seed = seedWith(FIRST);
const held = (one) => (request) => ({ ok: "held", ask: { ...one, pending: { call: request.body.call, answer: request.body.text, by: "serve", left_ms: 5000 } } });
const withdrawn = (one) => ({ ok: "withdrawn", ask: one });
const posts = (server) => server.sent.filter((request) => request.method === "POST" && request.path.startsWith("/api/asks/"));
const deletes = (server) => server.sent.filter((request) => request.method === "DELETE");

// The page as the app draws it, following the address, with the page's keys, which a field's typing never presses.
const Following = ({ href, keys, children }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const stop = address.subscribe(() => setAt(`${address.location.pathname}${address.location.search}`));
    const press = (event) => inField(event) || keys(event);
    document.addEventListener("keydown", press);
    return () => {
      stop();
      document.removeEventListener("keydown", press);
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href, keys]);
  return <Framed href={at}>{children}</Framed>;
};

export default {
  title: "Written answer",
  render: ({ href }) => (href.startsWith("/asks/") ? <Following href={href} keys={asksKey}><AskPage id="3" /><dialog id="answer" /></Following> : <Following href={href} keys={deskKey}><DeskList /><DeskDrawer /></Following>),
  args: { href: "/?card=ask:3" },
  globals: { viewport: { value: "wide" } },
  parameters: { layout: "fullscreen", seed },
  // A draft outlives the page, so each story starts with none.
  beforeEach: () => answers.set({ ...answers.get(), pending: null, drafts: new Map(), notices: new Map(), writing: new Set() }),
};

async function write(page, words = WORDS) {
  await later(650);
  // A real tap gives the story's frame the browser's keys, and the box opens with the focus in it.
  await tap(await page.findByRole("button", { name: /^Write an answer/ }));
  const field = await page.findByRole("textbox", { name: /Your answer/ });
  await waitFor(() => expect(field).toHaveFocus());
  await userEvent.type(field, words, { skipClick: true });
  return field;
}

async function ctrlEnter() {
  await holdKey("Control");
  await holdKey("Enter");
  await releaseKey("Enter");
  await releaseKey("Control");
}

// The words come back in the box, with the focus in it and the caret after them.
async function wordsBack(page) {
  const field = await page.findByRole("textbox", { name: /Your answer/ });
  await waitFor(() => expect(field).toHaveValue(WORDS));
  await waitFor(() => expect(field).toHaveFocus());
  await expect(field.selectionStart).toBe(WORDS.length);
}

/** Send on the Desk, with a late reply: the words go held, the reader moves on, and Undo, also late, brings them back. */
export const DeskSendThenUndo = {
  parameters: { server: { "POST /api/asks/3/answer": late(held(FIRST)), "DELETE /api/asks/3/answer/*": late(withdrawn(FIRST)) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await write(page);
    await step("Send sends the words once, held 5 s, and says Sending while the reply is late", async () => {
      await tap(page.getByRole("button", { name: /^Send/ }));
      await waitFor(() => expect(posts(server).map((request) => request.body)).toEqual([expect.objectContaining({ text: WORDS, revision: 1, hold_ms: 5000 })]));
      await expect(page.getByRole("button", { name: /Sending/ })).toBeVisible();
      server.release();
    });
    await step("the reader moves on, and the strip names the words", async () => {
      await waitFor(() => expect(canvasElement.querySelector("#card-q")?.textContent).toMatch(/Retry the flaky export test/));
      await expect(canvasElement.querySelector('.sent[data-ask="3"]').textContent).toMatch(/Answered Rename the limit/);
    });
    await step("Undo from the next ask, late too, goes back to the words", async () => {
      await tap(canvasElement.querySelector('.sent[data-ask="3"] .btn'));
      await waitFor(() => expect(deletes(server)).toHaveLength(1));
      server.release();
      await waitFor(() => expect(canvasElement.querySelector("#card-q")?.textContent).toMatch(/Ship the limit change/));
      await wordsBack(page);
    });
  },
};

/** Ctrl Enter on the Desk, then Z: a failed Undo says why and keeps the strip, and a second Z takes the words back. */
export const DeskKeysThenFailedUndo = {
  parameters: { server: { "POST /api/asks/3/answer": held(FIRST), "DELETE /api/asks/3/answer/*": [fail(500, { error: "the state is locked" }), withdrawn(FIRST)] } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await write(page);
    await step("Ctrl Enter sends the words held", async () => {
      await ctrlEnter();
      await waitFor(() => expect(posts(server)).toHaveLength(1));
      await expect(posts(server)[0].body.hold_ms).toBe(5000);
      await waitFor(() => expect(canvasElement.querySelector('.sent[data-ask="3"]')).not.toBeNull());
    });
    await step("Z with a failed reply says why, and the strip stays", async () => {
      await pressKey("z");
      await waitFor(() => expect(page.getByText(/Could not undo: the state is locked/)).toBeVisible());
      await expect(canvasElement.querySelector('.sent[data-ask="3"]')).not.toBeNull();
    });
    await step("Z again takes the words back into the box", async () => {
      await pressKey("z");
      await waitFor(() => expect(deletes(server)).toHaveLength(2));
      await wordsBack(page);
    });
  },
};

/** A send that fails on the Desk keeps the words in the box, with the focus, and the reader stays. */
export const DeskFailedSend = {
  parameters: { server: { "POST /api/asks/3/answer": late(fail(0)) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await write(page);
    await step("Send with a reply that is late, then dropped", async () => {
      await tap(page.getByRole("button", { name: /^Send/ }));
      await waitFor(() => expect(posts(server)).toHaveLength(1));
      server.release();
      await waitFor(() => expect(page.getByText(/The connection dropped/)).toBeVisible());
    });
    await step("the words stay, with the focus, on the same ask", async () => {
      await expect(canvasElement.querySelector("#card-q")?.textContent).toMatch(/Ship the limit change/);
      await wordsBack(page);
    });
  },
};

// An irreversible ask: Ship cannot be undone, Wait can.
const SHIP = ask({ risk: ["irreversible"], undoable: ["wait"] });
const SHIP_WORDS = "Ship: after the release notes";

/** Words that answer Ship arm on the first Send, as Ship's own button does, and go as the option on the second, with no hold. */
export const DeskWordsThatShipTakeTwoPresses = {
  parameters: { seed: seedWith(SHIP), server: { "POST /api/asks/3/answer": late({ ok: "answered", ask: { ...SHIP, state: "answered", answer: "ship" } }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await write(page, SHIP_WORDS);
    await step("the first Send sends nothing and says why", async () => {
      await tap(page.getByRole("button", { name: /^Send/ }));
      await page.findByText(/These words answer ship, which cannot be undone/);
      await expect(posts(server)).toEqual([]);
    });
    await step("the second Send sends them as the option, held for nothing, while the reply is late", async () => {
      await later(600);
      await tap(page.getByRole("button", { name: /^Send/ }));
      await waitFor(() => expect(posts(server).map((request) => request.body)).toEqual([expect.objectContaining({ option: SHIP_WORDS, revision: 1 })]));
      await expect(posts(server)[0].body.hold_ms).toBeUndefined();
      server.release();
    });
  },
};

/** Other words on the same ask go on one Send, as written words did before any hold. */
export const DeskOtherWordsOnAnIrreversibleAsk = {
  parameters: { seed: seedWith(SHIP), server: { "POST /api/asks/3/answer": fail(422, { error: "the run ended" }) } },
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    await write(page);
    await tap(page.getByRole("button", { name: /^Send/ }));
    await waitFor(() => expect(posts(server).map((request) => request.body)).toEqual([expect.objectContaining({ text: WORDS, revision: 1 })]));
    await expect(posts(server)[0].body.hold_ms).toBeUndefined();
    await wordsBack(page);
  },
};

/** Ctrl Enter on an ask's page, with a late reply: the strip takes the options' place, and Z, late too, brings the words back. */
export const AskPageKeysThenUndo = {
  args: { href: "/asks/3" },
  parameters: { seed: seedWith(OUTSIDE), server: { "POST /api/asks/3/answer": late(held(OUTSIDE)), "DELETE /api/asks/3/answer/*": late(withdrawn(OUTSIDE)) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await write(page);
    await step("Ctrl Enter sends the words held, and the strip takes the options' place", async () => {
      await ctrlEnter();
      await waitFor(() => expect(posts(server)).toHaveLength(1));
      await expect(posts(server)[0].body).toMatchObject({ text: WORDS, hold_ms: 5000 });
      server.release();
      await waitFor(() => expect(canvasElement.querySelector('.sent[data-ask="3"]')).not.toBeNull());
      await expect(page.queryByRole("button", { name: /^ship/ })).toBeNull();
    });
    await step("Z, with a late reply, brings the words back", async () => {
      await pressKey("z");
      await waitFor(() => expect(deletes(server)).toHaveLength(1));
      server.release();
      await wordsBack(page);
    });
  },
};

/** Send on an ask's page that fails keeps the words, with the focus, under the reason. */
export const AskPageFailedSend = {
  args: { href: "/asks/3" },
  parameters: { seed: seedWith(OUTSIDE), server: { "POST /api/asks/3/answer": fail(503, { error: "no daemon" }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await write(page);
    await step("Send fails: the reason shows and the words stay, with the focus", async () => {
      await tap(page.getByRole("button", { name: /^Send/ }));
      await waitFor(() => expect(posts(server)).toHaveLength(1));
      await waitFor(() => expect(page.getAllByText(/no priory daemon runs/)[0]).toBeVisible());
      await wordsBack(page);
    });
  },
};
