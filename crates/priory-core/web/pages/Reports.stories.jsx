import { useLayoutEffect, useState } from "react";
import { expect, waitFor } from "storybook/test";
import fixture from "../fixtures/report.json";
import { Framed } from "../.storybook/framed.jsx";
import { holdTimers, later, pressKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { DWELL_MS } from "../marking.js";
import { followLink, history as address } from "../router.js";
import { Reports, reportsKey } from "./Reports.jsx";

// The Reports place as the app draws it: the shelf by day with its week strip, and the reader
// beside it. It follows the router, its links and its keys, as main.jsx and the shortcuts do.
const DAY = 86_400_000;
const local = (ago) => {
  const at = new Date(Date.now() - ago * DAY);
  return `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
};
const put = (ago, hour) => {
  const at = new Date(Date.now() - ago * DAY);
  at.setHours(hour, 8, 0, 0);
  return at.toISOString();
};
const entry = (task, ago, hour, rest = {}) => ({ task, date: local(ago), put: put(ago, hour), greeting: "Good morning", runner: null, key: null, ...rest });
const LOOKOUT = { abbot: { id: "lookout", name: "Lookout" }, trigger: "daily-report", source: "schedule", workflow: "report" };
const BACKUP = { abbot: null, trigger: "nightly-backup-of-the-photo-archive-and-the-customer-database", source: "schedule", workflow: "backup-check" };
const SHELF = [
  entry(21, 0, 5, { headline: "Search caching waits on your pick", line: "CI got faster this week, and two of three picks are made.", series: "trigger/daily-report", writer: LOOKOUT, picks: { open: 2, total: 3 } }),
  entry(20, 1, 5, { headline: "Good morning", series: "trigger/daily-report", writer: LOOKOUT, picks: { open: 0, total: 1 } }),
  entry(17, 9, 6, { greeting: "Last week's numbers", headline: "Last week's numbers" }),
];
// The shelf's other shapes: a schedule's report with no abbot and a long trigger name, a series of
// one report, another runner's abbot, a report by hand, and one whose writer is unknown.
const MIXED = [
  ...SHELF,
  entry(22, 0, 4, { headline: "All three backups ran. The photo archive took twice its usual time.", series: `trigger/${BACKUP.trigger}`, writer: BACKUP, picks: { open: 0, total: 0 } }),
  entry("laptop:4", 2, 8, { headline: "Week 52: the best week since the autumn sale", runner: "laptop", key: "schedule:weekly@x", series: "trigger/weekly", writer: { abbot: { id: "wren", name: "Wren" }, trigger: "weekly", source: "schedule", workflow: "review" }, picks: { open: 3, total: 3 } }),
  entry(23, 1, 9, { headline: "A digest by hand", line: "Asked for once.", writer: { abbot: null, trigger: "cli", source: "cli", workflow: "digest" } }),
];
const MANY = Array.from({ length: 300 }, (_, at) => {
  const shape = MIXED[at % MIXED.length];
  return entry(1000 + at, Math.floor(at / 10), 4 + (at % 10), { ...shape, task: 1000 + at, date: local(Math.floor(at / 10)), put: put(Math.floor(at / 10), 4 + (at % 10)), runner: null });
});
const read = (date) => ({ ...structuredClone(fixture), report: { ...structuredClone(fixture.report), date } });
const routes = (extra = {}) => ({
  "GET /api/reports": { reports: SHELF },
  "GET /api/reports/21": read(local(0)),
  "GET /api/reports/20": read(local(1)),
  "GET /api/reports/17": read(local(9)),
  "GET /api/reports/22": { ...read(local(0)), report: { ...read(local(0)).report, task: 22, headline: MIXED[3].headline, writer: BACKUP, series: MIXED[3].series } },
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
  title: "Reports",
  render: ({ href }) => <Following href={href} />,
  args: { href: "/reports" },
  // Storybook merges a story's parameters into these, so each story names its own server.
  parameters: { layout: "fullscreen" },
};

const current = (canvasElement) => canvasElement.querySelector(".shelf .srow[aria-current=page]")?.getAttribute("href");

/** The shelf at 1280 px: the day's edition beside it, then j, k, a row, the strip's weeks and its days. */
export const Shelf = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    const first = () => canvasElement.querySelector(".wstrip li a")?.getAttribute("href");
    await waitFor(() => expect(current(canvasElement)).toBe("/reports"));
    await waitFor(() => expect(canvasElement.querySelector(".rread .edition h1")).not.toBeNull());
    await expect(canvasElement.querySelectorAll(".wstrip li")).toHaveLength(7);
    await expect(canvasElement.querySelectorAll(".shelf .srow")).toHaveLength(4);
    await pressKey("j");
    await waitFor(() => expect(current(canvasElement)).toBe("/reports/21"));
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    await expect(canvasElement.querySelector(".wstrip [data-step=later]")).toBeNull();
    // On the current week the later arrow is disabled, and looks it.
    await expect(getComputedStyle(canvasElement.querySelector('.wstrip button[aria-label="Later week"]:disabled')).opacity).toBe("0.5");
    await pressKey("j");
    await waitFor(() => expect(current(canvasElement)).toBe("/reports/20"));
    await pressKey("k");
    await waitFor(() => expect(current(canvasElement)).toBe("/reports/21"));
    await tap(canvasElement.querySelector('.shelf .srow[href="/reports/20"]'));
    await waitFor(() => expect(location.pathname).toBe("/reports/20"));
    const thisWeek = first();
    await pressKey("[");
    await waitFor(() => expect(first()).not.toBe(thisWeek));
    await expect(location.pathname).toBe("/reports/20");
    await expect(canvasElement.querySelector(".wstrip [data-step=later]")).not.toBeNull();
    await tap([...canvasElement.querySelectorAll(".wstrip li a")].find((day) => day.getAttribute("href").includes(`day=${local(9)}`)));
    await waitFor(() => expect(canvasElement.querySelectorAll(".shelf .srow")).toHaveLength(1));
    await expect(canvasElement.querySelector(".shelf .srow").getAttribute("href")).toMatch(/^\/reports\/17/);
    await tap(canvasElement.querySelector(".wstrip .wall"));
    await waitFor(() => expect(canvasElement.querySelectorAll(".shelf .srow")).toHaveLength(3));
    await pressKey("]");
    await waitFor(() => expect(first()).toBe(thisWeek));
  },
};

/** The shelf at 768 px, its week's arrows above its seven days. */
export const Tablet = { globals: { viewport: { value: "tablet" } }, parameters: { server: routes() } };

/** The shelf on a phone, a page of its own under the day's edition: a row opens its report, and Back returns to the shelf. */
export const Phone = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector('.shelf .srow[href="/reports/20"]')).not.toBeNull());
    await expect(canvasElement.querySelector(".rread")).toBeNull();
    await expect(canvasElement.querySelector(".edin h1").textContent).not.toBe("");
    await expect(canvasElement.querySelector('.shelf .srow[href="/reports/21"]')).toBeNull();
    await tap(canvasElement.querySelector('.shelf .srow[href="/reports/20"]'));
    await waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
    await tap(canvasElement.querySelector('a[href="/reports"]'));
    await waitFor(() => expect(canvasElement.querySelector(".shelf")).not.toBeNull());
  },
};

/** A report still read: the reader says so beside the shelf, then draws once its read lands. */
export const LateReader = {
  args: { href: "/reports/21" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports/21": late(read(local(0))) }) },
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(current(canvasElement)).toBe("/reports/21"));
    await expect(canvasElement.querySelector(".rread .rdate")).toBeNull();
    server.release();
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
  },
};

/** The shelf's read failed: the page says why, with no rows and no reader. */
export const Failed = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports": fail(500, { error: "the daemon is restarting" }) }) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".pagestate[role=alert]")).not.toBeNull());
    await expect(canvasElement.querySelectorAll(".srow")).toHaveLength(0);
  },
};

/** No report yet: the shelf says how a workflow writes one. */
export const Empty = { globals: { viewport: { value: "wide" } }, parameters: { server: { ...routes(), "GET /api/reports": { reports: [] } } } };

const rows = (canvasElement) => [...canvasElement.querySelectorAll(".shelf .srow")];
const sideways = () => document.scrollingElement.scrollWidth > document.scrollingElement.clientWidth;

/** By series at 1280 px: each series once with its writer and days, a day that opens its report, and To pick, which keeps the report open. */
export const BySeries = {
  args: { href: "/reports/21" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports": { reports: MIXED } }) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(current(canvasElement)).toBe("/reports/21"));
    await expect(canvasElement.querySelector('.shelf .srow[href="/reports/22"] .sl3').textContent).toBe(`${BACKUP.trigger}, with backup-check`);
    await expect(canvasElement.querySelector('.shelf .srow[href="/reports/21"] .spicks').textContent).toBe("2 picks open");
    await expect(canvasElement.querySelector('.shelf .srow[href="/reports/17"] .sl3')).toBeNull();
    await tap([...canvasElement.querySelectorAll(".sorder [role=radio]")].find((each) => each.textContent === "By series"));
    await waitFor(() => expect(location.search).toBe("?by=series"));
    await expect(location.pathname).toBe("/reports/21");
    await waitFor(() => expect(canvasElement.querySelectorAll(".sseries")).toHaveLength(3));
    const daily = canvasElement.querySelector(".sseries");
    await expect(daily.querySelector(".skept").textContent).toBe("2 kept");
    await expect(daily.querySelectorAll(".sdays a")).toHaveLength(2);
    await tap(daily.querySelector(".sdays li:first-child a"));
    await waitFor(() => expect(location.pathname).toBe("/reports/20"));
    await expect(location.search).toBe("?by=series");
    await waitFor(() => expect(canvasElement.querySelector(".sdays a[aria-current=true]")?.getAttribute("href")).toBe("/reports/20?by=series"));
    await tap(canvasElement.querySelector('.views a[href*="show=pick"]'));
    await waitFor(() => expect(canvasElement.querySelectorAll(".sseries")).toHaveLength(2));
    await expect(location.pathname).toBe("/reports/20");
    await expect(canvasElement.querySelector('.views a[aria-current="true"]').textContent).toBe("To pick2");
    await pressKey("j");
    await waitFor(() => expect(location.pathname).toBe("/reports/laptop%3A4"));
    await tap([...canvasElement.querySelectorAll(".sorder [role=radio]")].find((each) => each.textContent === "By day"));
    await waitFor(() => expect(location.search).toBe("?show=pick"));
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(2));
  },
};

/** A report no abbot wrote: the reader names its schedule and workflow, links its task, and offers no talk. */
export const ScheduleReport = {
  args: { href: "/reports/22" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports": { reports: MIXED } }) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".rread .rwriter")).not.toBeNull());
    const line = canvasElement.querySelector(".rread .rwriter");
    await expect(line.textContent).toBe(`A schedule wrote this: ${BACKUP.trigger}, with the workflow backup-check. No abbot, so no talk about it. Open its task`);
    await expect(line.querySelector("a").getAttribute("href")).toBe("/tasks/22");
    await expect([...canvasElement.querySelectorAll(".rread a, .rread button")].some((each) => /^Ask\b|Talk/.test(each.textContent))).toBe(false);
  },
};

/** To pick on a phone: the filter keeps the rows with open picks, and a report's back link returns to it. */
export const PhoneToPick = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes({ "GET /api/reports": { reports: MIXED } }) },
  play: async ({ canvasElement }) => {
    // Today's two reports are the edition's cards, so the shelf under it leaves their rows out.
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(MIXED.length - 2));
    await tap(canvasElement.querySelector('.views a[href="/reports?show=pick"]'));
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(2));
    await expect(sideways()).toBe(false);
    await tap(canvasElement.querySelector('.shelf .srow[href="/reports/21?show=pick"]'));
    await waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
    await tap(canvasElement.querySelector('a[href="/reports?show=pick"]'));
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(2));
  },
};

/** The shelf read late: no filter or order before it lands, then the filter and the order work on what lands. */
export const LateShelf = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports": late({ reports: MIXED }) }) },
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector(".list")).not.toBeNull());
    await expect(canvasElement.querySelector(".views, .sorder")).toBeNull();
    server.release();
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(MIXED.length + 1));
    await tap(canvasElement.querySelector('.views a[href*="show=pick"]'));
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(2));
  },
};

/** 300 reports by series on a phone: every series once, and nothing scrolls sideways. */
export const ManyBySeries = {
  args: { href: "/reports?by=series" },
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes({ "GET /api/reports": { reports: MANY } }) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelectorAll(".sseries")).toHaveLength(3));
    await expect(canvasElement.querySelector(".sseries .sdays").children).toHaveLength(7);
    await expect(sideways()).toBe(false);
  },
};

/** 300 reports by day at 1280 px. */
export const Many = { globals: { viewport: { value: "wide" } }, parameters: { server: routes({ "GET /api/reports": { reports: MANY } }) } };

/** Every shape of row by day: faces, a schedule's clock, a long trigger, another runner, open picks. */
export const Writers = { args: { href: "/reports" }, globals: { viewport: { value: "wide" } }, parameters: { server: routes({ "GET /api/reports": { reports: MIXED } }) } };

/** The same reports by series. */
export const Series = { args: { href: "/reports?by=series" }, globals: { viewport: { value: "wide" } }, parameters: { server: routes({ "GET /api/reports": { reports: MIXED } }) } };

const frames = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
// A phone that opens a row deep in a long shelf, then Back, finds that row where it left it.
const keepsPlace = (href) => ({
  args: { href },
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes({ "GET /api/reports": { reports: MANY } }) },
  play: async ({ canvasElement }) => {
    const scroller = () => canvasElement.querySelector(".shelf")?.closest(".scroll");
    await waitFor(() => expect(rows(canvasElement).length).toBeGreaterThan(100));
    scroller().scrollTop = 7200;
    await frames();
    await frames();
    const top = scroller().getBoundingClientRect().top;
    const row = rows(canvasElement).find((each) => each.getBoundingClientRect().top > top + 150);
    const link = row.getAttribute("href");
    const was = row.getBoundingClientRect().top;
    await tap(row);
    await waitFor(() => expect(canvasElement.querySelector(".shelf")).toBeNull());
    await tap(canvasElement.querySelector(`a[href="${href}"]`));
    await waitFor(() => expect(canvasElement.querySelector(`.shelf .srow[href="${link}"]`)).not.toBeNull());
    await frames();
    await frames();
    const back = canvasElement.querySelector(`.shelf .srow[href="${link}"]`).getBoundingClientRect().top;
    await expect(Math.abs(back - was)).toBeLessThan(2);
  },
});

/** 300 reports by day on a phone: a row opened deep in the shelf is where it was after Back. */
export const PhoneKeepsPlace = keepsPlace("/reports");

/** The same by series, among the one-off reports under the series. */
export const PhoneKeepsPlaceBySeries = keepsPlace("/reports?by=series");

const TO_PICK = MIXED.filter((report) => report.picks?.open);
const agreed = (task) => MIXED.map((report) => (report.task === task ? { ...report, picks: { open: 0, total: report.picks.total } } : report));

/** At To pick with no report named, agreeing the open report's last pick keeps it in the reader, and j and k start from it. */
export const PickKeepsReader = {
  args: { href: "/reports?show=pick" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports": [{ reports: MIXED }, { reports: agreed(21) }] }) },
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(TO_PICK.length));
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    server.refresh();
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(TO_PICK.length - 1));
    await frames();
    await expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull();
    await expect(server.sent.some((request) => request.path.startsWith("/api/reports/laptop"))).toBe(false);
    await pressKey("j");
    await waitFor(() => expect(location.pathname).toBe("/reports/laptop%3A4"));
  },
};

/** At today's list a newer report lands during the read: its row shows, and the reader stays. */
export const NewerKeepsReader = {
  args: { href: `/reports?day=${local(0)}` },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes({ "GET /api/reports": [{ reports: MIXED }, { reports: [entry(24, 0, 23, { headline: "A newer report" }), ...MIXED] }] }) },
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    server.refresh();
    await waitFor(() => expect(canvasElement.querySelector('.shelf .srow[href^="/reports/24"]')).not.toBeNull());
    await frames();
    await expect(server.sent.some((request) => request.path === "/api/reports/24")).toBe(false);
    await expect(canvasElement.querySelector(".shelf .srow[aria-current=page]").getAttribute("href")).toBe(`/reports/21?day=${local(0)}`);
  },
};

// Read state on a server of its own: the reports 20 and 17 were read before, and a read the page
// sends lands in the next list, unless its reply failed.
function reading(answer = "ok") {
  let reads = new Set();
  const isRead = (task) => reads.has(String(task)) || task === 20 || task === 17;
  const listed = () => ({ reports: MIXED.map((report) => (isRead(report.task) ? { ...report, read_at: put(0, 1) } : report)) });
  const reader = (task) => () => ({ ...read(local(0)), report: { ...read(local(0)).report, task, read_at: isRead(task) ? put(0, 1) : null } });
  const took = (request) => {
    reads.add(request.body.report);
    return { ok: `me read the report of task ${request.body.report}` };
  };
  const replies = { ok: took, late: late(took), failed: fail(503, { error: "no priory daemon listens" }) };
  return {
    beforeEach: () => {
      reads = new Set();
      holdTimers();
    },
    parameters: {
      seed: (cache) => cache.setQueryData(["unread"], true),
      server: routes({
        "GET /api/reports": listed,
        "GET /api/reports/21": reader(21),
        "GET /api/reports/22": reader(22),
        "GET /api/reports/23": reader(23),
        "GET /api/reports/laptop:4": reader("laptop:4"),
        "POST /api/reports/read": replies[answer],
      }),
    },
  };
}

const readsSent = (server) => server.sent.filter((request) => request.path === "/api/reports/read").map((request) => request.body.report);
const dotted = (canvasElement) => rows(canvasElement).filter((row) => row.querySelector(".udot")).map((row) => row.getAttribute("href").split("?")[0]);
const chips = (canvasElement) => [...canvasElement.querySelectorAll(".shelf-views a, nav.views a")].map((chip) => chip.textContent);

/**
 * Unread, between All and To pick, with the dot on each unread row and on the place. The report the
 * reader opened by itself stays unread; one the person opens is read once it stayed on screen, and
 * keeps its row while the filter is on.
 */
export const Unread = {
  args: { href: "/reports?show=unread" },
  globals: { viewport: { value: "wide" } },
  ...reading(),
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(4));
    await expect(chips(canvasElement)).toEqual(["All6", "Unread4", "To pick2"]);
    await expect(dotted(canvasElement)).toEqual(["/reports/21", "/reports/22", "/reports/23", "/reports/laptop%3A4"]);
    await expect(canvasElement.querySelector('.places a[href="/reports"] .pdot')).not.toBeNull();
    await expect(canvasElement.querySelector('.places a[href="/reports"]').textContent).toBe("Reports, unread reports");
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    await later(DWELL_MS * 3);
    await expect(readsSent(server)).toEqual([]);
    await tap(canvasElement.querySelector('.shelf .srow[href^="/reports/22"]'));
    await waitFor(() => expect(location.pathname).toBe("/reports/22"));
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    await later(DWELL_MS - 100);
    await expect(readsSent(server)).toEqual([]);
    await later(100);
    await waitFor(() => expect(readsSent(server)).toEqual(["22"]));
    await waitFor(() => expect(dotted(canvasElement)).toEqual(["/reports/21", "/reports/23", "/reports/laptop%3A4"]));
    await expect(rows(canvasElement)).toHaveLength(4);
    await expect(chips(canvasElement)[1]).toBe("Unread3");
    await expect(current(canvasElement)).toBe("/reports/22?show=unread");
  },
};

/** The report the reader opened by itself, in a list with a day named, is read once the person acts in it. */
export const ReadOnceTouched = {
  args: { href: `/reports?day=${local(0)}` },
  globals: { viewport: { value: "wide" } },
  ...reading(),
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    await later(DWELL_MS * 3);
    await expect(readsSent(server)).toEqual([]);
    await tap(canvasElement.querySelector(".rread .rdate"));
    await later(DWELL_MS);
    await waitFor(() => expect(readsSent(server)).toEqual(["21"]));
  },
};

/** Reports that flash by under j stay unread: only the one it stops on is read. */
export const FlashedByStayUnread = {
  args: { href: "/reports/21" },
  globals: { viewport: { value: "wide" } },
  ...reading(),
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    for (const next of ["/reports/22", "/reports/23", "/reports/20", "/reports/laptop%3A4"]) {
      await pressKey("j");
      await waitFor(() => expect(location.pathname).toBe(next));
    }
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    await later(DWELL_MS);
    await waitFor(() => expect(readsSent(server)).toEqual(["laptop:4"]));
    await waitFor(() => expect(dotted(canvasElement)).toEqual(["/reports/21", "/reports/22", "/reports/23"]));
  },
};

/** A late reply: the dot clears at once, and stays clear once the reply lands. */
export const ReadLate = {
  args: { href: "/reports/22" },
  globals: { viewport: { value: "wide" } },
  ...reading("late"),
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    await later(DWELL_MS);
    await waitFor(() => expect(readsSent(server)).toEqual(["22"]));
    await waitFor(() => expect(dotted(canvasElement)).not.toContain("/reports/22"));
    server.release();
    await frames();
    await expect(dotted(canvasElement)).not.toContain("/reports/22");
  },
};

/** A failed reply: the next read of the list puts the dot back, since the server kept it unread. */
export const ReadFailed = {
  args: { href: "/reports/22" },
  globals: { viewport: { value: "wide" } },
  ...reading("failed"),
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    await later(DWELL_MS);
    await waitFor(() => expect(readsSent(server)).toEqual(["22"]));
    await waitFor(() => expect(dotted(canvasElement)).toContain("/reports/22"));
  },
};

/** On a phone the bar's Reports carries the dot, and the chips sit under the title. */
export const PhoneUnread = {
  args: { href: "/reports?show=unread" },
  globals: { viewport: { value: "phone" } },
  ...reading(),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rows(canvasElement)).toHaveLength(4));
    await expect(canvasElement.querySelector('.tabbar a[href="/reports"] .pdot')).not.toBeNull();
  },
};

// The day's edition, on Tue 29 Dec 2026 by the browser's own clock, as the approved design draws it.
const clockAt = (day, hour, minute) => new Date(2026, 11, day, hour, minute).getTime();
const putAt = (day, hour, minute) => new Date(clockAt(day, hour, minute)).toISOString();
const dated = (day) => `2026-12-${String(day).padStart(2, "0")}`;
const LARK = { abbot: { id: "lark", name: "Lark" }, trigger: "morning-briefing", source: "schedule", workflow: "briefing" };
const TALLY = { abbot: { id: "tally", name: "Tally" }, trigger: "stock-check", source: "schedule", workflow: "stock" };
const NIGHTLY = { abbot: null, trigger: "backup-check", source: "schedule", workflow: "backup-check" };
const paper = (task, day, [hour, minute], writer, headline, rest = {}) => ({
  task, date: dated(day), put: putAt(day, hour, minute), greeting: "Good morning", headline, line: null, runner: null, key: null,
  series: `trigger/${writer.trigger}`, writer, picks: { open: 0, total: 0 }, read_at: null, ...rest,
});
const EARLIER = [
  paper(30, 28, [8, 6], { ...LARK, trigger: "weekly-review" }, "Week 52: the best week since the autumn sale, on four working days.", { line: "240 orders for $13,420. Returns fell to 3.1%.", picks: { open: 3, total: 3 } }),
  paper(29, 28, [7, 2], LARK, "Good morning. A slow weekend, and the supplier moved a price.", { line: "35 orders, $2,070.", picks: { open: 1, total: 1 }, read_at: putAt(28, 9, 0) }),
  paper(28, 28, [6, 33], TALLY, "Three items run low after the weekend.", { read_at: putAt(28, 9, 0) }),
  paper(27, 28, [4, 9], NIGHTLY, "All three backups ran.", { read_at: putAt(28, 9, 0) }),
];
const MORNING = [
  paper(40, 29, [7, 2], LARK, "Good morning. A calm night for orders, a loud one for the old checkout page.", { line: "41 orders, $2,318. 14 card errors, all on the old checkout page.", picks: { open: 4, total: 5 } }),
  paper(39, 29, [6, 34], TALLY, "Four items run low. Blue glaze is the urgent one.", { line: "6 tins left, about 5 days. The reorder of 40 is on its way." }),
  paper(38, 29, [4, 12], NIGHTLY, "All three backups ran. The photo archive took twice its usual time."),
  ...EARLIER,
];
const opened = (reports) => reports.map((report) => ({ ...report, read_at: report.read_at ?? putAt(29, 8, 0) }));
const slot = (day, hour, minute) => new Date(clockAt(day, hour, minute)).toISOString();
const DUE = {
  paused: false, revision: 1,
  due: [
    { series: "trigger/backup-check", trigger: "backup-check", workflow: "backup-check", abbot: null, next: slot(30, 4, 0), last: { at: slot(29, 4, 0), state: "late", task: null, runner: null, reason: null } },
    { series: "trigger/stock-check", trigger: "stock-check", workflow: "stock", abbot: TALLY.abbot, next: slot(29, 6, 30), last: { at: slot(28, 6, 30), state: "written", task: 28 } },
    { series: "trigger/morning-briefing", trigger: "morning-briefing", workflow: "briefing", abbot: LARK.abbot, next: slot(29, 7, 0), last: { at: slot(28, 7, 0), state: "written", task: 29 } },
  ],
};
// Each schedule wrote this morning.
const MORNING_DUE = { ...DUE, due: DUE.due.map((entry, at) => {
  const [hour, minute] = [[4, 0], [6, 30], [7, 0]][at];
  return { ...entry, next: slot(30, hour, minute), last: { at: slot(29, hour, minute), state: "written", task: [38, 39, 40][at] } };
}) };
const EVENING_DUE = { ...DUE, due: [{ ...DUE.due[2], next: slot(30, 7, 0), last: { at: slot(29, 7, 0), state: "written", task: 40 } }] };
// The browser's clock starts at `at` and runs on from there, so waits still end.
// It goes back after the story, since the stories of other files share the browser.
const clockFrom = (at) => () => {
  const real = Date.now();
  const start = Date.now;
  Date.now = () => at + (start() - real);
  return () => {
    Date.now = start;
  };
};
const edition = (at, reports, due = MORNING_DUE, viewport = "wide") => ({
  beforeEach: clockFrom(at),
  globals: { viewport: { value: viewport } },
  parameters: {
    server: routes({
      "GET /api/reports": { reports },
      "GET /api/reports/due": due,
      "GET /api/reports/40": { ...read(dated(29)), report: { ...read(dated(29)).report, task: 40 } },
      "GET /api/abbots": { abbots: [{ id: "lark", name: "Lark", avatar: null }, { id: "tally", name: "Tally", avatar: null }] },
    }),
  },
});
const said = (canvasElement) => canvasElement.querySelector(".edition .ed-say")?.textContent;
const cardsOf = (canvasElement, id) => [...canvasElement.querySelectorAll(`#${id} ~ .ecards h3`)].map((card) => card.textContent);

/** The morning at 1280 px: picks first with Monday's still open, then to read, and a card opens its report with no read sent. */
export const EditionMorning = {
  ...edition(clockAt(29, 7, 48), MORNING),
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector(".rread .edition h1")?.textContent).toBe("This morning"));
    await expect(canvasElement.querySelector(".edition .ed-date").textContent).toBe("Tue 29 Dec, 07:48");
    await expect(said(canvasElement)).toBe("3 reports since midnight. 1 wants your picks. 1 from Monday is still open.");
    await expect(cardsOf(canvasElement, "edition-want")).toEqual([MORNING[0].headline, EARLIER[0].headline]);
    await expect(cardsOf(canvasElement, "edition-read")).toEqual([MORNING[1].headline, MORNING[2].headline]);
    await expect(canvasElement.querySelectorAll(".rcard .udot")).toHaveLength(4);
    await expect(current(canvasElement)).toBe("/reports");
    await expect(canvasElement.querySelector(".srow-edition .sl1 b").textContent).toBe("This morning");
    await later(DWELL_MS * 2);
    await expect(server.sent.some((request) => request.path === "/api/reports/read")).toBe(false);
    await tap(canvasElement.querySelector('.rcard a[href="/reports/40"]'));
    await waitFor(() => expect(location.pathname).toBe("/reports/40"));
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    await pressKey("k");
    await waitFor(() => expect(location.pathname).toBe("/reports"));
    await waitFor(() => expect(canvasElement.querySelector(".rread .edition h1")).not.toBeNull());
  },
};

