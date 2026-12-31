import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed, seedAvatar, seedOrder } from "../.storybook/framed.jsx";
import { holdKey, later, releaseKey, stopClock, tap, tapWhileBusy } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { chat } from "../chat.js";
import { keyOf } from "../queries.js";
import { history as address, followLink, hrefOf } from "../router.js";
import { abbot, abbotList } from "../reads/abbots.js";
import { journalEntries, journals } from "../reads/journals.js";
import { ASK, ASLEEP, AVATAR_SVG, BUSY, CAPPED, CHIEF, EIGHT, EIGHT_PANELS, EMPTY, PROJECTS, FULL, HEARD, LISTED, NEAR_CAP, OFFLINE, PAUSED, RAIL, SAID, STANDUP, VIEW_ONLY } from "./abbot-fixtures.js";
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

const PHONE = { viewport: { value: "phone" } };
const listing = (asks) => ({ asks, bands: [], older: { answered: 0, withdrawn: 0 } });

const SENDING = { key: "sent-1", text: "Move the standup to 08:00 on Fridays.", at: "2026-12-18T06:20:00Z", state: "sending" };

export default {
  title: "Abbot",
  component: Abbot,
  render: (args) => <Framed href={args.href ?? "/abbots/bonjour"} abbots={args.abbots ?? RAIL.slice(0, 1)}><Abbot /></Framed>,
  parameters: { layout: "fullscreen" },
};

export const Talk = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(FULL, SAID, { heard: HEARD }) } };

export const ConversationEmpty = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(EMPTY, []) } };

export const PendingSend = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(FULL, SAID, { heard: HEARD, sent: [SENDING] }) } };

export const FailedSend = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(FULL, SAID, { heard: HEARD, sent: [{ ...SENDING, state: "failed", error: "the server answered 500" }] }) } };

export const Thinking = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded({ ...FULL, state: "awake" }, SAID, { heard: HEARD }) } };

// With the keyboard open, the newest message and the box both stay in sight.
export const TalkWithTheKeyboardOpen = {
  args: { href: "/abbots/bonjour#talk" },
  globals: { viewport: { value: "keyboard" } },
  parameters: { seed: seeded(EMPTY, SAID, { heard: HEARD }) },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await step("a tap in the box keeps the newest message above it", async () => {
      const box = await page.findByRole("textbox", { name: "Message Bonjour" });
      await tap(box);
      await waitFor(() => {
        const newest = [...canvasElement.querySelectorAll(".th > li")].at(-1).getBoundingClientRect();
        const field = box.getBoundingClientRect();
        expect(newest.bottom).toBeLessThanOrEqual(field.top);
        expect(newest.top).toBeGreaterThanOrEqual(0);
        expect(field.bottom).toBeLessThanOrEqual(innerHeight);
      });
    });
  },
};

const ALERTS = { ...STANDUP, trigger: "alerts", source: "slack", on: "message", next: null, when: "on slack message", journal: false };
const triaged = (panel) => (cache) => {
  seeded(panel, SAID)(cache);
  cache.setQueryData(journalEntries("abbot-bonjour", "triage").queryKey, page([{ id: "t1", kind: "triage", body: { outcome: "act", summary: "The 5xx rate came from one pod. I gave its restart to a worker.", wake: 20 } }]));
};

// The head's one line of vitals, its open ask above the views, and beside the view only its plan and last wakes.
export const HeadAndBeside = {
  args: { href: "/abbots/bonjour#talk" },
  parameters: { seed: seeded({ ...CHIEF, needs: [ASK] }, SAID, { heard: HEARD }) },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await step("the ask sits above the views, and the thread does not repeat it", async () => {
      const ask = await page.findByRole("region", { name: "Chief asks you" });
      const views = page.getByRole("radiogroup", { name: "View" });
      await expect(ask.getBoundingClientRect().bottom).toBeLessThanOrEqual(views.getBoundingClientRect().top);
      await expect(page.getAllByText("Post the summary to the team channel?")).toHaveLength(1);
    });
    await step("beside the view, the last wakes name both ends and count each outcome, and no next wake repeats the head", async () => {
      const aside = within(page.getByRole("complementary", { name: "More about Chief" }));
      await expect(aside.getByRole("img", { name: /^5 wakes, oldest first, from \S+ to \S+\. 3 acted, 1 wrote a note, 1 went back to sleep\.$/ })).toBeVisible();
      await expect(aside.queryByText("Wakes next")).toBeNull();
    });
  },
};

