import { expect, waitFor, within } from "storybook/test";
import { Framed, seedAvatar } from "../.storybook/framed.jsx";
import { holdKey, later, releaseKey, stopClock, tap, tapWhileBusy } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { chat } from "../chat.js";
import { keyOf } from "../queries.js";
import { abbot, abbotList } from "../reads/abbots.js";
import { journalEntries, journals } from "../reads/journals.js";
import { ASK, ASLEEP, AVATAR_SVG, BUSY, CHIEF, EMPTY, PROJECTS, FULL, HEARD, LISTED, NEAR_CAP, PAUSED, RAIL, SAID, VIEW_ONLY } from "./abbot-fixtures.js";
import { Abbot } from "./Abbot.jsx";

const AVATAR = RAIL[0].avatar;
const page = (entries) => ({ pages: [{ entries, next: null }], pageParams: [null] });

const seeded = (panel, said, { heard = [], sent = [] } = {}) => (cache) => {
  cache.setQueryData(abbot("bonjour").queryKey, { ...panel, avatar: AVATAR });
  cache.setQueryData(journalEntries("abbot-bonjour", "said").queryKey, page(said));
  cache.setQueryData(journalEntries("abbot-bonjour", "heard").queryKey, page(heard));
  cache.setQueryData(keyOf("asks"), { asks: panel.needs.length ? [LISTED] : [], bands: [], older: { answered: 0, withdrawn: 0 } });
  chat.set({ drafts: new Map(), sent: new Map([["bonjour", sent]]) });
  seedAvatar(cache, AVATAR, AVATAR_SVG);
};

const SENDING = { key: "sent-1", text: "Move the standup to 08:00 on Fridays.", at: "2026-12-18T06:20:00Z", state: "sending" };

export default {
  title: "Abbot",
  component: Abbot,
  render: (args) => <Framed href={args.href ?? "/abbots/bonjour"} abbots={args.abbots ?? RAIL.slice(0, 1)}><Abbot /></Framed>,
  parameters: { layout: "fullscreen" },
};

export const Work = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(FULL, SAID) } };

export const WorkNothingNeeded = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(EMPTY, []) } };

export const Conversation = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(FULL, SAID, { heard: HEARD }) } };

export const ConversationEmpty = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(EMPTY, []) } };

export const PendingSend = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(FULL, SAID, { heard: HEARD, sent: [SENDING] }) } };

export const FailedSend = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(FULL, SAID, { heard: HEARD, sent: [{ ...SENDING, state: "failed", error: "the server answered 500" }] }) } };

export const Thinking = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded({ ...FULL, state: "awake" }, SAID, { heard: HEARD }) } };

export const Paused = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded({ ...FULL, state: "paused", breaker: { ask: 4, task: 1 } }, SAID, { heard: HEARD }) } };

export const AsleepNoCaps = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(ASLEEP, []) } };

export const NearDayCap = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(NEAR_CAP, SAID) } };

export const PausedByBreaker = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(PAUSED, SAID) } };

export const TwoWorkersFiveWakes = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(BUSY, SAID) } };

export const ViewOnly = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(VIEW_ONLY, SAID) } };

export const Projects = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(CHIEF, SAID) } };

export const OneProjectAllDone = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded({ ...CHIEF, projects: [{ ...PROJECTS[0], progress: { done: 8, planned: 8 }, next: [] }] }, SAID) } };

export const ProjectsViewOnly = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded({ ...VIEW_ONLY, projects: PROJECTS.map((project) => ({ ...project, workers: { ...project.workers, running: null } })) }, SAID) } };

const LONG = { id: "a-very-long-abbot-id-that-keeps-going", name: "An abbot whose name runs far past the width of any row it sits in", avatar: null };
const ROSTER = [...RAIL, LONG];
const listed = (panels) => (cache) => {
  cache.setQueryData(abbotList.queryKey, { abbots: panels });
  seedAvatar(cache, AVATAR, AVATAR_SVG);
};
const asleep = (id, name, extra = {}) => ({ ...ASLEEP, id, name, journal: `abbot-${id}`, ...extra });

