import { useLayoutEffect, useState } from "react";
import { expect, waitFor } from "storybook/test";
import fixture from "../fixtures/report.json";
import { Framed } from "../.storybook/framed.jsx";
import { pressKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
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
const SHELF = [
  entry(21, 0, 5, { headline: "Search caching waits on your pick", line: "CI got faster this week, and two of three picks are made." }),
  entry(20, 1, 5),
  entry(17, 9, 6, { greeting: "Last week's numbers" }),
];
const read = (date) => ({ ...structuredClone(fixture), report: { ...structuredClone(fixture.report), date } });
const routes = (extra = {}) => ({
  "GET /api/reports": { reports: SHELF },
  "GET /api/reports/21": read(local(0)),
  "GET /api/reports/20": read(local(1)),
  "GET /api/reports/17": read(local(9)),
  "GET /api/tasks": { tasks: [], older: 0 },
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

/** The shelf at 1280 px: today's report open beside it, then j, k, a row, the strip's weeks and its days. */
export const Shelf = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    const first = () => canvasElement.querySelector(".wstrip li a")?.getAttribute("href");
    await waitFor(() => expect(current(canvasElement)).toBe("/reports/21"));
    await waitFor(() => expect(canvasElement.querySelector(".rread .rdate")).not.toBeNull());
    await expect(canvasElement.querySelectorAll(".wstrip li")).toHaveLength(7);
    await expect(canvasElement.querySelectorAll(".shelf .srow")).toHaveLength(3);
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

/** The shelf on a phone, a page of its own: a row opens its report, and Back returns to the shelf. */
export const Phone = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector('.shelf .srow[href="/reports/20"]')).not.toBeNull());
    await expect(canvasElement.querySelector(".rread")).toBeNull();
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