// A phone: the open ask comes first, under the name and its one line of vitals.
export const AskFirstOnAPhone = {
  args: { href: "/abbots/bonjour#talk" },
  globals: PHONE,
  parameters: { seed: seeded({ ...BUSY, needs: [ASK] }, SAID, { heard: HEARD }) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    const ask = await page.findByRole("region", { name: "Bonjour asks you" });
    await expect(ask.getBoundingClientRect().bottom).toBeLessThanOrEqual(page.getByRole("radiogroup", { name: "View" }).getBoundingClientRect().top);
    await expect(ask.getBoundingClientRect().bottom).toBeLessThanOrEqual(canvasElement.ownerDocument.documentElement.clientHeight);
  },
};

// Three open asks, one 600 characters long with a context: the head shows one, cut to a few lines,
// and the views, some of the thread, the options and the message box all stay on the screen.
const LONG_QUESTION = `${"The supplier raised the price of the speckled mugs again this morning, and the sheet now disagrees with the shop on four items. ".repeat(4)}Raise our price to match, or keep it and take the lower margin until the next order?`.slice(0, 600);
const MANY = [
  { ...ASK, id: 4, what: `${LONG_QUESTION} ["raise","keep"]` },
  { ...ASK, id: 5, what: 'Move tomorrow\'s standup? ["move","keep"]', since: "2026-12-18T06:06:00Z" },
  { ...ASK, id: 6, what: 'Skip Friday\'s retro? ["skip","keep"]', since: "2026-12-18T06:07:00Z" },
];
const MANY_LISTED = [
  { ...LISTED, id: 4, question: LONG_QUESTION, options: ["raise", "keep"], text: "At the old price the margin drops from **41%** to 36%. The two shops we compare with sell theirs higher, and the next order goes out on Friday, so the choice holds for a week at least." },
  { ...LISTED, id: 5, question: "Move tomorrow's standup?", options: ["move", "keep"] },
  { ...LISTED, id: 6, question: "Skip Friday's retro?", options: ["skip", "keep"] },
];
const manyAsks = (cache) => {
  seeded({ ...BUSY, needs: MANY }, SAID, { heard: HEARD })(cache);
  cache.setQueryData(keyOf("asks"), listing(MANY_LISTED));
};
const allInView = async (canvasElement) => {
  const page = within(canvasElement);
  const height = canvasElement.ownerDocument.documentElement.clientHeight;
  const seen = (element) => { const box = element.getBoundingClientRect(); return box.top >= 0 && box.bottom <= height && box.height > 0; };
  const ask = await page.findByRole("region", { name: "Bonjour asks you" });
  await expect(page.getAllByRole("region", { name: "Bonjour asks you" })).toHaveLength(1);
  await expect(within(ask).getByRole("link", { name: /^2 more asks: show the next/ })).toBeVisible();
  await expect(seen(page.getByRole("radiogroup", { name: "View" }))).toBe(true);
  const thread = canvasElement.querySelector(".atalk-scroll");
  await expect(thread.clientHeight).toBeGreaterThanOrEqual(60);
  await expect(seen(page.getByRole("group", { name: /^Options for / }))).toBe(true);
  await expect(seen(page.getByRole("textbox", { name: "Message Bonjour" }))).toBe(true);
};

export const ThreeAsksOnAPhone = { args: { href: "/abbots/bonjour#talk" }, globals: PHONE, parameters: { seed: manyAsks }, play: ({ canvasElement }) => allInView(canvasElement) };