export const List = {
  args: { href: "/abbots", abbots: ROSTER },
  parameters: { seed: listed([
    { ...FULL, ...asleep("bonjour", "Bonjour"), needs: [ASK] },
    { ...BUSY, id: "lookout", name: "Lookout", journal: "abbot-lookout", needs: [] },
    asleep("scribe", "Scribe", { automations: [{ ...FULL.automations[0], next: "2026-12-25T16:00:00Z" }] }),
    { ...VIEW_ONLY, ...asleep(LONG.id, LONG.name), state: null, from: null },
  ]) },
};

export const ListEmpty = { args: { href: "/abbots", abbots: [] }, parameters: { seed: listed([]) } };

export const ListUnread = { args: { href: "/abbots", abbots: ROSTER } };

const LIMIT = 8 * 1048576;
const withJournal = (cache) => {
  seeded(FULL, SAID, { heard: HEARD })(cache);
  cache.setQueryData(journals().queryKey, { journals: [{ trigger: "abbot-bonjour", entries: SAID.length + HEARD.length, documents: 0, bytes: 2048, limit: LIMIT, written: SAID[0].written, keep: 200, reads: [] }, { trigger: "standup", entries: 0, documents: 0, bytes: 0, limit: LIMIT, written: SAID[0].written, keep: 200, reads: [] }] });
  cache.setQueryData(journalEntries("abbot-bonjour", null).queryKey, { pages: [{ trigger: "abbot-bonjour", kinds: ["heard", "said"], entries: [...SAID, ...HEARD], next: null }], pageParams: [null] });
  cache.setQueryData(journalEntries("standup", null).queryKey, page([]));
};

export const Journal = { args: { href: "/abbots/bonjour#journal" }, parameters: { seed: withJournal } };

// Faults a browser review found. Each story failed on the code before its fix.
const PHONE = { viewport: { value: "phone" } };
const NEXT = { ...ASK, id: 5, what: 'Move tomorrow\'s standup? ["move","keep"]' };
const NEXT_LISTED = { ...LISTED, id: 5, question: "Move tomorrow's standup?", options: ["move", "keep"] };
const listing = (asks) => ({ asks, bands: [], older: { answered: 0, withdrawn: 0 } });

// The docked ask is answered on another device and the next takes its place: the dock names it.
export const DockNamesTheAskAfterOneAnsweredElsewhere = {
  args: { href: "/abbots/bonjour#talk" },
  globals: PHONE,
  parameters: {
    seed: seeded(FULL, SAID, { heard: HEARD }),
    server: { "GET /api/abbots/bonjour": { ...FULL, needs: [NEXT], avatar: AVATAR }, "GET /api/asks": listing([NEXT_LISTED]) },
  },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await step("the dock offers the first ask", async () => {
      await page.findByRole("button", { name: /^post/ });
    });
    await step("another device answers it, and the next ask docks with its name", async () => {
      await server.refresh();
      await page.findByRole("button", { name: /^move/ });
      await expect(canvasElement.querySelector(".tdock .dfor")).toHaveTextContent("Answering Move tomorrow's standup?");
    });
  },
};

const HELD = (request) => ({ ask: { ...LISTED, pending: { call: request.body.call, answer: request.body.option, due: "2099-01-01T00:00:00Z" } } });

