import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import fixture from "../fixtures/report.json";
import { Framed } from "../.storybook/framed.jsx";
import { holdTimers, later, pressKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { draftsKey } from "../reportdrafts.js";
import { followLink, history as address } from "../router.js";
import { session } from "../session.js";
import { Reports, reportsKey } from "./Reports.jsx";

// Comment mode on today's report, task 21, beside the shelf: drafts on rows, kept on this device,
// and sent together through `POST /api/reports/comments`.
const today = () => {
  const at = new Date();
  return `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
};
const READ = () => ({ ...structuredClone(fixture), report: { ...structuredClone(fixture.report), task: 21, date: today(), writer: { abbot: { id: "lark", name: "Lark" }, trigger: "morning", source: "schedule", workflow: "report" } } });
// The read after a send: the two threads it started, each with Lark's reply.
const REPLIED = () => {
  const read = READ();
  const reply = (id, on, text) => ({ id, author: "person", created: new Date().toISOString(), text: on, resolved: false, replies: [{ id: id + 100, author: "agent", created: new Date().toISOString(), text }] });
  read.report.revision = 4;
  read.report.sections[2].rows[1].comments = [reply(50, THREE[0].text, "It is: I linked the two.")];
  read.report.comments = [{ ...reply(51, THREE[1].text, "Added to Friday's notes."), anchor: { kind: "row", section: "reading", index: 0 }, quote: BARE.quote, part: "here" }];
  return read;
};
const SHELF = [{ task: 21, date: today(), put: new Date().toISOString(), greeting: "Good morning", headline: "Search caching waits on your pick", runner: null, key: null }];
const routes = (extra = {}) => ({
  "GET /api/reports": { reports: SHELF },
  "GET /api/reports/21": READ(),
  "GET /api/tasks": { tasks: [{ id: 21, key: "schedule:morning", state: "running" }], older: 0 },
  ...extra,
});
const stored = (ids, revision = 4) => ({ ok: `comments ${ids.join(", ")} on task 21's report at revision ${revision}` });

const ROW = { id: '["sentry","eng-2413"]', quote: "ENG-2413 Private fonts show in font queries" };
const BARE = { id: '["reading",0]', quote: "OpenTelemetry GenAI semantic conventions: agent spans" };
const THREE = [
  { row: ROW.id, quote: ROW.quote, text: "Is this the same bug as last week's? Link them if so." },
  { row: BARE.id, quote: BARE.quote, text: "Worth a summary in Friday's notes." },
  { row: '["sentry","eng-1"]', quote: "ENG-1 Card declined loop", text: "Did the fix land? Buyers still write about it." },
];
const keepDrafts = (drafts) => () => localStorage.setItem(draftsKey("21"), JSON.stringify(drafts));

const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const stop = address.subscribe(() => setAt(`${address.location.pathname}${address.location.search}`));
    const key = (event) => {
      if (event.target.closest?.("input, textarea") || event.ctrlKey || event.metaKey) return;
      if (reportsKey(event)) event.preventDefault();
    };
    document.addEventListener("click", followLink);
    document.addEventListener("keydown", key);
    return () => {
      stop();
      document.removeEventListener("click", followLink);
      document.removeEventListener("keydown", key);
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><Reports /></Framed>;
};

export default {
  title: "Reports/Comment mode",
  render: ({ href }) => <Following href={href} />,
  args: { href: "/reports/21" },
  parameters: { layout: "fullscreen" },
  globals: { viewport: { value: "wide" } },
};

const drawn = (canvasElement) => waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
const part = (canvasElement, quote) => canvasElement.querySelector(`.rpart[aria-label^="Comment on row: ${quote}"]`);
// A tap lands where the row is on screen, so the row scrolls into view first, as a person's would.
const tapIn = async (element) => {
  element.scrollIntoView({ block: "center" });
  await tap(element);
};
const tapPart = (canvasElement, quote) => tapIn(part(canvasElement, quote));
const posted = (server) => server.sent.filter((request) => request.method === "POST" && request.path === "/api/reports/comments");

/** The mode with no draft: C turns it on, the band names Lark, each row with or without an id is a button, and a block section's rows are not. */
export const NoDraft = {
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await waitFor(() => expect(canvasElement.querySelector(".rband")?.textContent).toContain("Your drafts go to Lark together, and wake it once."));
    await expect(canvasElement.querySelector(".rcmt").getAttribute("aria-pressed")).toBe("true");
    await expect(canvasElement.querySelector(".rdock").textContent).toContain("No draft yet");
    await expect(part(canvasElement, BARE.quote)).not.toBeNull();
    await expect(part(canvasElement, "Open PRs")).toBeNull();
    await expect(canvasElement.querySelector(".rside").textContent).toContain("None yet");
    // J walks the rows; the shelf keeps its report.
    await pressKey("j");
    await pressKey("j");
    await expect(document.activeElement.getAttribute("aria-label")).toMatch(/^Comment on row: GPUI/);
    await expect(location.pathname).toBe("/reports/21");
    await pressKey("c");
    await waitFor(() => expect(canvasElement.querySelector(".rband")).toBeNull());
  },
};

/** One draft: a tap on a row opens its box with its quote, Ctrl Enter saves it, and its pin and card show. */
export const OneDraft = {
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await tap(canvasElement.querySelector(".rcmt"));
    await waitFor(() => expect(part(canvasElement, ROW.quote)).not.toBeNull());
    await tapPart(canvasElement, ROW.quote);
    const box = await within(canvasElement).findByRole("textbox", { name: `Your comment on ${ROW.quote}` });
    await expect(canvasElement.querySelector(".rquote").textContent).toBe(ROW.quote);
    await userEvent.type(box, "Is this the same bug as last week's?");
    await pressKey("Control+Enter");
    await waitFor(() => expect(canvasElement.querySelector(".rpin")?.textContent).toBe("1"));
    await expect(canvasElement.querySelector(".rdraft").textContent).toContain("Draft 1");
    await expect(document.activeElement).toBe(part(canvasElement, ROW.quote));
    await expect(JSON.parse(localStorage.getItem(draftsKey("21")))).toHaveLength(1);
    await expect(canvasElement.querySelector(".rdock").textContent).toContain("1 draft for Lark");
  },
};