export const ThreeAsksWide = { args: { href: "/abbots/bonjour#talk" }, globals: { viewport: { value: "wide" } }, parameters: { seed: manyAsks }, play: ({ canvasElement }) => allInView(canvasElement) };

export const Watching = { args: { href: "/abbots/bonjour#watching" }, parameters: { seed: triaged({ ...BUSY, automations: [STANDUP, ALERTS] }) } };

export const WatchingNoTrigger = { args: { href: "/abbots/bonjour#watching" }, parameters: { seed: seeded(ASLEEP, []) } };

export const WatchingPaused = { args: { href: "/abbots/bonjour#watching" }, parameters: { seed: seeded(PAUSED, SAID) } };

export const WatchingCapped = { args: { href: "/abbots/bonjour#watching" }, parameters: { seed: seeded({ ...CAPPED, automations: [STANDUP] }, SAID) } };

export const NearDayCap = { args: { href: "/abbots/bonjour#watching" }, parameters: { seed: seeded(NEAR_CAP, SAID) } };

export const ViewOnly = { args: { href: "/abbots/bonjour#watching" }, parameters: { seed: seeded(VIEW_ONLY, SAID) } };

export const Plan = { args: { href: "/abbots/bonjour#plan" }, parameters: { seed: seeded(CHIEF, SAID) } };

// The second project's tab shows its plan in words; Home goes back to the first.
export const PlanProjectTabs = {
  args: { href: "/abbots/bonjour#plan" },
  parameters: { seed: seeded(CHIEF, SAID) },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await step("a tap on Billing export shows its plan in words", async () => {
      await tap(await page.findByRole("tab", { name: "Billing export" }));
      await page.findByText("First the schema, then the export job.");
    });
    await step("Home goes back to the first project and its ladder", async () => {
      page.getByRole("tab", { name: "Billing export" }).focus();
      await userEvent.keyboard("{Home}");
      await waitFor(() => expect(page.getByRole("tab", { name: /^Admin redesign/ })).toHaveFocus());
      await page.findByRole("list", { name: "Plan of Admin redesign" });
    });
  },
};

export const PlanNoProject = { args: { href: "/abbots/bonjour#plan" }, parameters: { seed: seeded(BUSY, SAID) } };

export const PlanOffline = { args: { href: "/abbots/bonjour#plan" }, parameters: { seed: seeded({ ...OFFLINE, projects: PROJECTS.slice(0, 1) }, SAID) } };

// The abbot's read fails: the page says why, and Retry reads it again.
export const ReadFailed = {
  args: { href: "/abbots/bonjour" },
  parameters: { server: { "GET /api/abbots/bonjour": [fail(500, { error: "the daemon is restarting" }), late({ ...FULL, avatar: null })], "GET /api/journals/*": { entries: [], next: null } } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await step("the failed read says so, with Retry", async () => {
      await tap(await page.findByRole("button", { name: "Retry" }));
    });
    await step("the late second read draws the abbot", async () => {
      server.release();
      await page.findByRole("heading", { name: "Bonjour", level: 1 });
    });
  },
};

const asleep = (id, name, extra = {}) => ({ ...ASLEEP, id, name, journal: `abbot-${id}`, ...extra });
const LONG = { id: "a-very-long-abbot-id-that-keeps-going", name: "An abbot whose name runs far past the width of any row it sits in", avatar: null };
const ROSTER = [...RAIL, LONG];
const listed = (panels) => (cache) => {
  cache.setQueryData(abbotList.queryKey, { abbots: panels });
  seedAvatar(cache, AVATAR, AVATAR_SVG);
};