// Enter held on an option answers it; the late reply moves the focus to Undo, and the held key
// must not go on to press it.
export const HeldEnterLeavesUndoAlone = {
  args: { href: "/abbots/bonjour#talk" },
  globals: PHONE,
  parameters: { seed: seeded(FULL, SAID, { heard: HEARD }), server: { "POST /api/asks/4/answer": late(HELD) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await step("Enter goes down on post", async () => {
      const post = await page.findByRole("button", { name: /^post/ });
      await later(600);
      post.focus();
      await holdKey("Enter");
      await expect(server.sent.filter((request) => request.method === "POST")).toHaveLength(1);
    });
    await step("the reply lands late and the focus moves to Undo", async () => {
      server.release();
      const undo = await page.findByRole("button", { name: /Undo/ });
      await waitFor(() => expect(undo).toHaveFocus());
    });
    await step("the held Enter repeats, and Undo stays unpressed", async () => {
      await holdKey("Enter");
      await releaseKey("Enter");
      await expect(server.sent.filter((request) => request.method === "DELETE")).toEqual([]);
      await expect(canvasElement.querySelector(".sent")).toHaveTextContent("Answered post");
    });
  },
};

const FOLDED = {
  args: { href: "/abbots/bonjour#talk" },
  globals: { viewport: { value: "keyboard" } },
  parameters: { seed: seeded(FULL, SAID, { heard: HEARD }), server: { "POST /api/asks/4/answer": HELD } },
};

const foldOptions = (page, step) => step("a tap in the message box folds the options", async () => {
  await expect(matchMedia("(pointer: coarse)").matches).toBe(true);
  await tap(await page.findByRole("textbox", { name: "Message Bonjour" }));
  await page.findByRole("button", { name: /^Answer Post the summary/ });
  await expect(page.queryByRole("button", { name: /^post/ })).toBeNull();
});

// Above a phone's keyboard the dock folds its options to one line. A tap on it brings them back,
// so a second tap on them at once must not answer. The stopped clock makes it at once on any machine.
export const FoldedOptionsHoldOffTheTapThatOpenedThem = {
  ...FOLDED,
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await foldOptions(page, step);
    await step("a tap on the fold, then a second at once on an option, answers nothing", async () => {
      stopClock();
      await tap(page.getByRole("button", { name: /^Answer Post the summary/ }));
      await waitFor(() => expect(page.getByRole("button", { name: /^post/ })).toHaveFocus());
      await tap(page.getByRole("button", { name: /^post/ }));
      await expect(server.sent.filter((request) => request.method === "POST")).toEqual([]);
    });
    await step("once the options have shown for a moment, a tap answers", async () => {
      await later(600);
      await tap(page.getByRole("button", { name: /^post/ }));
      await page.findByRole("button", { name: /Undo/ });
      await expect(server.sent.filter((request) => request.method === "POST")).toHaveLength(1);
    });
  },
};

// A slow phone handles a tap long after the finger lands. A double tap's second tap must not
// answer, however late the phone gets to it: the guard counts from the finger, not the handler.
export const FoldedOptionsHoldOffASecondTapABusyPhoneHandlesLate = {
  ...FOLDED,
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await foldOptions(page, step);
    await step("a tap on the fold, and a second on an option 100 ms on that the phone handles 800 ms late, answer nothing", async () => {
      await tap(page.getByRole("button", { name: /^Answer Post the summary/ }));
      const post = page.getByRole("button", { name: /^post/ });
      await tapWhileBusy(post, { after: 100, busy: 800 });
      await expect(post).not.toHaveAttribute("aria-busy");
      await expect(server.sent.filter((request) => request.method === "POST")).toEqual([]);
    });
  },
};

// The answer fails: the dock says why and keeps the options for another try.
export const AnswerThatFailsKeepsTheOptions = {
  args: { href: "/abbots/bonjour#talk" },
  globals: { viewport: { value: "wide" } },
  parameters: { seed: seeded(FULL, SAID, { heard: HEARD }), server: { "POST /api/asks/4/answer": late(fail(500, { error: "the daemon is restarting" })) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await step("a tap on post sends it, and the reply is late", async () => {
      const post = await page.findByRole("button", { name: /^post/ });
      await later(600);
      await tap(post);
      await waitFor(() => expect(page.getByRole("button", { name: /^post/ })).toHaveAttribute("aria-busy", "true"));
    });
    await step("the reply fails, and the options come back with the reason", async () => {
      server.release();
      await page.findByText(/the daemon is restarting/);
      await waitFor(() => expect(page.getByRole("button", { name: /^post/ })).not.toHaveAttribute("aria-disabled"));
    });
  },
};