/** Three drafts: the side list at 1280 px with the keys, one draft on a row the report no longer shows, listed once. */
export const SeveralDrafts = {
  beforeEach: keepDrafts(THREE),
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await waitFor(() => expect(canvasElement.querySelectorAll(".rside .rdlist li")).toHaveLength(3));
    await expect(canvasElement.querySelector(".rside .rdlist li.gone").textContent).toContain("(gone)");
    await expect(canvasElement.querySelector(".rcount").textContent).toBe("3");
    // On a wide screen the gone draft shows in the side list, and the note above keeps only its words.
    await expect(getComputedStyle(canvasElement.querySelector(".rgone")).display).toBe("none");
  },
};

/** A draft whose row is gone, at 390 px: the note says it goes on the report with its quote, with its card. */
export const GoneRowOnAPhone = {
  globals: { viewport: { value: "phone" } },
  beforeEach: keepDrafts(THREE.slice(2)),
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".rnote.warn")?.textContent).toContain("it goes as a comment on the report with its quote"));
    await expect(canvasElement.querySelector(".rgone .rdraft").textContent).toContain("(no longer in the report)");
  },
};

/** Drafts kept from a closed tab: nothing was sent, and the note opens the mode. */
export const KeptFromLastVisit = {
  beforeEach: keepDrafts(THREE.slice(0, 2)),
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    const note = await within(canvasElement).findByText(/2 drafts from your last visit are kept on this device\. Nothing was sent\./);
    await tap(within(note.closest(".rnote")).getByRole("button", { name: "Open comment mode" }));
    await waitFor(() => expect(canvasElement.querySelector(".rband")).not.toBeNull());
  },
};