/** Every report of the morning opened: the sentence says so, and the rest is Also today. */
export const EditionAllRead = {
  ...edition(clockAt(29, 9, 10), opened(MORNING)),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(said(canvasElement)).toBe("3 reports since midnight, and you opened each of them. 1 wants your picks. 1 from Monday is still open."));
    await expect(canvasElement.querySelector("#edition-read").textContent).toBe("Also today2");
    await expect(canvasElement.querySelectorAll(".rcard .udot")).toHaveLength(0);
  },
};

/** The evening on a phone: its own words, and when the one with picks comes next. */
export const EditionEvening = {
  ...edition(clockAt(29, 19, 40), opened(MORNING).filter((report) => report.task !== 30), EVENING_DUE, "phone"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".edin h1")?.textContent).toBe("This evening"));
    await expect(said(canvasElement)).toBe("The day wrote 3 reports, and you opened each of them. The Morning briefing still holds 4 open picks. The next one is due at 07:00 tomorrow.");
    await expect(canvasElement.querySelector(".band.earlier").textContent).toBe("Every report");
    await expect(canvasElement.querySelector('.shelf .srow[href="/reports/40"]')).toBeNull();
    await expect(canvasElement.querySelector('.shelf .srow[href="/reports/29"]')).not.toBeNull();
    await expect(sideways()).toBe(false);
  },
};

