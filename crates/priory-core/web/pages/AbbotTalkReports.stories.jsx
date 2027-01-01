import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import fixture from "../fixtures/report.json";
import { Framed, seedAvatar } from "../.storybook/framed.jsx";
import { pressKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { chat } from "../chat.js";
import { keyOf } from "../queries.js";
import { history as address, followLink, hrefOf } from "../router.js";
import { abbot } from "../reads/abbots.js";
import { journalEntries } from "../reads/journals.js";
import { AVATAR_SVG, CHIEF, RAIL } from "./abbot-fixtures.js";
import { Abbot } from "./Abbot.jsx";
import { Reports, reportsKey } from "./Reports.jsx";

// A report in its abbot's talk, and the talk beside a report. The nightly wake, task 16, wrote
// report 23; the disk wake wrote none; report 19 was written by hand, so no wake names it.
const AVATAR = RAIL[0].avatar;
const page = (entries) => ({ pages: [{ entries, next: null }], pageParams: [null] });
const todayAt = (time) => {
  const [hours, minutes] = time.split(":").map(Number);
  const at = new Date();
  at.setHours(hours, minutes, 0, 0);
  return at.toISOString();
};
const WAKES = [
  { id: 17, key: "cloudwatch:disk-91", at: todayAt("07:30"), state: "done", trigger: "disk", source: "cloudwatch", what: "Disk 91% on the log volume", verdict: "act", report: null, cost: 0.09 },
  { id: 16, key: "schedule:nightly", at: todayAt("06:00"), state: "done", trigger: "nightly", source: "schedule", what: "Nightly checks", verdict: "act", report: 23, cost: 0.21 },
];
const SAID = [
  { id: "j12", kind: "said", body: "The disk alert was the log volume. I cleared last week's logs.", task: "cloudwatch:disk-91", task_id: 17, runner: null, count: 1, written: todayAt("07:34") },
  { id: "j11", kind: "said", body: "The nightly report is up. Two picks want you before the shop opens.", task: "schedule:nightly", task_id: 16, runner: null, count: 1, written: todayAt("06:04") },
];
const PANEL = { ...CHIEF, needs: [], wakes: WAKES, state: "asleep", avatar: AVATAR };
const HEADLINE = "A calm night for orders, a loud one for the old checkout page";
const LISTED = [
  { task: 23, date: todayAt("06:00").slice(0, 10), put: todayAt("06:03"), greeting: "Good morning", headline: HEADLINE, line: "41 orders, $2,318. 14 card errors, all on the old checkout page.", picks: { open: 2, total: 3 }, runner: null, key: null, writer: { abbot: { id: "bonjour", name: "Chief" } } },
  { task: 19, date: todayAt("06:00").slice(0, 10), put: todayAt("05:00"), greeting: "Good morning", headline: "Written by hand", line: null, picks: { open: 0, total: 0 }, runner: null, key: null, writer: { abbot: { id: "bonjour", name: "Chief" } } },
];
const REPORT = { ...structuredClone(fixture), report: { ...structuredClone(fixture.report), task: 23, headline: HEADLINE, writer: { abbot: { id: "bonjour", name: "Chief" } } } };

const seeded = (cache) => {
  cache.setQueryData(abbot("bonjour").queryKey, PANEL);
  cache.setQueryData(journalEntries("abbot-bonjour", "said").queryKey, page(SAID));
  cache.setQueryData(journalEntries("abbot-bonjour", "heard").queryKey, page([]));
  cache.setQueryData(keyOf("asks"), { asks: [], bands: [], older: { answered: 0, withdrawn: 0 } });
  chat.set({ drafts: new Map(), sent: new Map([["bonjour", []]]) });
  seedAvatar(cache, AVATAR, AVATAR_SVG);
};
const routes = (extra = {}) => ({
  "GET /api/reports?abbot=bonjour": { reports: LISTED },
  "GET /api/reports": { reports: LISTED },
  "GET /api/reports/23": REPORT,
  "GET /api/tasks": { tasks: [], older: 0 },
  ...extra,
});

// The page following the router, its links and the report keys, as main.jsx and the shortcuts do.
const Followed = ({ href, place }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const stop = address.subscribe(() => setAt(hrefOf(address.location)));
    const key = (event) => {
      if (event.target.closest?.("input, textarea")) return;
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
  return <Framed href={at} abbots={RAIL.slice(0, 1)}>{place === "reports" && at.startsWith("/reports") ? <Reports /> : <Abbot />}</Framed>;
};

export default {
  title: "Abbot/Talk and reports",
  component: Abbot,
  render: ({ href, place }) => <Followed href={href} place={place} />,
  args: { href: "/abbots/bonjour#talk" },
  parameters: { layout: "fullscreen", seed: seeded },
};

const WIDE = { viewport: { value: "wide" } };
const PHONE = { viewport: { value: "phone" } };

// The card sits under the note of the wake that wrote it, before the next wake's note, and opens the report here.
const cardOpens = async (canvasElement, step) => {
  const view = within(canvasElement);
  await step("one card, for the report a wake wrote, under that wake's note", async () => {
    const card = await view.findByRole("article", { name: HEADLINE });
    await expect(canvasElement.querySelectorAll(".acard")).toHaveLength(1);
    const thread = [...canvasElement.querySelectorAll(".th > li")].map((entry) => entry.id);
    await expect(thread).toEqual(["m-j11", "m-report-23", "m-j12"]);
    await expect(within(card).getByText("2 picks open")).toBeVisible();
  });
  await step("Open report opens it on the abbot's page", async () => {
    await tap(view.getByRole("link", { name: "Open report" }));
    await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour?report=23"));
    await waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
  });
};

/** Talk at 1280 px: the card of the nightly report under its wake's note. */
export const ReportCardInTheTalk = { globals: WIDE, parameters: { server: routes() }, play: ({ canvasElement, step }) => cardOpens(canvasElement, step) };

/** Talk on a phone: the same card, and Open report takes the screen. */
export const ReportCardOnAPhone = { globals: PHONE, parameters: { server: routes() }, play: ({ canvasElement, step }) => cardOpens(canvasElement, step) };

/** The talk with its card, at any size, with nothing pressed. */
export const TalkWithAReportCard = { parameters: { server: routes() } };

/** A report open beside its talk at 1280 px, with nothing pressed. */
export const ReportBesideItsTalk = { args: { href: "/abbots/bonjour?report=23" }, globals: WIDE, parameters: { server: routes() } };

/** The talk a phone reached from a report, under the strip that leads back to it. */
export const TalkFromAReport = { args: { href: "/abbots/bonjour?reading=23#talk" }, globals: PHONE, parameters: { server: routes() } };

/** The reports list still reads: the talk shows its notes, then the card once the list lands. */
export const ReportCardLate = {
  globals: WIDE,
  parameters: { server: routes({ "GET /api/reports?abbot=bonjour": late({ reports: LISTED }) }) },
  play: async ({ canvasElement, server }) => {
    await within(canvasElement).findByText(/The nightly report is up/);
    await expect(canvasElement.querySelector(".acard")).toBeNull();
    server.release();
    await within(canvasElement).findByRole("article", { name: HEADLINE });
  },
};

/** The reports list failed: the talk looks as it did before cards, and says nothing of the failure. */
export const ReportCardFailed = {
  globals: WIDE,
  parameters: { server: routes({ "GET /api/reports?abbot=bonjour": fail(500, { error: "the daemon is restarting" }) }) },
  play: async ({ canvasElement }) => {
    await within(canvasElement).findByText(/The nightly report is up/);
    await expect(canvasElement.querySelector(".acard")).toBeNull();
  },
};

const sendsBeside = (reply) => ({
  args: { href: "/abbots/bonjour?report=23" },
  globals: WIDE,
  parameters: { server: routes({ "POST /api/abbots/bonjour/say": reply }) },
});

// Beside the report: the talk in the side column, one message box under the report, and no Ask.
const besideAndSends = async (canvasElement, server, step) => {
  const view = within(canvasElement);
  await step("the report fills the main column and the talk sits beside it", async () => {
    await waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
    const side = view.getByRole("complementary", { name: "Talk with Chief" });
    await expect(within(side).getByText(/The nightly report is up/)).toBeVisible();
    await expect(view.queryByRole("link", { name: "Ask Chief" })).toBeNull();
    await expect(canvasElement.querySelectorAll("textarea#abbot-say")).toHaveLength(1);
  });
  await step("A puts the focus in the one message box, and a message goes to the abbot, not to the report", async () => {
    document.activeElement?.blur();
    await pressKey("a");
    const box = view.getByRole("textbox", { name: "Message Chief" });
    await waitFor(() => expect(box).toHaveFocus());
    await expect(box).toHaveValue("");
    await userEvent.type(box, "Leave refunds out of the overnight numbers.");
    await tap(view.getByRole("button", { name: /^Send/ }));
    await waitFor(() => expect(server.sent.some((request) => request.method === "POST" && request.path === "/api/abbots/bonjour/say")).toBe(true));
    await expect(server.sent.some((request) => request.path.startsWith("/api/reports/comments"))).toBe(false);
  });
};

/** 1280 px with a report open: the talk beside it, and a message that the server takes late. */
export const ReportBesideTheTalk = {
  ...sendsBeside(late({ ok: "heard" })),
  play: async ({ canvasElement, server, step }) => {
    await besideAndSends(canvasElement, server, step);
    await within(canvasElement).findByText("Sending");
    server.release();
  },
};

/** 1280 px with a report open: the server refuses the message, and the talk beside says so with Retry. */
export const ReportBesideTheTalkSendFails = {
  ...sendsBeside(fail(500, { error: "the daemon is restarting" })),
  play: async ({ canvasElement, server, step }) => {
    await besideAndSends(canvasElement, server, step);
    const side = within(within(canvasElement).getByRole("complementary", { name: "Talk with Chief" }));
    await side.findByRole("button", { name: "Retry" });
  },
};

/** 1280 px in comment mode beside the talk: C in the message box types a c, and Ctrl Enter there sends a message, never the drafts. */
export const CommentModeBesideTheTalk = {
  args: { href: "/abbots/bonjour?report=23" },
  globals: WIDE,
  parameters: { server: routes({ "POST /api/abbots/bonjour/say": { ok: "heard" } }) },
  play: async ({ canvasElement, server }) => {
    const view = within(canvasElement);
    await tap(await view.findByRole("button", { name: "Comment" }));
    await waitFor(() => expect(view.getByRole("region", { name: "Comment mode" })).not.toBeNull());
    const box = view.getByRole("textbox", { name: "Message Chief" });
    await userEvent.type(box, "c");
    await expect(box).toHaveValue("c");
    await expect(view.getByRole("button", { name: /Commenting/ })).toBeVisible();
    await userEvent.keyboard("{Control>}{Enter}{/Control}");
    await waitFor(() => expect(server.sent.filter((request) => request.path === "/api/abbots/bonjour/say").map((request) => request.body.text)).toEqual(["c"]));
    await expect(server.sent.some((request) => request.path.startsWith("/api/reports/comments"))).toBe(false);
    await expect(view.getByRole("button", { name: /Commenting/ })).toBeVisible();
  },
};

/** A phone with a report open: Ask Chief goes to the talk, whose strip leads back to the report. */
export const AskFromTheReportOnAPhone = {
  args: { href: "/abbots/bonjour?report=23" },
  globals: PHONE,
  parameters: { server: routes() },
  play: async ({ canvasElement, step }) => {
    const view = within(canvasElement);
    await step("Ask Chief in the report's bar opens the talk", async () => {
      await tap(await view.findByRole("link", { name: "Ask Chief" }));
      await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour?reading=23#talk"));
    });
    await step("a strip names the report and leads back to it", async () => {
      const strip = await view.findByRole("note");
      await within(strip).findByText(HEADLINE);
      await expect(view.getByRole("textbox", { name: "Message Chief" })).toBeVisible();
      await tap(within(strip).getByRole("link", { name: "Back to the report" }));
      await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour?report=23"));
      await waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
    });
  },
};

/** A phone in comment mode: a draft, saved or still in its box, is there again after the talk. */
export const DraftsSurviveTheTalk = {
  args: { href: "/abbots/bonjour?report=23" },
  globals: PHONE,
  parameters: { server: routes() },
  play: async ({ canvasElement, step }) => {
    const view = within(canvasElement);
    const parts = () => canvasElement.querySelectorAll(".report .rpart");
    // A tap lands where the part is on screen, so it scrolls into view first, as a person's would.
    const tapPart = async (at) => {
      parts()[at].scrollIntoView({ block: "center" });
      await tap(parts()[at]);
    };
    await step("one saved draft, and words still in an open box", async () => {
      await tap(await view.findByRole("button", { name: "Comment" }));
      await waitFor(() => expect(parts().length).toBeGreaterThan(2));
      await tapPart(1);
      await userEvent.type(await view.findByRole("textbox", { name: /^Your comment on/ }), "Is it the old checkout page?");
      await tap(view.getByRole("button", { name: /^Save draft/ }));
      await tapPart(3);
      await userEvent.type(await view.findByRole("textbox", { name: /^Your comment on/ }), "Not saved yet");
    });
    await step("the talk and back", async () => {
      await tap(view.getByRole("link", { name: "Ask Chief" }));
      await tap(await view.findByRole("link", { name: "Back to the report" }));
      await waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
    });
    await step("both drafts are kept, and nothing was sent", async () => {
      await view.findByText("Is it the old checkout page?");
      await view.findByText("Not saved yet");
      await view.findByText(/2 drafts from your last visit are kept on this device/);
    });
  },
};

/** From the Reports place at 1280 px: A asks the report's abbot, on its page with the report still open. */
export const AskFromReports = {
  args: { href: "/reports/23", place: "reports" },
  globals: WIDE,
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    const view = within(canvasElement);
    await view.findByRole("link", { name: "Ask Chief" });
    document.activeElement?.blur();
    await pressKey("a");
    await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour?report=23"));
    await within(canvasElement).findByRole("complementary", { name: "Talk with Chief" });
  },
};

/** A report no abbot wrote offers no talk. */
export const NoAbbotNoAsk = {
  args: { href: "/reports/23", place: "reports" },
  globals: WIDE,
  parameters: { server: routes({ "GET /api/reports/23": { ...REPORT, report: { ...REPORT.report, writer: { abbot: null, trigger: "cli" } } } }) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
    await expect(within(canvasElement).queryByRole("link", { name: /^Ask / })).toBeNull();
  },
};
