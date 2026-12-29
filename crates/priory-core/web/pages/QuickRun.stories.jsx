import { useLayoutEffect, useState } from "react";
import { expect, waitFor, within } from "storybook/test";
import { seedFlows } from "../.storybook/factory.js";
import { Framed } from "../.storybook/framed.jsx";
import { later, middle, pressKey, swipe, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { session } from "../session.js";
import { useSize } from "../hooks/useScreen.js";
import { keyOf } from "../queries.js";
import { history as address } from "../router.js";
import { DeskDrawer, DeskList, DeskPage, deskKey } from "./Desk.jsx";

// Quick run over a deck that holds three quick asks, a merge ask, another runner's ask, an ask with
// a long text and a stopped task: only the three quick asks show, and each answer keeps its strip.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
// Each agent states high confidence, so its recommended option is filled (DESIGN.md, confidence).
const ask = (id, task, fields) => ({ id, task, key: `ENG-${task}`, step: "implement", state: "open", revision: 1, since: ago(60 - task), dismissable: true, confidence: "high", ...fields });
const QUICK = [
  ask(11, 305, { question: "Keep old collection links?", options: ["Redirect", "Show archive"], recommendation: "Redirect", rationale: "I'd redirect archived collections to their nearest in-stock category.", tradeoff: "A redirect keeps bookmarks working but loses the original selection." }),
  ask(12, 306, { step: "plan", question: "How often should stock sync retry?", options: ["Exponential, capped at 10 min", "Every minute", "Wait for a manual retry"], recommendation: "Exponential, capped at 10 min", rationale: "I'd double the wait after each failed request, up to ten minutes.", tradeoff: "A fixed delay catches up sooner after a brief outage, but adds load during a long one." }),
  ask(13, 308, { question: "Cap the waitlist per size?", options: ["Cap at 50", "No limit"], recommendation: "Cap at 50", rationale: "I'd stop at 50 names per size. The next batch makes 12 bowls in each size.", tradeoff: "An open list tells us more about demand, but most subscribers would miss this batch." }),
];
const OTHERS = [
  ask(14, 309, { step: "merge", question: "Merge #279?", options: ["Merge", "Wait"], recommendation: "Merge", risk: ["irreversible"] }),
  ask("laptop:15", 310, { question: "Which receipt goes in the box?", options: ["Gift slip", "Full receipt"], recommendation: "Gift slip", runner: "laptop", submissions: [] }),
  ask(16, 311, { question: "Which glaze names stay?", options: ["Keep", "Rename"], recommendation: "Keep", text: "Two glazes share CUP-12. ".repeat(20) }),
];
const ASKS = [...QUICK, ...OTHERS];
const TASKS = ASKS.map((each) => ({ id: each.task, key: each.key, title: each.question, state: "asked", workflow: "build", step: each.step, runner: "desktop" }));
const itemOf = (each) => ({ kind: "ask", id: each.id, task: each.task, key: each.key, step: each.step, what: each.question, since: each.since, priority: "warning", turn: { party: "you", why: "an ask waits" } });
const STOPPED = { kind: "blocked", id: 7, task: 7, key: "ENG-227", step: "implement", what: "The test cluster refused the connection", priority: "alarm", since: ago(90), turn: { party: "you", why: "blocked" } };
const deskOf = (asks) => {
  const ranked = [STOPPED, ...asks.map(itemOf)];
  return { revision: 4, counts: {}, items: ranked, ranked, next: null };
};
const listing = (asks) => ({ asks, bands: [], older: { answered: 0, withdrawn: 0 } });

const seeded = (asks) => (cache) => {
  seedFlows(cache);
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), deskOf(asks));
  cache.setQueryData(keyOf("asks"), listing(asks));
  cache.setQueryData(keyOf("queue"), { runner: "desktop", running: [], waiting: [], asleep: [], up_next: [] });
  cache.setQueryData(keyOf("tasks"), { tasks: TASKS, older: 0 });
};

