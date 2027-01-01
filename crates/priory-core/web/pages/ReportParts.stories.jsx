import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import fixture from "../fixtures/report.json";
import { Framed } from "../.storybook/framed.jsx";
import { holdTimers, later, pressKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { draftsKey, unsureKey } from "../reportdrafts.js";
import { followLink, history as address } from "../router.js";
import { Reports, reportsKey } from "./Reports.jsx";

// Comment mode on every part of today's report, task 21: its headline, numbers, chart points,
// paragraphs and table rows, each a part that takes a draft, and the threads stored on them.
const today = () => {
  const at = new Date();
  return `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
};
const READ = () => ({ ...structuredClone(fixture), report: { ...structuredClone(fixture.report), task: 21, date: today(), writer: { abbot: { id: "lark", name: "Lark" }, trigger: "morning", source: "schedule", workflow: "report" } } });
const SHELF = [{ task: 21, date: today(), put: new Date().toISOString(), greeting: "Bonjour, Sam", headline: "Two fixes ship today, one pick waits", runner: null, key: null }];
const routes = (extra = {}) => ({
  "GET /api/reports": { reports: SHELF },
  "GET /api/reports/21": READ(),
  "GET /api/tasks": { tasks: [{ id: 21, key: "schedule:morning", state: "running" }], older: 0 },
  ...extra,
});
const stored = (ids, revision) => ({ ok: `comments ${ids.join(", ")} on task 21's report at revision ${revision}` });
const keepDrafts = (drafts) => () => localStorage.setItem(draftsKey("21"), JSON.stringify(drafts));

// The parts of the fixture, as the page names them.
const HEADLINE = { id: '["headline"]', quote: "Two fixes ship today, one pick waits" };
const STAT = { id: '["stat","numbers","Open PRs"]', quote: "Open PRs: 41 (was 35)" };
const POINT = { id: '["chart","ci","Tue"]', quote: "Tue: 10 min (was 12 min)" };
const CELLS = { id: '["table","spend",1]', quote: "api · $3.50" };
const PARAGRAPH = { id: '["prose","notes",0]', quote: "The cache review waits on **one** answer: ship it today or after the freeze." };
const draft = (on, text) => ({ row: on.id, quote: on.quote, text });

// Sixty days of orders, past the 14 points a phone's finger can tell apart.
const DENSE = () => {
  const read = READ();
  const labels = Array.from({ length: 60 }, (_, at) => `Day ${at + 1}`);
  const values = labels.map((_, at) => 20 + ((at * 37) % 30));
  read.report.sections[7] = { id: "ci", title: "Orders, last 60 days", count: null, kind: "chart", chart: { form: "bars", labels, values, previous: null, unit: null, note: null },
    rows: labels.map((label, at) => ({ id: null, key: null, text: `${label}: ${values[at]}`, meta: null, state: null, owner: null, time: null, pick: null, comments: [] })) };
  return read;
};

// Card errors an hour through the night, as a line, with the last report's values dashed under it.
const HOURS = ["18:00", "19:00", "20:00", "21:00", "22:00", "23:00", "00:00", "01:00", "02:00", "03:00", "04:00", "05:00", "06:00"];
const LINE = () => {
  const read = READ();
  const values = [0, 0, 1, 0, 0, 1, 0, 0, 3, 7, 1, 1, 0];
  const previous = [0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0];
  read.report.sections[7] = { id: "ci", title: "Card errors by hour", count: null, kind: "chart", chart: { form: "line", labels: HOURS, values, previous, unit: null, note: "Failed card payments an hour" },
    rows: HOURS.map((label, at) => ({ id: null, key: null, text: `${label}: ${values[at]} (was ${previous[at]})`, meta: null, state: null, owner: null, time: null, pick: null, comments: [] })) };
  return read;
};

const Reader = ({ href }) => {
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const key = (event) => {
      if (event.target.closest?.("input, textarea") || event.ctrlKey || event.metaKey) return;
      if (reportsKey(event)) event.preventDefault();
    };
    document.addEventListener("click", followLink);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("click", followLink);
      document.removeEventListener("keydown", key);
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={href}><Reports /></Framed>;
};

// The reader at the address the page moves to, as the app's router follows it.
const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => address.subscribe(() => setAt(`${address.location.pathname}${address.location.search}`)), []);
  return <Reader href={at} />;
};