/** Send waits 5 s with Undo: Z brings the drafts back, and the send goes once, with a call id, after the hold. */
export const HeldWithUndo = {
  beforeEach: [keepDrafts(THREE.slice(0, 2)), holdTimers],
  parameters: { server: routes({ "POST /api/reports/comments": stored([50, 51]), "GET /api/reports/21": [READ(), REPLIED()] }) },
  play: async ({ canvasElement, server }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tap(await within(canvasElement).findByRole("button", { name: "Send 2" }));
    await waitFor(() => expect(canvasElement.querySelector(".rdock.held")?.textContent).toContain("Sending 2 comments to Lark in 5 s."));
    await pressKey("z");
    await waitFor(() => expect(canvasElement.querySelector(".rband")).not.toBeNull());
    await expect(posted(server)).toHaveLength(0);
    await tap(within(canvasElement).getByRole("button", { name: "Send 2" }));
    await later(5000);
    await waitFor(() => expect(posted(server)).toHaveLength(1));
    const [sent] = posted(server);
    await expect(sent.body).toMatchObject({ report: "21", revision: 3, comments: [{ row: "eng-2413" }, { anchor: { kind: "row", section: "reading", index: 0 } }] });
    await expect(sent.body.call).toMatch(/^[0-9a-f-]{36}$/);
    await waitFor(() => expect(canvasElement.querySelector(".rlive")?.textContent).toContain("Lark replied to your 2 comments"));
    await expect(localStorage.getItem(draftsKey("21"))).toBeNull();
    await tap(within(canvasElement).getByRole("button", { name: "Next reply" }));
    await waitFor(() => expect(document.activeElement.closest("[data-thread]")?.dataset.thread).toBe("50"));
  },
};

/** The hold as it waits: the drafts show as sending, with Undo and Z. */
export const Holding = {
  beforeEach: [keepDrafts(THREE.slice(0, 2)), holdTimers],
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tap(await within(canvasElement).findByRole("button", { name: "Send 2" }));
    await waitFor(() => expect(canvasElement.querySelector(".rdock.held button")?.getAttribute("aria-keyshortcuts")).toBe("Z"));
    await expect(canvasElement.querySelector(".rdraft .rwho b").textContent).toBe("Sending");
  },
};

/** While a send is in flight the bar says so; Lark reads the comments, and each new thread waits for its reply. */
export const Working = {
  beforeEach: [keepDrafts(THREE.slice(0, 1)), holdTimers],
  parameters: { server: routes({ "POST /api/reports/comments": late(stored([50])), "GET /api/reports/21": [READ(), (() => {
    const read = READ();
    read.report.sections[2].rows[1].comments = [{ id: 50, author: "person", created: new Date().toISOString(), text: THREE[0].text, resolved: false, replies: [] }];
    return read;
  })()] }) },
  play: async ({ canvasElement, server }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tap(await within(canvasElement).findByRole("button", { name: "Send 1" }));
    await later(5000);
    await waitFor(() => expect(canvasElement.querySelector(".rdock.held")?.textContent).toBe("Sending 1 comment…"));
    server.release();
    await waitFor(() => expect(canvasElement.querySelector(".rlive")?.textContent).toContain("Lark is reading your 1 comment."));
    await waitFor(() => expect(canvasElement.querySelector(".rwait")?.textContent).toBe("Lark is working on it"));
  },
};

