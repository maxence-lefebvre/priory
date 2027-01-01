import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor } from "storybook/test";
import fixture from "../fixtures/report.json";
import { Framed } from "../.storybook/framed.jsx";
import { pressKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { followLink, history as address } from "../router.js";
import { Reports, reportsKey } from "./Reports.jsx";

// What a report says changed since the report before in its series, and Compare of two reports,
// as the Reports place draws them with the router, its links and its keys.
const DAY = 86_400_000;
const local = (ago) => {
  const at = new Date(Date.now() - ago * DAY);
  return `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
};
const put = (ago) => {
  const at = new Date(Date.now() - ago * DAY);
  at.setHours(5, 8, 0, 0);
  return at.toISOString();
};
const LOOKOUT = { abbot: { id: "lookout", name: "Lookout" }, trigger: "daily-report", source: "schedule", workflow: "report" };
const entry = (task, ago, rest = {}) => ({ task, date: local(ago), put: put(ago), greeting: "Good morning", headline: `Report ${task}`, line: null, runner: null, key: null, series: "trigger/daily-report", writer: LOOKOUT, picks: { open: 0, total: 0 }, read_at: put(0), ...rest });
const SHELF = [entry(21, 0), entry(20, 1), entry(19, 2), entry(18, 4)];

// Report 21 against 20: ENG-2413 and PRI-63 are new, one row is gone, six stay.
const CHANGES = {
  with: 20, date: local(1), runner: null, cut: null, new: 2, gone: 1, kept: 6, uncounted: 3,
  fresh: [["sentry", 1], ["moved", 0]],
  sections: { sentry: { items: 2, new: 1 }, agree: { items: 2, new: 0 }, blocked: { items: 2, new: 0 }, moved: { items: 2, new: 1 } },
};
const read = (task, ago, fields = {}) => ({ ...structuredClone(fixture), report: { ...structuredClone(fixture.report), task, date: local(ago), series: "trigger/daily-report", writer: LOOKOUT, older: null, newer: null, changes: null, ...fields } });
const row = (key, text, section, title, index) => ({ id: null, key, text, meta: null, state: null, owner: null, time: null, pick: null, section, section_title: title, index });
const COMPARED = {
  series: "trigger/daily-report",
  report: { task: 21, date: local(0), headline: "Report 21", runner: null, cut: null },
  against: { task: 20, date: local(1), headline: "Report 20", runner: null, cut: null },
  stats: [
    { section: "numbers", title: "Numbers", label: "Open PRs", unit: null, better: "down", now: 41, then: 35 },
    { section: "numbers", title: "Numbers", label: "CI median", unit: "min", better: "down", now: 9, then: 12 },
    { section: "numbers", title: "Numbers", label: "Refunds", unit: null, better: null, now: 2, then: 2 },
  ],
  new: [row("ENG-2413", "Search times out on long queries", "sentry", "Sentry", 1), row("PRI-63", "Fix waits, the done gate and ownership", "moved", "Moved", 0)],
  gone: [row("PRI-58", "The old checkout page still takes cards", "moved", "Moved", 1)],
  kept: [row("ENG-2409", "Release build pauses on a breakpoint", "sentry", "Sentry", 0), row("PRI-55", "Waits on the review of the queue", "blocked", "Blocked", 0)],
  uncounted: 3,
};
const routes = (extra = {}) => ({
  "GET /api/reports": { reports: SHELF },
  "GET /api/reports/21": read(21, 0, { older: 20, changes: CHANGES }),
  "GET /api/reports/20": read(20, 1, { older: 19, newer: 21 }),
  "GET /api/reports/compare?report=21&against=20": COMPARED,
  "GET /api/reports/compare?report=21&against=19": { ...COMPARED, against: { ...COMPARED.against, task: 19, date: local(2) } },
  "GET /api/tasks": { tasks: [], older: 0 },
  "GET /api/reports/due": { due: [], paused: false, revision: 1 },
  "GET /api/abbots": { abbots: [{ id: "lookout", name: "Lookout", avatar: null }] },
  ...extra,
});

const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const stop = address.subscribe(() => setAt(`${address.location.pathname}${address.location.search}`));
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
  return <Framed href={at}><Reports /></Framed>;
};

export default {
  title: "Reports/Since the report before",
  render: ({ href }) => <Following href={href} />,
  args: { href: "/reports/21" },
  parameters: { layout: "fullscreen" },
};

const drawn = (canvasElement) => waitFor(() => expect(canvasElement.querySelector(".report .rhead")).not.toBeNull());
const since = (canvasElement) => canvasElement.querySelector(".rsince")?.textContent ?? null;
/** The New and Gone tags in Compare share their type, height and padding, and differ only in colour. */
const sameTags = (canvasElement) => {
  const looks = [".rcgroup .tag.rnew:not(.rcgone)", ".rcgroup .tag.rnew.rcgone"].map((selector) => {
    const tag = canvasElement.querySelector(selector);
    const style = getComputedStyle(tag);
    return [style.font, style.padding, tag.getBoundingClientRect().height];
  });
  return expect(looks[1]).toEqual(looks[0]);
};

const tags = (canvasElement) => [...canvasElement.querySelectorAll(".report .rrow .rnew")].map((tag) => tag.closest(".rrow").querySelector(".mono").textContent);
const sideways = () => document.scrollingElement.scrollWidth > document.scrollingElement.clientWidth;

/** Some new and some gone at 1280 px: the head counts them, the new rows say New, and the side column counts and lists the series. */
export const SomeNewSomeGone = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await waitFor(() => expect(since(canvasElement)).toMatch(/^2 new and 1 gone since /));
    await expect(tags(canvasElement)).toEqual(["ENG-2413", "PRI-63"]);
    await expect(canvasElement.querySelector(".rrest .rcounts").textContent).toBe("2new1gone6still here");
    await waitFor(() => expect(canvasElement.querySelectorAll(".rrest .sdays a")).toHaveLength(4));
    await expect(canvasElement.querySelector(".rrest .sdays a[aria-current=true]").getAttribute("href")).toBe("/reports/21");
  },
};

/** A search keeps the New mark on the rows it finds. */
export const SearchKeepsTheMarks = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await tap(canvasElement.querySelector("[data-search-toggle]"));
    const field = await waitFor(() => canvasElement.querySelector("#report-query"));
    await userEvent.type(field, "2413");
    await waitFor(() => expect(canvasElement.querySelectorAll(".report .rrow")).toHaveLength(1));
    await expect(tags(canvasElement)).toEqual(["ENG-2413"]);
    await tap(canvasElement.querySelector("[data-search-toggle]"));
    await waitFor(() => expect(canvasElement.querySelector("#report-query")).toBeNull());
  },
};

/** A first report of its series says nothing of changes, and its Compare is disabled. */
export const FirstReport = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports": { reports: [entry(21, 0)] }, "GET /api/reports/21": read(21, 0) }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await expect(since(canvasElement)).toBeNull();
    await expect(tags(canvasElement)).toEqual([]);
    await expect(canvasElement.querySelector(".rrest")).toBeNull();
    await expect(canvasElement.querySelector(".rbar .rcmp").getAttribute("aria-disabled")).toBe("true");
  },
};

/** Nothing new and nothing gone: the head says so in few words. */
export const NothingChanged = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports/21": read(21, 0, { older: 20, changes: { ...CHANGES, new: 0, gone: 0, kept: 8, fresh: [], sections: { sentry: { items: 2, new: 0 } } } }) }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await waitFor(() => expect(since(canvasElement)).toMatch(/^Same rows as /));
    await expect(tags(canvasElement)).toEqual([]);
  },
};

// A report of 300 rows: 100 in Backlog, of which 20 are new, and 200 in Moved, each new.
const keyed = (from, count, prefix) => Array.from({ length: count }, (_, at) => ({ id: null, key: `${prefix}-${from + at}`, text: `Row ${from + at} of the long report`, meta: null, state: null, owner: null, time: null, pick: null, comments: [] }));
const LONG = read(21, 0, {
  older: 20,
  sections: [{ id: "backlog", title: "Backlog", count: null, rows: keyed(0, 100, "B") }, { id: "moved", title: "Moved", count: null, rows: keyed(0, 200, "M") }],
  changes: { ...CHANGES, new: 220, gone: 170, kept: 80, uncounted: 0, fresh: [...Array.from({ length: 20 }, (_, at) => ["backlog", 80 + at]), ...Array.from({ length: 200 }, (_, at) => ["moved", at])], sections: { backlog: { items: 100, new: 20 }, moved: { items: 200, new: 200 } } },
});

/** Most rows of a 300-row report are new: a section mostly new says how many and tags none of its rows. */
export const MostRowsNew = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports/21": LONG }) },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await waitFor(() => expect(since(canvasElement)).toMatch(/^220 new and 170 gone since /));
    const notes = [...canvasElement.querySelectorAll(".report .sh .rnewcount")].map((note) => note.textContent);
    await expect(notes).toEqual(["all new"]);
    await expect(canvasElement.querySelectorAll(".report .rrow .rnew")).toHaveLength(20);
  },
};

/** The head's words open Compare, whose address names both reports; Back returns, and Shift C opens and closes it. */
export const CompareWide = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".rsince a")).not.toBeNull());
    await tap(canvasElement.querySelector(".rsince a"));
    await waitFor(() => expect(`${location.pathname}${location.search}`).toBe("/reports/21?against=20"));
    await waitFor(() => expect(canvasElement.querySelector(".compare h1")?.textContent).toMatch(/ against /));
    const numbers = [...canvasElement.querySelectorAll(".rcnum tbody tr")].map((tr) => [...tr.children].map((cell) => cell.textContent));
    await expect(numbers).toEqual([["Open PRs", "35", "41", "+6"], ["CI median, min", "12", "9", "-3"], ["Refunds", "2", "2", "same"]]);
    await expect([...canvasElement.querySelectorAll(".rcgroup .sh")].map((head) => head.textContent)).toEqual(["New2", "Gone1", "Still here2"]);
    await expect(canvasElement.querySelector(".rcbody .rcmpnote").textContent).toMatch(/3 rows have neither/);
    await sameTags(canvasElement);
    await tap([...canvasElement.querySelectorAll(".rcagainst .sdays a")].find((day) => day.getAttribute("href").endsWith("against=19")));
    await waitFor(() => expect(location.search).toBe("?against=19"));
    await waitFor(() => expect(canvasElement.querySelector(".rcagainst a[aria-current=true]")?.getAttribute("href")).toBe("/reports/21?against=19"));
    globalThis.history.back();
    await waitFor(() => expect(canvasElement.querySelector(".rcagainst a[aria-current=true]")?.getAttribute("href")).toBe("/reports/21?against=20"));
    await pressKey("C");
    await waitFor(() => expect(canvasElement.querySelector(".rsince")).not.toBeNull());
    await expect(location.search).toBe("");
    await pressKey("C");
    await waitFor(() => expect(location.search).toBe("?against=20"));
  },
};

/** Compare on a phone: the reader's screen, its table in four columns with no sideways scroll. */
export const ComparePhone = {
  args: { href: "/reports/21?against=20" },
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelectorAll(".rcnum tbody tr")).toHaveLength(3));
    await expect(canvasElement.querySelectorAll(".rcnum thead th")).toHaveLength(4);
    await expect(sideways()).toBe(false);
    await expect(canvasElement.querySelector('a[href="/reports/21"]')).not.toBeNull();
    await sameTags(canvasElement);
  },
};

/** The report before lives on another runner: the head names its day, and Compare reads it. */
export const BeforeOnAnotherRunner = {
  globals: { viewport: { value: "wide" } },
  parameters: {
    server: routes({
      "GET /api/reports": { reports: [entry(21, 0), entry("laptop:9", 1, { runner: "laptop", key: "schedule:daily-report@x" })] },
      "GET /api/reports/21": read(21, 0, { older: "laptop:9", changes: { ...CHANGES, with: "laptop:9", runner: "laptop" } }),
      "GET /api/reports/compare?report=21&against=laptop%3A9": { ...COMPARED, against: { ...COMPARED.against, task: "laptop:9", runner: "laptop" } },
    }),
  },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".rsince a")?.getAttribute("href")).toBe("/reports/21?against=laptop%3A9"));
    await tap(canvasElement.querySelector(".rbar .rcmp"));
    await waitFor(() => expect(canvasElement.querySelectorAll(".rcgroup")).toHaveLength(3));
  },
};

/** The report before is too big for the log, so its rows are only on its runner: the head says nothing, and Compare says where they are. */
export const BeforeRowsOnItsRunner = {
  args: { href: "/reports/21?against=laptop%3A9" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports/compare?report=21&against=laptop%3A9": { ...COMPARED, against: { ...COMPARED.against, task: "laptop:9", runner: "laptop", cut: 600000 }, new: null, gone: null, kept: null, uncounted: null } }) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".rcbody .empty")?.textContent).toMatch(/only on runner laptop/));
    await expect(canvasElement.querySelectorAll(".rcgroup")).toHaveLength(0);
  },
};

/** No machine holds the report compared any more: Compare says so and links back. */
export const BeforeGone = {
  args: { href: "/reports/21?against=laptop%3A3" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports/compare?report=21&against=laptop%3A3": fail(404, { error: "no machine here holds the report of task laptop:3" }) }) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".compare .empty")?.textContent).toMatch(/^No machine here holds the report of task laptop:3 any more/));
    await tap(canvasElement.querySelector('.compare .empty a[href="/reports/21"]'));
    await waitFor(() => expect(canvasElement.querySelector(".report .rhead")).not.toBeNull());
  },
};

/** Compare still read: the reader says so, then draws once its read lands. */
export const CompareLate = {
  args: { href: "/reports/21?against=20" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports/compare?report=21&against=20": late(COMPARED) }) },
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector(".compare .rbar")).not.toBeNull());
    await expect(canvasElement.querySelectorAll(".rcgroup")).toHaveLength(0);
    server.release();
    await waitFor(() => expect(canvasElement.querySelectorAll(".rcgroup")).toHaveLength(3));
  },
};

/** Compare's read failed: the page says why. */
export const CompareFailed = {
  args: { href: "/reports/21?against=20" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports/compare?report=21&against=20": fail(500, { error: "the daemon is restarting" }) }) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".compare .pagestate[role=alert]")).not.toBeNull());
  },
};

/** The side column at 768 px folds away; the head's words stay. */
export const Tablet = {
  globals: { viewport: { value: "tablet" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await drawn(canvasElement);
    await waitFor(() => expect(since(canvasElement)).toMatch(/^2 new and 1 gone since /));
    await expect(tags(canvasElement)).toEqual(["ENG-2413", "PRI-63"]);
  },
};