// Eight abbots in every state a row says. A refresh that changes their spend and words moves no row.
export const EightAbbots = {
  args: { href: "/abbots", abbots: EIGHT },
  parameters: {
    seed: (cache) => {
      listed(EIGHT_PANELS)(cache);
      seedOrder(cache, EIGHT.map((each) => each.id));
      cache.setQueryData(abbot("bonjour").queryKey, EIGHT_PANELS[0]);
      cache.setQueryData(journalEntries("abbot-bonjour", "said").queryKey, page(SAID));
      cache.setQueryData(journalEntries("abbot-bonjour", "heard").queryKey, page(HEARD));
      cache.setQueryData(journalEntries("abbot-lookout", "said").queryKey, page([{ ...SAID[1], id: "l1", body: "Rolled back the API deploy from 08:50." }]));
      cache.setQueryData(keyOf("asks"), listing([LISTED]));
    },
    server: {
      "GET /api/abbots": { abbots: EIGHT_PANELS.map((panel) => ({ ...panel, spend: panel.spend && { ...panel.spend, today: panel.spend.today + 0.05 } })) },
      "GET /api/journals/abbot-lookout": { entries: [{ ...SAID[1], id: "l2", body: "The deploy is back on 1.4.2. The 5xx rate is under 0.1%." }], next: null },
    },
  },
  play: async ({ canvasElement, server, step }) => {
    const rows = () => [...canvasElement.querySelectorAll(".aforrow, .arowlink")].map((row) => row.getBoundingClientRect().top);
    await step("For you lists the stopped task, then each ask, above the eight abbots, the first open beside them", async () => {
      await waitFor(() => expect(rows()).toHaveLength(12));
      const yours = within(canvasElement.querySelector(".afor")).getAllByRole("link");
      await expect(yours.map((row) => row.getAttribute("href"))).toEqual(["/tasks/12", "/abbots/bonjour?ask=4", "/abbots/ferry?ask=4", "/abbots/ferry?ask=5"]);
      await expect(canvasElement.querySelector(".arowlink[aria-current='page']")).toHaveTextContent("Bonjour");
    });
    await step("a refresh changes their words and spend, and no row moves", async () => {
      const before = rows();
      await server.refresh();
      await within(canvasElement).findByText("The deploy is back on 1.4.2. The 5xx rate is under 0.1%.");
      await expect(rows()).toEqual(before);
    });
  },
};

export const EightAbbotsOnAPhone = { args: { href: "/abbots", abbots: EIGHT }, globals: PHONE, parameters: { seed: (cache) => { listed(EIGHT_PANELS)(cache); seedOrder(cache, EIGHT.map((each) => each.id)); } } };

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
const NEXT = { ...ASK, id: 5, what: 'Move tomorrow\'s standup? ["move","keep"]' };
const NEXT_LISTED = { ...LISTED, id: 5, question: "Move tomorrow's standup?", options: ["move", "keep"] };