// Quick run as the app draws it: the run alone on every screen, with the Desk's keys, following the address.
const Run = ({ href }) => {
  const size = useSize();
  if (size === "compact") return <DeskPage />;
  return href.includes("view=run") ? <DeskList /> : <><DeskList /><DeskDrawer /></>;
};
const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const stop = address.subscribe(() => setAt(`${address.location.pathname}${address.location.search}`));
    document.addEventListener("keydown", deskKey);
    return () => {
      stop();
      document.removeEventListener("keydown", deskKey);
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><Run href={at} /></Framed>;
};

const heldReply = (one) => (request) => ({ ok: "held", ask: { ...one, pending: { call: request.body.call, answer: request.body.option, by: "serve", left_ms: 5000 } } });
const undone = (one) => ({ ok: "withdrawn", ask: one });
const posts = (server) => server.sent.filter((request) => request.method === "POST" && request.path !== "/api/seen");
const deletes = (server) => server.sent.filter((request) => request.method === "DELETE").map((request) => request.path.split("/")[3]);
const strips = (element) => [...element.querySelectorAll(".qrun .sent")].map((strip) => strip.dataset.ask);
const current = (element) => element.querySelector('.qask[aria-current="true"]')?.dataset.id;
const replies = Object.fromEntries(QUICK.flatMap((one) => [[`POST /api/asks/${one.id}/answer`, heldReply(one)], [`DELETE /api/asks/${one.id}/answer/*`, undone(one)]]));

export default {
  title: "Desk/Quick run",
  render: ({ href }) => <Following href={href} />,
  args: { href: "/?view=run" },
  parameters: { layout: "fullscreen", seed: seeded(ASKS), server: replies },
};

/** The three quick asks, the first in focus; the merge ask, another runner's and the ask to read are absent. */
export const Desktop = {
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Keep old collection links?" });
    await expect([...canvasElement.querySelectorAll(".qask")].map((row) => row.dataset.id)).toEqual(["11", "12", "13"]);
    for (const absent of ["Merge #279?", "Which receipt goes in the box?", "Which glaze names stay?"]) await expect(page.queryByRole("heading", { name: absent })).toBeNull();
    await expect(page.getByText("3 left")).toBeVisible();
    await expect(current(canvasElement)).toBe("11");
    await expect(canvasElement.querySelector('.qask[data-id="11"] .opt.filled').textContent).toMatch(/Redirect/);
    // Every option of every ask shows, wrapped or stacked, and none hides behind "N options".
    for (const name of ["Exponential, capped at 10 min", "Every minute", "Wait for a manual retry", "Cap at 50", "No limit"]) await expect(page.getByRole("button", { name: new RegExp(`^${name}`) })).toBeVisible();
    await expect(canvasElement.querySelector(".qrun .allopts")).toBeNull();
    // The agent's face sits on the key's line, and its name before its words.
    await expect(canvasElement.querySelector('.qask[data-id="11"] .qhead .pface')).toBeTruthy();
    await expect(canvasElement.querySelector('.qask[data-id="11"] .says').textContent).toMatch(/^\S+ · I'd redirect/);
  },
};
export const Wide = { ...Desktop, globals: { viewport: { value: "wide" } } };
export const Tablet = { ...Desktop, globals: { viewport: { value: "tablet" } } };
export const Phone = { ...Desktop, globals: { viewport: { value: "phone" } } };

/** Three answers in a row, by key and by tap, then Z takes back the newest, then the one before, then the first. */
export const ThreeTakenBack = {
  globals: { viewport: { value: "wide" } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Keep old collection links?" });
    await step("1 answers the ask in focus, and the focus moves on", async () => {
      await later(650);
      await pressKey("1");
      await waitFor(() => expect(strips(canvasElement)).toEqual(["11"]));
      await waitFor(() => expect(current(canvasElement)).toBe("12"));
    });
    await step("a digit within 600 ms of the move answers nothing", async () => {
      await pressKey("2");
      await expect(posts(server).length).toBe(1);
    });
    await step("2 answers the second, and a tap answers the third", async () => {
      await later(650);
      await pressKey("2");
      await waitFor(() => expect(strips(canvasElement)).toEqual(["11", "12"]));
      await later(650);
      await tap(await page.findByRole("button", { name: /^Cap at 50/ }));
      await waitFor(() => expect(strips(canvasElement)).toEqual(["11", "12", "13"]));
      await expect(posts(server).map((request) => request.body)).toEqual([
        expect.objectContaining({ option: "Redirect", hold_ms: 5000 }),
        expect.objectContaining({ option: "Every minute", hold_ms: 5000 }),
        expect.objectContaining({ option: "Cap at 50", hold_ms: 5000 }),
      ]);
      await expect(page.getByText("No quick asks left.")).toBeVisible();
    });
    await step("Z takes back the third, then the second, then the first", async () => {
      for (const [taken, left] of [["13", ["11", "12"]], ["12", ["11"]], ["11", []]]) {
        await pressKey("z");
        await waitFor(() => expect(deletes(server).at(-1)).toBe(taken));
        await waitFor(() => expect(strips(canvasElement)).toEqual(left));
      }
      await expect(page.getByText("3 left")).toBeVisible();
    });
  },
};