export default {
  title: "Reports/Comment mode on every part",
  render: ({ href }) => <Reader href={href} />,
  args: { href: "/reports/21" },
  parameters: { layout: "fullscreen" },
  globals: { viewport: { value: "wide" } },
};

const drawn = (canvasElement) => waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
const part = (canvasElement, kind, quote) => canvasElement.querySelector(`.rpart[aria-label^="Comment on ${kind}: ${quote}"]`);
const tapIn = async (element) => {
  element.scrollIntoView({ block: "center" });
  await tap(element);
};
const posted = (server) => server.sent.filter((request) => request.method === "POST" && request.path === "/api/reports/comments");
const saveOn = async (canvasElement, kind, on, text) => {
  await tapIn(part(canvasElement, kind, on.quote));
  const box = await within(canvasElement).findByRole("textbox", { name: `Your comment on ${on.quote}` });
  await userEvent.type(box, text);
  await pressKey("Control+Enter");
};

/** The blocks out of the mode: the headline, numbers with their change, a chart, a table and a paragraph, with no part a button. */
export const Blocks = {
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await expect(canvasElement.querySelector(".rhead h1").textContent).toBe(HEADLINE.quote);
    await expect(canvasElement.querySelector(".rgreet").textContent).toBe("Bonjour, Sam");
    await expect([...canvasElement.querySelectorAll(".rstat")].map((stat) => stat.textContent)).toEqual(["Open PRs41+6 from 35", "CI median9 min−3 from 12 min"]);
    await expect(canvasElement.querySelector(".rstat.bad")).not.toBeNull();
    await expect(canvasElement.querySelectorAll(".rchart .rcol")).toHaveLength(3);
    await expect([...canvasElement.querySelectorAll(".rchart .rgl")].map((line) => line.textContent)).toEqual(["0", "10", "20"]);
    await expect(canvasElement.querySelector(".rlg").textContent).toBe("This reportLast report");
    await expect(canvasElement.querySelectorAll(".rchart .rprev")).toHaveLength(3);
    await expect(within(canvasElement).getByRole("table", { name: "Spend" })).not.toBeNull();
    await expect(canvasElement.querySelector(".rprose strong").textContent).toBe("one");
    await expect(canvasElement.querySelector(".rpart")).toBeNull();
  },
};

/** In the mode each part is a button named by its kind and quote, and J walks them from the headline. */
export const EveryPartInTheMode = {
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await waitFor(() => expect(canvasElement.querySelector(".rband")?.textContent).toContain("Tap anything in the report to write a draft."));
    for (const [kind, on] of [["headline", HEADLINE], ["number", STAT], ["chart point", POINT], ["table row", CELLS], ["paragraph", PARAGRAPH]]) await expect(part(canvasElement, kind, on.quote)).not.toBeNull();
    await expect(canvasElement.querySelector(".rside .rempty").textContent).toBe("None yet. Tap a row, a number, a bar, a paragraph or a table row.");
    await pressKey("j");
    await expect(document.activeElement).toBe(part(canvasElement, "headline", HEADLINE.quote));
  },
};

/** A draft on each kind of part: each gets its pin and card, and one send carries each part's anchor. */
const everyPart = { revision: 3, comments: 0 };
export const DraftOnEachPart = {
  beforeEach: [holdTimers, () => {
    Object.assign(everyPart, { revision: 3, comments: 0 });
  }],
  parameters: { server: routes({ "POST /api/reports/comments": ({ body }) => stored(body.comments.map(() => 60 + everyPart.comments++), body.revision + 1) }) },
  play: async ({ canvasElement, server }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await saveOn(canvasElement, "headline", HEADLINE, "Which fix ships first?");
    await saveOn(canvasElement, "number", STAT, "Why up?");
    await saveOn(canvasElement, "chart point", POINT, "What made Tuesday fast?");
    await saveOn(canvasElement, "table row", CELLS, "Is api on the old plan?");
    await saveOn(canvasElement, "paragraph", PARAGRAPH, "After the freeze.");
    await waitFor(() => expect(canvasElement.querySelectorAll(".rpin")).toHaveLength(5));
    await expect(canvasElement.querySelector(".rtable tr.has")).not.toBeNull();
    await tap(within(canvasElement.querySelector(".rdock")).getByRole("button", { name: "Send 5" }));
    await later(5000);
    await waitFor(() => expect(posted(server)).toHaveLength(1));
    await expect(posted(server)[0].body.comments.map((comment) => comment.anchor)).toEqual([
      { kind: "headline" },
      { kind: "stat", section: "numbers", label: "Open PRs" },
      { kind: "chart", section: "ci", label: "Tue" },
      { kind: "table", section: "spend", index: 1 },
      { kind: "prose", section: "notes", index: 0 },
    ]);
    await waitFor(() => expect(localStorage.getItem(draftsKey("21"))).toBeNull());
  },
};