/** An empty day at 1280 px: what is due and when, the late backup with no known cause, then yesterday's reports picks first. */
export const EditionEmptyDay = {
  ...edition(clockAt(29, 6, 12), EARLIER, DUE),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelectorAll(".edition .due li")).toHaveLength(3));
    await expect(canvasElement.querySelector(".edition h1").textContent).toBe("Nothing written yet today");
    await expect(said(canvasElement)).toBe("No report since midnight. Three are due today:");
    await expect([...canvasElement.querySelectorAll(".edition .due li")].map((item) => item.textContent)).toEqual([
      "Backup checkDue at 04:00, late by 2 h 12 min. No run of it is recorded here, so the cause is not known.",
      "Stock checkDue at 06:30, in 18 min.",
      "Morning briefingDue at 07:00, in 48 min.",
    ]);
    await expect(canvasElement.querySelector("#edition-earlier").textContent).toBe("Yesterday, Mon 28 Dec4");
    await expect(canvasElement.querySelector(".srow-edition .sl1 b").textContent).toBe("Today");
  },
};

/** The empty day on a phone, the edition first in the shelf's scroll. */
export const PhoneEditionEmptyDay = { ...edition(clockAt(29, 6, 12), EARLIER, DUE, "phone") };

/** The morning at 768 px. */
export const TabletEdition = { ...edition(clockAt(29, 7, 48), MORNING, MORNING_DUE, "tablet") };