/** On a phone a swipe moves the focus and never answers, even when it ends on an option. */
export const SwipeOnlyMoves = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const option = await page.findByRole("button", { name: /^Redirect/ });
    await later(650);
    await step("a swipe left moves to the next ask", async () => {
      await swipe(option, -120);
      await waitFor(() => expect(current(canvasElement)).toBe("12"));
    });
    await step("a swipe right over the option in focus moves back, and nothing was sent", async () => {
      await swipe(canvasElement.querySelector('.qask[aria-current="true"] .opt'), 120);
      await waitFor(() => expect(current(canvasElement)).toBe("11"));
      await expect(posts(server)).toEqual([]);
    });
  },
};

/** The last answer still held: the run says what was answered, with its Undo. */
export const NoneLeft = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded([{ ...QUICK[0], pending: { call: "c1", answer: "Redirect", by: "serve", due: new Date(Date.now() + 5000).toISOString() } }, ...OTHERS]) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await page.findByText("No quick asks left.");
    await expect(page.getByText(/You answered 1 ask here/)).toBeVisible();
    await expect(page.getByRole("button", { name: /Undo/ })).toBeVisible();
  },
};

/** Another device answers the ask in focus: its row says so, with no Undo, and the focus moves on. */
export const AnsweredElsewhere = {
  globals: { viewport: { value: "wide" } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Keep old collection links?" });
    await step("the next read holds the first ask answered elsewhere", async () => {
      server.cache.setQueryData(keyOf("asks"), listing(ASKS.map((each) => (each.id === 11 ? { ...each, state: "answered", answer: "Show archive", answered_by: "serve" } : each))));
      await page.findByText(/Answered elsewhere/);
      await expect(canvasElement.querySelector('[data-settled="11"] .btn')).toBeNull();
      await waitFor(() => expect(current(canvasElement)).toBe("12"));
      await expect(page.getByText("2 left")).toBeVisible();
    });
  },
};

/** The options change under the person: a new revision says so and takes no press for 600 ms; options that cannot be undone take the ask out. */
export const OptionsChange = {
  globals: { viewport: { value: "wide" } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Keep old collection links?" });
    await step("revision 2 says the question changed", async () => {
      server.cache.setQueryData(keyOf("asks"), listing(ASKS.map((each) => (each.id === 11 ? { ...each, revision: 2, options: ["Redirect", "Show archive", "Ask the studio"] } : each))));
      await page.findByText(/The question changed: revision 2/);
      await pressKey("1");
      await expect(posts(server)).toEqual([]);
    });
    await step("revision 3 lets a command run, and the ask leaves for the Desk", async () => {
      server.cache.setQueryData(keyOf("asks"), listing(ASKS.map((each) => (each.id === 11 ? { ...each, revision: 3, command: { argv: ["./archive"], runs: ["Show archive"] } } : each))));
      await page.findByText(/Needs reading now/);
      await expect(page.getByRole("link", { name: "Open it" })).toHaveAttribute("href", "/?card=ask%3A11");
    });
  },
};