/** A chart is one tab stop in the mode: the arrows, Home and End walk its points, and Enter writes on one. */
export const ChartByKeys = {
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    const points = () => [...canvasElement.querySelectorAll(".rchart .rpart")];
    await waitFor(() => expect(points()).toHaveLength(3));
    await expect(points().map((point) => point.tabIndex)).toEqual([0, -1, -1]);
    points()[0].focus();
    await pressKey("ArrowRight");
    await expect(document.activeElement).toBe(part(canvasElement, "chart point", POINT.quote));
    await pressKey("End");
    await expect(document.activeElement.getAttribute("aria-label")).toBe("Comment on chart point: Wed: 9 min (was 10 min)");
    await expect(points().map((point) => point.tabIndex)).toEqual([-1, -1, 0]);
    await pressKey("Home");
    await pressKey("Enter");
    await expect(await within(canvasElement).findByRole("textbox", { name: "Your comment on Mon: 12 min (was 11 min)" })).toBe(document.activeElement);
  },
};

/** Sixty points at 390 px: each column is the plot's whole height, a tap writes on the point under it, and Earlier and Later move the draft. */
export const DenseChartOnAPhone = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes({ "GET /api/reports/21": DENSE() }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await tap(canvasElement.querySelector(".rcmt"));
    await waitFor(() => expect(canvasElement.querySelectorAll(".rchart .rpart")).toHaveLength(60));
    const column = canvasElement.querySelectorAll(".rchart .rpart")[30];
    await expect(column.getBoundingClientRect().height).toBeGreaterThanOrEqual(canvasElement.querySelector(".rchart").getBoundingClientRect().height - 4);
    await tapIn(column);
    const box = await within(canvasElement).findByRole("textbox", { name: "Your comment on Day 31: 20" });
    await userEvent.type(box, "A dip?");
    await tap(within(canvasElement).getByRole("button", { name: "Later" }));
    await waitFor(() => expect(canvasElement.querySelector(".rbox .rquote").textContent).toBe("Day 32: 27"));
    await expect(canvasElement.querySelector(".rbox textarea").value).toBe("A dip?");
    await pressKey("Control+Enter");
    await waitFor(() => expect(JSON.parse(localStorage.getItem(draftsKey("21")))).toEqual([{ row: '["chart","ci","Day 32"]', quote: "Day 32: 27", text: "A dip?" }]));
  },
};

// Threads on the fixture's parts: one on a number that changed since, one on a table row, and one whose paragraph is gone.
const THREADED = () => {
  const read = READ();
  const thread = (id, anchor, quote, part, text) => ({ id, author: "person", text, created: new Date().toISOString(), resolved: false, anchor, quote, part,
    replies: [{ id: id + 100, author: "agent", created: new Date().toISOString(), text: "Looking now." }] });
  read.report.comments = [
    thread(70, { kind: "stat", section: "numbers", label: "Open PRs" }, "Open PRs: 38 (was 35)", "changed", "Why up?"),
    thread(71, { kind: "table", section: "spend", index: 1 }, CELLS.quote, "here", "Is api on the old plan?"),
    thread(72, { kind: "prose", section: "notes", index: 1 }, "Ship the cache review after the freeze.", "gone", "Agreed."),
  ];
  return read;
};