// The docked ask is answered on another device and the next takes its place: the head shows it.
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
    await step("another device answers it, and the next ask docks, with its question in the head", async () => {
      await server.refresh();
      await page.findByRole("button", { name: /^move/ });
      await expect(page.getByRole("region", { name: "Bonjour asks you" })).toHaveTextContent("Move tomorrow's standup?");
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

// A press of Send leaves the focus in the box, not on the Send button that the empty box disables.
export const SendKeepsTheFocusInTheBox = {
  args: { href: "/abbots/bonjour#talk" },
  globals: { viewport: { value: "wide" } },
  parameters: { seed: seeded(FULL, SAID, { heard: HEARD }), server: { "POST /api/abbots/bonjour/say": late({ ok: "heard" }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const box = await page.findByRole("textbox", { name: "Message Bonjour" });
    await step("the person writes a message and presses Send", async () => {
      await userEvent.type(box, "Move the standup to 08:00.");
      await userEvent.click(page.getByRole("button", { name: /^Send/ }));
    });
    await step("the box is empty and keeps the focus for the next message", async () => {
      await waitFor(() => expect(box).toHaveValue(""));
      await expect(box).toHaveFocus();
      server.release();
    });
  },
};


// An abbot's note to itself, as long as a real wake writes, with a heading, a list and code.
const NOTE = "Wake 14: tasks 212, 219 and 231 still open; ENG-205 merged at 11:02, ENG-212 waits on it, cursor daily-report@9005 seen, deps-upgrade cursor 9006 unchanged, triage said act on the 3 open picks, so I ran the report again with 6 sections and left a note on ENG-219 for the renewal due Friday. The next wake checks the cache hit rate again before the tag goes out. Nothing is asked of the person this wake.\n\n## Open\n\n- `ENG-212`: the retry upload, waits on ENG-205\n- `ENG-219`: renew the certificate\n\n```\ncursor daily-report 9005\ncursor deps-upgrade 9006\n```";
const NOTES = Array.from({ length: 13 }, (_, at) => ({ id: `n${13 - at}`, kind: "note", body: NOTE, task: `abbot:bonjour@${13 - at}`, task_id: null, runner: null, count: 1, written: new Date(Date.UTC(2026, 11, 18, 6 - at)).toISOString() }));
const journaled = (cache) => {
  seeded(BUSY, SAID)(cache);
  cache.setQueryData(journalEntries("abbot-bonjour", null).queryKey, page(NOTES));
  cache.setQueryData(journals().queryKey, { journals: [{ trigger: "abbot-bonjour", entries: NOTES.length, documents: 0, bytes: 9000, limit: 8388608, written: NOTES[0].written, keep: 200, reads: [] }] });
};

// The page following the router, which follows the app's links as main.jsx does, so a press stays in the story's page.
const Followed = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const stop = address.subscribe(() => setAt(hrefOf(address.location)));
    document.addEventListener("click", followLink);
    return () => {
      stop();
      document.removeEventListener("click", followLink);
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at} abbots={RAIL.slice(0, 1)}><Abbot /></Framed>;
};

const scrollerOf = (element) => {
  for (let at = element; at; at = at.parentElement) if (at.scrollHeight > at.clientHeight && /auto|scroll/.test(getComputedStyle(at).overflowY)) return at;
  return document.scrollingElement;
};
const toBottom = (element) => { const box = scrollerOf(element); box.scrollTop = box.scrollHeight; };
const inView = (element) => { const { top, bottom } = element.getBoundingClientRect(); return top >= 0 && bottom <= innerHeight; };

// Watching's journal link and the journal's back link each open the top of what they name, and give its heading the focus.
const opensTheJournal = (viewport) => ({
  render: ({ href }) => <Followed href={href} />,
  args: { href: "/abbots/bonjour#watching" },
  globals: { viewport: { value: viewport } },
  parameters: { seed: journaled },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await step("a press on the journal link, at the bottom of Watching, opens the journal at its top", async () => {
      const link = await page.findByRole("link", { name: "Open the journal, 13 entries" });
      toBottom(link);
      await tap(link);
      await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour#journal"));
      const heading = await page.findByRole("heading", { level: 2, name: "Journal" });
      await waitFor(() => expect(canvasElement.querySelectorAll(".jentry")).toHaveLength(13));
      await waitFor(() => expect(heading).toHaveFocus());
      await expect(inView(page.getByRole("link", { name: "Watching" }))).toBe(true);
      await expect(canvasElement.querySelector(".aview").scrollTop).toBe(0);
    });
    await step("Back, at the bottom of the journal, opens Watching at its top", async () => {
      toBottom(canvasElement.querySelectorAll(".jentry")[12]);
      address.back();
      await wakesNextOnTop(page, canvasElement);
    });
    await step("a press on Watching, above the journal, opens Watching at its top", async () => {
      address.forward();
      await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour#journal"));
      await tap(await page.findByRole("link", { name: "Watching" }));
      await wakesNextOnTop(page, canvasElement);
    });
  },
});
const wakesNextOnTop = async (page, canvasElement) => {
  await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour#watching"));
  const heading = await page.findByRole("heading", { level: 2, name: "Wakes next" });
  await waitFor(() => expect(heading).toHaveFocus());
  await expect(inView(heading)).toBe(true);
  await expect(canvasElement.querySelector(".aview").scrollTop).toBe(0);
};
export const JournalLinkWide = opensTheJournal("wide");
export const JournalLinkOnAPhone = opensTheJournal("phone");