/** Offline: the app's line says so and since when, only the ask in focus says to reconnect, and a press sends and holds nothing. */
export const Offline = {
  globals: { viewport: { value: "phone" } },
  beforeEach: () => () => session.set({ ...session.get(), failed: null }),
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Keep old collection links?" });
    session.set({ ...session.get(), failed: "the server did not answer" });
    await page.findByText(/^Reconnecting: the server did not answer\. Last update/);
    await waitFor(() => expect(page.getAllByText("Reconnect to answer.").filter((note) => note.checkVisibility()).length).toBe(1));
    await expect(canvasElement.querySelector('.qask[aria-current="true"] .qopts > .note')).toBeVisible();
    const redirect = page.getByRole("button", { name: /^Redirect/ });
    await expect(redirect).toHaveAttribute("aria-disabled", "true");
    await later(650);
    await tap(redirect);
    await later(300);
    await expect(posts(server)).toEqual([]);
    await expect(strips(canvasElement)).toEqual([]);
  },
};

/** On a phone a second tap at the same point, right after the answered row turned into its strip and the asks slid up, answers nothing. */
export const DoubleTapAnswersOnce = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    const option = await page.findByRole("button", { name: /^Show archive/ });
    await later(650);
    const point = middle(option);
    await tap(point);
    await waitFor(() => expect(strips(canvasElement)).toEqual(["11"]));
    // The rows moved: another ask's option now lies under the finger.
    const under = canvasElement.ownerDocument.elementFromPoint(point.x, point.y);
    await expect(under?.closest("[data-answer]")).toBeTruthy();
    await expect(under.closest(".qask")?.dataset.id).toBe("12");
    await tap(point);
    await later(300);
    await expect(posts(server).map((request) => request.path)).toEqual(["/api/asks/11/answer"]);
  },
};

/** No row moves on its own: a press aimed before a strip ends and another device answers lands on the same option after. */
export const PressLandsWhereAimed = {
  globals: { viewport: { value: "wide" } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Keep old collection links?" });
    await later(650);
    await pressKey("1");
    await waitFor(() => expect(strips(canvasElement)).toEqual(["11"]));
    // The answer moved the rows: taps wait 600 ms, as after any move.
    await later(650);
    const aimed = () => canvasElement.querySelector('.qask[data-id="13"] [data-answer="1"]');
    await waitFor(() => expect(aimed()).toBeTruthy());
    const before = aimed().getBoundingClientRect();
    await step("the strip ends and another device answers the second ask", async () => {
      server.cache.setQueryData(keyOf("asks"), listing(ASKS.map((each) => (each.id === 11 ? { ...each, state: "answered", answer: "Redirect", answered_by: "serve" } : each.id === 12 ? { ...each, state: "answered", answer: "Every minute", answered_by: "serve" } : each))));
      await page.findByText(/Redirect\. Sent\./);
      await page.findByText(/Answered elsewhere/);
    });
    await step("the option aimed at has not moved, and the press lands on it", async () => {
      const after = aimed().getBoundingClientRect();
      await expect([after.top, after.left]).toEqual([before.top, before.left]);
      const hit = canvasElement.ownerDocument.elementFromPoint(before.left + before.width / 2, before.top + before.height / 2);
      await expect(hit?.closest("[data-answer]")).toBe(aimed());
      await tap(hit.closest("[data-answer]"));
      await waitFor(() => expect(posts(server).at(-1)?.path).toBe("/api/asks/13/answer"));
      await expect(posts(server).at(-1).body).toEqual(expect.objectContaining({ option: "No limit" }));
    });
    await step("the person's next move gives the room back", async () => {
      const room = canvasElement.querySelector('[data-settled="12"]').parentElement;
      await waitFor(() => expect(room.style.minHeight).toBe(""));
    });
  },
};

/** On a phone the answered row turns into its strip at once, and its Undo shows no Z, as the options show no digits. */
export const PhoneUndoHasNoKey = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    const option = await page.findByRole("button", { name: /^Redirect/ });
    await later(650);
    await tap(option);
    await waitFor(() => expect(strips(canvasElement)).toEqual(["11"]));
    const key = canvasElement.querySelector(".qrun .sent .btn kbd");
    if (key) await expect(key).not.toBeVisible();
    // The person's own answer turns the row into its strip at once: it keeps no room.
    await waitFor(() => expect(canvasElement.querySelector('[data-settled="11"]').parentElement.style.minHeight).toBe(""));
  },
};