/** Stored threads on parts: each on its part with the quote it was written on; a changed part and a gone one say so, the gone one under the head. */
export const ThreadsOnParts = {
  parameters: { server: routes({ "GET /api/reports/21": THREADED() }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    const stats = canvasElement.querySelector(".rblock[data-kind=stats]");
    await waitFor(() => expect(stats.querySelector(".rthreads summary")?.textContent).toBe("1 comment on Open PRs: 41 (was 35)"));
    await tapIn(stats.querySelector(".rthreads summary"));
    await expect(stats.querySelector(".rthread .rquote").textContent).toBe("Open PRs: 38 (was 35)");
    await expect(stats.querySelector(".rthread .rwas").textContent).toBe("Written on an earlier version of this part.");
    await expect(canvasElement.querySelector(".rblock[data-kind=table] .rthreads summary").textContent).toBe("1 comment on api · $3.50");
    const gone = canvasElement.querySelector(".rhead .rgonethreads");
    await expect(gone.textContent).toContain("1 thread is on a part this report no longer shows.");
    await tapIn(gone.querySelector("summary"));
    await expect(gone.querySelector(".rquote").textContent).toBe("Ship the cache review after the freeze.");
    await expect(gone.querySelector(".rwas").textContent).toBe("This part is no longer in the report.");
    await expect(within(gone).getByRole("button", { name: "Reply" })).not.toBeNull();
  },
};

/** The report written again with its table row gone: the draft on it stays, says so, and would go on the report with its quote; the number's draft follows its label. */
export const PartGoneByARewrite = {
  beforeEach: keepDrafts([draft(STAT, "Why up?"), draft({ id: '["table","spend",0]', quote: "web · $12.40" }, "Move web to the new plan.")]),
  parameters: { server: routes({ "GET /api/reports/21": (() => {
    const read = READ();
    read.report.sections[8].table.cells = [["api", "$3.50"]];
    read.report.sections[6].stats[0].value = 44;
    read.report.sections[6].rows[0].text = "Open PRs: 44 (was 35)";
    return read;
  })() }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".rnote.warn")?.textContent).toContain("What 1 draft was on is gone."));
    await expect(canvasElement.querySelector(".rgone .rdraft").textContent).toContain("web · $12.40 (no longer in the report)");
    await expect(canvasElement.querySelector(".rstat .rpin")?.textContent).toBe("1");
    await expect(JSON.parse(localStorage.getItem(draftsKey("21"))).map((each) => each.row)).toEqual([STAT.id, '["table","spend",null,0]']);
  },
};

/** The send's body and call id are kept on this device before the post goes, so a page reloaded or closed meanwhile sends the same bytes first. A refusal drops them. */
export const KeptBeforeThePost = {
  beforeEach: [keepDrafts([draft(STAT, "Why up?")]), holdTimers],
  parameters: { server: routes({ "POST /api/reports/comments": [late(fail(422, { error: "comment 1: the text is empty" }))] }) },
  play: async ({ canvasElement, server }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tap(await within(canvasElement).findByRole("button", { name: "Send 1" }));
    await later(5000);
    await waitFor(() => expect(posted(server)).toHaveLength(1));
    const kept = JSON.parse(localStorage.getItem(unsureKey("21")));
    await expect(kept.body).toEqual(posted(server)[0].body);
    await expect(kept.drafts).toEqual([draft(STAT, "Why up?")]);
    server.release();
    await waitFor(() => expect(canvasElement.querySelector('[role="alert"]')?.textContent).toContain("Not sent. Your 1 draft is kept"));
    await expect(localStorage.getItem(unsureKey("21"))).toBeNull();
  },
};

/** A draft on a number at 390 px, with the card under the numbers. */
export const NumberDraftOnAPhone = {
  globals: { viewport: { value: "phone" } },
  beforeEach: keepDrafts([draft(STAT, "Why up?")]),
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await tap(canvasElement.querySelector(".rcmt"));
    await waitFor(() => expect(canvasElement.querySelector(".rblock[data-kind=stats] .rdraft")?.textContent).toContain("Draft 1 on Open PRs: 41 (was 35)"));
  },
};

/** Three drafts on parts in the mode: pins on a number, a table row and a paragraph, their cards under their blocks, and the side list. */
export const DraftsOnParts = {
  beforeEach: keepDrafts([draft(STAT, "Why up? Link the pull requests that opened."), draft(CELLS, "Is api still on the old plan?"), draft(PARAGRAPH, "After the freeze, please.")]),
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await waitFor(() => expect(canvasElement.querySelectorAll(".rpin")).toHaveLength(3));
    await expect(canvasElement.querySelectorAll(".rside .rdlist li")).toHaveLength(3);
  },
};

/** The draft box open on a number, quoting it. */
export const BoxOnANumber = {
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tapIn(part(canvasElement, "number", STAT.quote));
    await expect(await within(canvasElement).findByRole("group", { name: "Draft on number" })).not.toBeNull();
  },
};

