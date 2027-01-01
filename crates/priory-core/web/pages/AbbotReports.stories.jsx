import { useLayoutEffect, useState } from "react";
import { expect, waitFor, within } from "storybook/test";
import fixture from "../fixtures/report.json";
import { Framed, seedAvatar } from "../.storybook/framed.jsx";
import { tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { chat } from "../chat.js";
import { keyOf } from "../queries.js";
import { history as address, followLink, hrefOf } from "../router.js";
import { abbot } from "../reads/abbots.js";
import { journalEntries } from "../reads/journals.js";
import { AVATAR_SVG, CHIEF, RAIL, SAID } from "./abbot-fixtures.js";
import { Abbot } from "./Abbot.jsx";

// An abbot's own reports: its Reports view, the newest three beside another view, and one report
// in the reader Reports uses, on the abbot's page. Another runner's report, laptop:7, is the newest.
const AVATAR = RAIL[0].avatar;
const page = (entries) => ({ pages: [{ entries, next: null }], pageParams: [null] });
const seeded = (cache) => {
  cache.setQueryData(abbot("bonjour").queryKey, { ...CHIEF, avatar: AVATAR });
  cache.setQueryData(journalEntries("abbot-bonjour", "said").queryKey, page(SAID));
  cache.setQueryData(journalEntries("abbot-bonjour", "heard").queryKey, page([]));
  cache.setQueryData(keyOf("asks"), { asks: [], bands: [], older: { answered: 0, withdrawn: 0 } });
  chat.set({ drafts: new Map(), sent: new Map([["bonjour", []]]) });
  seedAvatar(cache, AVATAR, AVATAR_SVG);
};

const DAY = 86_400_000;
const local = (ago) => {
  const at = new Date(Date.now() - ago * DAY);
  return `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, "0")}-${String(at.getDate()).padStart(2, "0")}`;
};
const put = (ago) => {
  const at = new Date(Date.now() - ago * DAY);
  at.setHours(7, 2, 0, 0);
  return at.toISOString();
};
const entry = (task, ago, rest = {}) => ({ task, date: local(ago), put: put(ago), greeting: "Good morning", headline: null, line: null, picks: { open: 0, total: 0 }, runner: null, key: null, ...rest });
const OWN = [
  entry("laptop:7", 0, { headline: "A calm night for orders, a loud one for the old checkout page", line: "41 orders, $2,318. 14 card errors, all on the old checkout page.", picks: { open: 4, total: 5 }, runner: "laptop" }),
  entry(23, 1, { headline: "A slow weekend, and the supplier moved a price", picks: { open: 1, total: 3 } }),
  entry(19, 4, { headline: "Orders back to normal after the sale" }),
  entry(15, 7),
];
const routes = (own = { reports: OWN }) => ({
  "GET /api/reports?abbot=bonjour": own,
  "GET /api/reports": { reports: OWN },
  "GET /api/reports/laptop:7": fixture,
  "GET /api/tasks": { tasks: [], older: 0 },
});

// The page following the router, which follows the app's links as main.jsx does.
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

export default {
  title: "Abbot/Reports",
  component: Abbot,
  render: ({ href }) => <Followed href={href} />,
  args: { href: "/abbots/bonjour#reports" },
  parameters: { layout: "fullscreen", seed: seeded },
};

// A card is named by its date first, a link beside the view by its headline.
const NEWEST = /A calm night for orders/;

// A card opens the report on the abbot's page; its back link returns to the Reports view.
const opensAndGoesBack = async (canvasElement, step) => {
  const view = within(canvasElement);
  await step("a card opens its report in the reader, on the abbot's page", async () => {
    const card = (await view.findAllByRole("link", { name: NEWEST }))[0];
    await tap(card);
    await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour?report=laptop%3A7#reports"));
    await waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
    await expect(view.queryByRole("radiogroup", { name: "View" })).toBeNull();
  });
  await step("its back link, named after the abbot, returns to the Reports view", async () => {
    await tap(view.getByRole("link", { name: "Chief" }));
    await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour#reports"));
    await waitFor(() => expect(canvasElement.querySelectorAll(".areport")).toHaveLength(4));
  });
};

/** The Reports view at 1280 px: four cards, newest first, and beside it the plan and wakes, not the reports again. */
export const ReportsView = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes() },
  play: async ({ canvasElement, step }) => {
    await waitFor(() => expect(canvasElement.querySelectorAll(".areport")).toHaveLength(4));
    await expect(canvasElement.querySelector(".aaside .alatestreports")).toBeNull();
    await opensAndGoesBack(canvasElement, step);
  },
};