/** A refused send: every draft stays, and the one the daemon names says why. */
export const Refused = {
  beforeEach: [keepDrafts(THREE.slice(0, 2)), holdTimers],
  parameters: { server: routes({ "POST /api/reports/comments": fail(422, { error: "comment 2: the report has no row 0 in section reading", comment: 2 }) }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tap(await within(canvasElement).findByRole("button", { name: "Send 2" }));
    await later(5000);
    await waitFor(() => expect(within(canvasElement).getByRole("alert").textContent).toContain("Not sent. Your 2 drafts are kept"));
    await expect(canvasElement.querySelectorAll(".rdraft")).toHaveLength(2);
    await expect(canvasElement.querySelector(".rdraft .warnline").closest(".rrow").querySelector(".rpart").getAttribute("aria-label")).toMatch(/^Comment on row: OpenTelemetry/);
    await expect(canvasElement.querySelector(".rdraft .warnline").textContent).toBe("the report has no row 0 in section reading");
    await expect(JSON.parse(localStorage.getItem(draftsKey("21")))).toHaveLength(2);
  },
};

/** The report changed while the person wrote: the drafts stay, and the page says so. */
export const Stale = {
  beforeEach: [keepDrafts(THREE.slice(0, 2)), holdTimers],
  parameters: { server: routes({ "POST /api/reports/comments": fail(409, { error: "task 21's report is at revision 4, not 3" }) }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tap(await within(canvasElement).findByRole("button", { name: "Send 2" }));
    await later(5000);
    await waitFor(() => expect(within(canvasElement).getByRole("alert").textContent).toContain("The report changed while you wrote. Read what changed, then send again."));
    await expect(canvasElement.querySelector(".rband")).not.toBeNull();
  },
};

/** A dropped connection: Send again reuses the call id, so what the first try stored is stored once. */
export const DroppedThenSentAgain = {
  beforeEach: [keepDrafts(THREE.slice(0, 1)), holdTimers],
  parameters: { server: routes({ "POST /api/reports/comments": [fail(0), stored([50])] }) },
  play: async ({ canvasElement, server }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tap(await within(canvasElement).findByRole("button", { name: "Send 1" }));
    await later(5000);
    await waitFor(() => expect(within(canvasElement).getByRole("alert").textContent).toContain("Send again: what it stored, it stores once."));
    await tap(within(canvasElement).getByRole("button", { name: "Send 1" }));
    await later(5000);
    await waitFor(() => expect(posted(server)).toHaveLength(2));
    await expect(posted(server)[1].body.call).toBe(posted(server)[0].body.call);
    await waitFor(() => expect(localStorage.getItem(draftsKey("21"))).toBeNull());
  },
};

/** 22 drafts go in two sends the person sees as one; when the second fails, the first 20 are sent and 2 stay. */
export const LaterPartFailed = {
  beforeEach: [keepDrafts(Array.from({ length: 22 }, (_, at) => ({ row: `["moved",${at}]`, quote: `Row ${at}`, text: `Note ${at}` }))), holdTimers],
  parameters: { server: routes({ "POST /api/reports/comments": [stored(Array.from({ length: 20 }, (_, at) => at + 60), 4), fail(500, { error: "the daemon is restarting" })] }) },
  play: async ({ canvasElement, server }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tap(await within(canvasElement).findByRole("button", { name: "Send 22" }));
    await later(5000);
    await waitFor(() => expect(within(canvasElement).getByRole("alert").textContent).toContain("20 of 22 sent. The other 2 are kept as drafts."));
    await expect(posted(server).map((request) => [request.body.comments.length, request.body.revision])).toEqual([[20, 3], [2, 4]]);
    await expect(JSON.parse(localStorage.getItem(draftsKey("21")))).toHaveLength(2);
  },
};

/** Offline in the mode: Send is off, and the drafts stay on this device. */
export const Offline = {
  beforeEach: keepDrafts(THREE.slice(0, 2)),
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    session.set({ ...session.get(), failed: "the connection dropped" });
    await pressKey("c");
    await waitFor(() => expect(canvasElement.querySelector(".rdock").textContent).toContain("Offline. Reconnect to send."));
    await expect(within(canvasElement).getByRole("button", { name: "Send 2" }).getAttribute("aria-disabled")).toBe("true");
    await expect(canvasElement.querySelector(".rband").textContent).toContain("You are offline: drafts stay on this device.");
  },
};

/** A task that ended: comments are closed before anyone types, and the report stays readable. */
export const Closed = {
  parameters: { server: routes({ "GET /api/tasks": { tasks: [{ id: 21, key: "schedule:morning", state: "done" }], older: 0 } }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".rclosed")?.textContent).toBe("Comments closed"));
    await pressKey("c");
    await expect(canvasElement.querySelector(".rband")).toBeNull();
  },
};