const chart = (canvasElement) => canvasElement.querySelector(".rblock[data-kind=chart]");
const tipText = (canvasElement) => chart(canvasElement).querySelector(".rtip")?.textContent ?? null;

// Out of the mode: each point's tip on focus, where the arrows move it, on a tap, and on hover; Escape hides it.
const tipPlay = async ({ canvasElement, step }) => {
  await drawn(canvasElement);
  const points = [...chart(canvasElement).querySelectorAll(".rtipb")];
  await expect(points.map((point) => point.tabIndex)).toEqual([0, -1, -1]);
  await expect(points[2].getAttribute("aria-label")).toBe("Wed: 9 min. Last report: 10 min");
  await step("a label over a bar stands above the last report's tick", async () => {
    const wed = chart(canvasElement).querySelectorAll(".rcol")[2];
    await expect(wed.querySelector(".rcv").getBoundingClientRect().bottom).toBeLessThanOrEqual(wed.querySelector(".rprev").getBoundingClientRect().top + 0.5);
  });
  points[0].focus();
  await waitFor(() => expect(tipText(canvasElement)).toBe("Mon: 12 min. Last report: 11 min"));
  await pressKey("ArrowRight");
  await expect(document.activeElement).toBe(points[1]);
  await expect(tipText(canvasElement)).toBe("Tue: 10 min. Last report: 12 min");
  await pressKey("Escape");
  await expect(tipText(canvasElement)).toBeNull();
  await tapIn(points[2]);
  await waitFor(() => expect(tipText(canvasElement)).toBe("Wed: 9 min. Last report: 10 min"));
  const tip = chart(canvasElement).querySelector(".rtip").getBoundingClientRect();
  const plot = chart(canvasElement).querySelector(".rchart").getBoundingClientRect();
  await expect(tip.right).toBeLessThanOrEqual(plot.right + 1);
  await expect(tip.bottom).toBeLessThanOrEqual(plot.top);
};

/** A chart point's tip out of the mode, by keys and by a tap, inside the plot's width. */
export const ChartTip = {
  parameters: { server: routes() },
  play: async (context) => {
    await tipPlay(context);
    const points = [...chart(context.canvasElement).querySelectorAll(".rtipb")];
    await userEvent.hover(points[0]);
    await waitFor(() => expect(tipText(context.canvasElement)).toBe("Mon: 12 min. Last report: 11 min"));
    await userEvent.unhover(points[0]);
    await userEvent.hover(context.canvasElement.querySelector(".rhead h1"));
    await waitFor(() => expect(tipText(context.canvasElement)).toBe("Wed: 9 min. Last report: 10 min"));
  },
};
/** The same tip at 390 px. */
export const ChartTipOnAPhone = { globals: { viewport: { value: "phone" } }, parameters: { server: routes() }, play: tipPlay };

/** In the mode a tap on a point opens its draft box, and the tip names the point while the box is open. */
export const TipInTheMode = {
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await pressKey("c");
    await tapIn(part(canvasElement, "chart point", POINT.quote));
    await within(canvasElement).findByRole("textbox", { name: `Your comment on ${POINT.quote}` });
    await expect(tipText(canvasElement)).toBe("Tue: 10 min. Last report: 12 min");
  },
};

// "Show as a table" under the chart: every point's value and the last report's.
const tablePlay = async ({ canvasElement }) => {
  await drawn(canvasElement);
  const twin = chart(canvasElement).querySelector(".rtv");
  await expect(twin.open).toBe(false);
  await tapIn(within(twin).getByText("Show as a table"));
  await waitFor(() => expect(twin.open).toBe(true));
  const table = within(twin).getByRole("table", { name: "CI time" });
  await expect([...table.querySelectorAll("tr")].map((row) => [...row.children].map((cell) => cell.textContent))).toEqual([
    ["Point", "This report", "Last report"], ["Mon", "12 min", "11 min"], ["Tue", "10 min", "12 min"], ["Wed", "9 min", "10 min"],
  ]);
};
/** The chart's table twin, opened. */
export const ChartAsATable = { parameters: { server: routes() }, play: tablePlay };
/** The table twin at 390 px. */
export const ChartAsATableOnAPhone = { globals: { viewport: { value: "phone" } }, parameters: { server: routes() }, play: tablePlay };