/** The morning on a phone: the chips, the edition, then Every report and the week strip. */
export const PhoneEdition = {
  ...edition(clockAt(29, 7, 48), MORNING, MORNING_DUE, "phone"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".edin h1")?.textContent).toBe("This morning"));
    const order = [".shead .views", ".edin", ".band.earlier", ".wstrip"].map((part) => canvasElement.querySelector(part).getBoundingClientRect().top);
    await expect([...order].sort((a, b) => a - b)).toEqual(order);
    await expect(rows(canvasElement).map((row) => row.getAttribute("href"))).toEqual(["/reports/30", "/reports/29", "/reports/28", "/reports/27"]);
    await expect(sideways()).toBe(false);
  },
};

/** A factory that never wrote a report. */
export const EditionNothingYet = {
  ...edition(clockAt(29, 7, 48), []),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".rread .edition h1")?.textContent).toBe("No report yet"));
    await expect(canvasElement.querySelector(".srow-edition")).toBeNull();
  },
};

/** The due read failed: the empty day says it cannot know what is due, and still shows yesterday's reports. */
export const EditionDueFailed = {
  ...edition(clockAt(29, 6, 12), EARLIER, fail(500, { error: "the daemon is restarting" })),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(said(canvasElement)).toBe("No report since midnight. What is due is not known here."));
    await expect(canvasElement.querySelectorAll(".edition .due li")).toHaveLength(0);
    await expect(canvasElement.querySelectorAll("#edition-earlier ~ .ecards li")).toHaveLength(4);
  },
};

/** The due read late: no words on what is due until it lands, then the list. */
export const EditionDueLate = {
  ...edition(clockAt(29, 6, 12), EARLIER, late(DUE)),
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(said(canvasElement)).toBe("No report since midnight."));
    server.release();
    await waitFor(() => expect(canvasElement.querySelectorAll(".edition .due li")).toHaveLength(3));
  },
};