/** Leaving with 3 drafts: the sheet lists them, Keep keeps them, and Discard takes a second tap. */
export const LeaveSheet = {
  beforeEach: keepDrafts(THREE),
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tap(await within(canvasElement).findByRole("button", { name: "Done" }));
    const sheet = await within(document.body).findByRole("dialog", { name: "You have 3 drafts" });
    await expect(sheet.querySelectorAll(".rleft li")).toHaveLength(3);
    await tap(within(sheet).getByRole("button", { name: /^Discard 3 drafts/ }));
    await waitFor(() => expect(within(sheet).getByRole("button", { name: /^Tap again to discard 3 drafts/ })).not.toBeNull());
    await tap(within(sheet).getByRole("button", { name: /^Keep as drafts/ }));
    await waitFor(() => expect(document.querySelector("dialog[open]")).toBeNull());
    await expect(JSON.parse(localStorage.getItem(draftsKey("21")))).toHaveLength(3);
    await expect(within(canvasElement).getByText(/^3 drafts kept on this device\. Nothing was sent\./)).not.toBeNull();
  },
};

/** On a phone the drafts bar opens the drafts in a sheet. */
export const DraftsOnAPhone = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/reports/21" },
  beforeEach: keepDrafts(THREE.slice(0, 2)),
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await tap(canvasElement.querySelector(".rcmt"));
    await tap(await within(canvasElement).findByRole("button", { name: "Drafts" }));
    const sheet = await within(document.body).findByRole("dialog", { name: "Your drafts, 2" });
    await tap(within(sheet).getAllByRole("button", { name: "Show" })[0]);
    await waitFor(() => expect(document.activeElement).toBe(part(canvasElement, ROW.quote)));
  },
};

/** At 768 px the mode keeps the drafts under their rows, with no side list. */
export const Tablet = {
  globals: { viewport: { value: "tablet" } },
  beforeEach: keepDrafts(THREE.slice(0, 2)),
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await waitFor(() => expect(canvasElement.querySelector(".rband")).not.toBeNull());
    await expect(getComputedStyle(canvasElement.querySelector(".rside")).display).toBe("none");
  },
};

/** A pick held as the mode opens keeps its Undo; the other picks wait, and a tap on one opens its row's draft. */
export const PickHeld = {
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await tapIn(canvasElement.querySelector('.rpick[aria-label="Pick for ENG-2413"] button'));
    await waitFor(() => expect(canvasElement.querySelector(".rpending")).not.toBeNull());
    await pressKey("c");
    await waitFor(() => expect(canvasElement.querySelector(".rpending button")?.textContent).toBe("Undo"));
    await expect(canvasElement.querySelector(".rpaused").textContent).toBe("Leave comment mode to pick.");
    await tapIn(canvasElement.querySelector(".rpaused").closest(".rrow").querySelector(".rpick button"));
    await waitFor(() => expect(canvasElement.querySelector(".rbox")).not.toBeNull());
  },
};

/** A reply in a thread goes at once, in the mode too, and its box says so. */
export const ReplyGoesAtOnce = {
  parameters: { server: routes({ "GET /api/reports/21": REPLIED() }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tapIn(canvasElement.querySelector(".rthreads summary"));
    await tapIn(within(canvasElement.querySelector("details[open]")).getByRole("button", { name: "Reply" }));
    await waitFor(() => expect(canvasElement.querySelector(".rcompose .rhint")?.textContent).toBe("Goes to Lark now, on its own."));
  },
};