/** A late answer shows Sending on its option; a failed one says why, with the way back to its ask on the Desk. */
export const LateAndFailedReply = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: { ...replies, "POST /api/asks/11/answer": late(heldReply(QUICK[0])), "POST /api/asks/12/answer": fail(500, { error: "the state is locked" }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Keep old collection links?" });
    await step("a late reply shows Sending on its option, then the strip", async () => {
      await later(650);
      await pressKey("1");
      await waitFor(() => expect(canvasElement.querySelector('.qask[data-id="11"] .opt[aria-busy="true"]')).toBeTruthy());
      server.release();
      await waitFor(() => expect(strips(canvasElement)).toEqual(["11"]));
    });
    await step("a failed answer keeps its ask, says why and links back to it", async () => {
      await later(650);
      await pressKey("1");
      await page.findByText(/the state is locked/);
      await expect(page.getByRole("link", { name: "Back to it on the Desk" })).toHaveAttribute("href", "/?card=ask%3A12");
    });
  },
};

const THIRTY = Array.from({ length: 30 }, (_, at) => ask(100 + at, 400 + at, { question: `Keep option ${at + 1} of the export?`, options: ["Keep", "Drop"], recommendation: "Keep", rationale: "I'd keep it. Nobody asked to drop it." }));

/** Thirty in a row: J walks them, each in view, and the count follows. */
export const ThirtyInARow = {
  globals: { viewport: { value: "wide" } },
  parameters: { seed: seeded(THIRTY), server: Object.fromEntries(THIRTY.map((one) => [`POST /api/asks/${one.id}/answer`, heldReply(one)])) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await page.findByText("30 left");
    for (let step = 0; step < 29; step += 1) await pressKey("j");
    await waitFor(() => expect(current(canvasElement)).toBe("129"));
    const row = canvasElement.querySelector('.qask[data-id="129"]').getBoundingClientRect();
    const scroll = canvasElement.querySelector(".qrun > .scroll").getBoundingClientRect();
    await expect(row.top >= scroll.top && row.bottom <= scroll.bottom + 1).toBe(true);
    await pressKey("j");
    await waitFor(() => expect(current(canvasElement)).toBe("100"));
  },
};

/** The daemon refuses to hold an answer, as for a gate: the ask leaves the run for the Desk, and nothing arms here. */
export const HoldRefused = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: { ...replies, "POST /api/asks/11/answer": fail(422, { error: "ask 11 lets a gate's results through: answer it without hold_ms" }) } },
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: "Keep old collection links?" });
    await later(650);
    await pressKey("1");
    await page.findByText(/Needs reading now/);
    await expect(page.getByRole("link", { name: "Open it" })).toHaveAttribute("href", "/?card=ask%3A11");
    await waitFor(() => expect(current(canvasElement)).toBe("12"));
    await expect(posts(server).length).toBe(1);
  },
};

/** The Desk's list opens Quick run from its head, with the three asks it takes; a held answer leaves both counts at once. */
export const DeskShowsTheDoor = {
  globals: { viewport: { value: "wide" } },
  args: { href: "/?list=all" },
  parameters: { seed: seeded([...QUICK, ...OTHERS, { ...ask(17, 312, { question: "Ship the gift note?", options: ["Ship", "Hold"], recommendation: "Ship" }), pending: { call: "c9", answer: "Ship", by: "serve", due: new Date(Date.now() + 5000).toISOString() } }]) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    const door = await page.findByRole("link", { name: /Quick run/ });
    await expect(door).toHaveAttribute("href", "/?view=run");
    await expect(door.textContent).toMatch(/3$/);
    await expect(canvasElement.querySelector(".desklist .lhead h1 .num, .lhero > .num").textContent).toBe("7");
  },
};
export const DeskShowsTheDoorOnAPhone = { ...DeskShowsTheDoor, globals: { viewport: { value: "phone" } } };

/** With no ask Quick run would take, the Desk shows no door. */
export const NoDoor = {
  globals: { viewport: { value: "wide" } },
  args: { href: "/?list=all" },
  parameters: { seed: seeded(OTHERS) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await page.findByRole("heading", { name: /Your turn/ });
    await expect(page.queryByRole("link", { name: /Quick run/ })).toBeNull();
  },
};