// A line with the last report dashed under it: its fill, the highest and the last point dotted and labelled.
const linePlay = async ({ canvasElement }) => {
  await drawn(canvasElement);
  const block = chart(canvasElement);
  await expect(block.querySelector(".rline .now")).not.toBeNull();
  await expect(block.querySelector(".rline .was")).not.toBeNull();
  await expect(block.querySelector(".rline .area")).not.toBeNull();
  await expect(block.querySelector(".rlg .k.ln")).not.toBeNull();
  await expect([...block.querySelectorAll(".rcv")].map((label) => label.textContent)).toEqual(["7", "0"]);
  await expect(block.querySelectorAll(".rdotp")).toHaveLength(2);
  await expect([...block.querySelectorAll(".rgl")].map((line) => line.textContent)).toEqual(["0", "4", "8"]);
  const points = [...block.querySelectorAll(".rtipb")];
  points[9].focus();
  await waitFor(() => expect(tipText(canvasElement)).toBe("03:00: 7. Last report: 0"));
  await expect(block.querySelector(".rxh")).not.toBeNull();
};
/** A line with the last report's values, at 1280 px. */
export const LineWithLastValues = { parameters: { server: routes({ "GET /api/reports/21": LINE() }) }, play: linePlay };
/** The same line at 390 px. */
export const LineWithLastValuesOnAPhone = { globals: { viewport: { value: "phone" } }, parameters: { server: routes({ "GET /api/reports/21": LINE() }) }, play: linePlay };

// Today's report with its chart cut to its first two points, as the agent writes it again.
const FEWER = (task = 21) => {
  const read = READ();
  read.report.task = task;
  if (task !== 21) read.report.headline = "One fix ships today";
  const { chart: drawn } = read.report.sections[7];
  read.report.sections[7].chart = { ...drawn, labels: drawn.labels.slice(0, 2), values: drawn.values.slice(0, 2), previous: drawn.previous.slice(0, 2) };
  read.report.sections[7].rows = read.report.sections[7].rows.slice(0, 2);
  return read;
};
// A tip held on the last point, Wed, by a tap.
const holdLastTip = async (canvasElement) => {
  await drawn(canvasElement);
  const points = [...chart(canvasElement).querySelectorAll(".rtipb")];
  await tapIn(points[2]);
  await waitFor(() => expect(tipText(canvasElement)).toBe("Wed: 9 min. Last report: 10 min"));
};
// The chart after its points went down to two: no tip, and one tab stop on a point that exists.
const twoPointsLeft = async (canvasElement) => {
  await waitFor(() => expect(chart(canvasElement)?.querySelectorAll(".rtipb")).toHaveLength(2));
  await expect(canvasElement.querySelector(".report .rdate")).not.toBeNull();
  await expect(tipText(canvasElement)).toBeNull();
  await expect([...chart(canvasElement).querySelectorAll(".rtipb")].map((point) => point.tabIndex).filter((tab) => tab === 0)).toHaveLength(1);
};

/** The report read again with fewer points while a tip is held on its last one: the tip goes, and the chart keeps one tab stop. */
export const TipWhenThePointsShrink = {
  parameters: { server: routes({ "GET /api/reports/21": [READ(), FEWER()] }) },
  play: async ({ canvasElement, server }) => {
    await holdLastTip(canvasElement);
    server.refresh();
    await twoPointsLeft(canvasElement);
  },
};

/** J opens the next report, whose chart of the same name has fewer points: the held tip goes, and the chart keeps one tab stop. */
export const TipWhenJOpensAnotherReport = {
  render: ({ href }) => <Following href={href} />,
  parameters: { server: routes({
    "GET /api/reports": { reports: [...SHELF, { ...SHELF[0], task: 22, put: new Date(Date.now() - 60_000).toISOString(), headline: "One fix ships today" }] },
    "GET /api/reports/22": FEWER(22),
  }) },
  play: async ({ canvasElement }) => {
    await holdLastTip(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector('.shelf .srow[href="/reports/22"]')).not.toBeNull());
    const rows = [...canvasElement.querySelectorAll(".shelf .srow")].map((row) => row.getAttribute("href"));
    await expect(rows.indexOf("/reports/22")).toBe(rows.indexOf("/reports/21") + 1);
    await pressKey("j");
    await waitFor(() => expect(canvasElement.querySelector(".rhead h1")?.textContent).toBe("One fix ships today"), { timeout: 3000 });
    await twoPointsLeft(canvasElement);
  },
};