/** The Reports view at 768 px, where the side column has gone. */
export const ReportsViewOnATablet = { globals: { viewport: { value: "tablet" } }, parameters: { server: routes() } };

/** The Reports view on a phone, where the report takes the screen and Back returns to the list. */
export const ReportsViewOnAPhone = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes() },
  play: ({ canvasElement, step }) => opensAndGoesBack(canvasElement, step),
};

/** Beside Talk at 1280 px: its three newest, then a link to all four. */
export const ReportsBesideTalk = { args: { href: "/abbots/bonjour#talk" }, globals: { viewport: { value: "wide" } }, parameters: { server: routes() } };

/** A report open at 1280 px: the reader in the main column, the directory and the side column kept. */
export const ReportOpen = { args: { href: "/abbots/bonjour?report=laptop%3A7#reports" }, globals: { viewport: { value: "wide" } }, parameters: { server: routes() } };

/** A report open on the abbot's page takes comments the same way: its Comment button turns the mode on. */
export const ReportInCommentMode = {
  args: { href: "/abbots/bonjour?report=laptop%3A7#reports" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes() },
  play: async ({ canvasElement }) => {
    const view = within(canvasElement);
    await tap(await view.findByRole("button", { name: "Comment" }));
    await waitFor(() => expect(view.getByRole("region", { name: "Comment mode" })).not.toBeNull());
    await expect(canvasElement.querySelectorAll(".report .rpart").length).toBeGreaterThan(0);
  },
};

/** A report open on a phone: it takes the screen, under a back link named after the abbot. */
export const ReportOpenOnAPhone = { args: { href: "/abbots/bonjour?report=laptop%3A7#reports" }, globals: { viewport: { value: "phone" } }, parameters: { server: routes() } };

/** From beside Talk: a report opens, is marked there, and "All 4 of its reports" opens the Reports view. */
export const ReportsBesideTalkOpenOne = {
  args: { href: "/abbots/bonjour#talk" },
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes() },
  play: async ({ canvasElement, step }) => {
    // Opening a report draws the page again, so each step finds the column anew.
    const aside = async () => within(await within(canvasElement).findByRole("complementary", { name: "More about Chief" }));
    await step("the newest three, then all of them", async () => {
      await waitFor(() => expect(canvasElement.querySelectorAll(".alatestreports li")).toHaveLength(3));
      await expect((await aside()).getByRole("link", { name: "All 4 of its reports" })).toBeVisible();
    });
    await step("a report opened from there is marked there", async () => {
      await tap((await aside()).getByRole("link", { name: NEWEST }));
      await waitFor(() => expect(canvasElement.querySelector(".report .rdate")).not.toBeNull());
      await waitFor(() => expect(canvasElement.querySelector('.alatestreports a[aria-current="page"]')?.textContent).toMatch(NEWEST));
    });
    await step("all of them opens the Reports view", async () => {
      await tap((await aside()).getByRole("link", { name: "All 4 of its reports" }));
      await waitFor(() => expect(hrefOf(address.location)).toBe("/abbots/bonjour#reports"));
      await waitFor(() => expect(canvasElement.querySelectorAll(".areport")).toHaveLength(4));
    });
  },
};

/** An abbot that wrote none: one line, and no due time, since the server sends none. */
export const NoReportYet = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes({ reports: [] }) },
  play: async ({ canvasElement }) => {
    await within(canvasElement).findByText("Chief has written no report yet.");
  },
};

/** Its reports still read: the view says so, then draws them once the read lands. */
export const ReportsLate = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes(late({ reports: OWN })) },
  play: async ({ canvasElement, server }) => {
    await within(canvasElement).findByText("Loading its reports…");
    await expect(canvasElement.querySelectorAll(".areport")).toHaveLength(0);
    server.release();
    await waitFor(() => expect(canvasElement.querySelectorAll(".areport")).toHaveLength(4));
  },
};

/** Its reports' read failed: the view says why and offers to try again, and the side column says nothing. */
export const ReportsFailed = {
  globals: { viewport: { value: "wide" } },
  parameters: { server: routes([fail(500, { error: "the daemon is restarting" }), { reports: OWN }]) },
  play: async ({ canvasElement }) => {
    const view = within(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".aview .pagestate[role=alert]")).not.toBeNull());
    await tap(view.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(canvasElement.querySelectorAll(".areport")).toHaveLength(4));
  },
};
