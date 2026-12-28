import { useLayoutEffect, useState } from "react";
import { expect, waitFor, within } from "storybook/test";
import { Framed, seedAvatar } from "../.storybook/framed.jsx";
import { holdTimers, later, stopClock, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { ARM_MS } from "../asks.js";
import { keyOf } from "../queries.js";
import { abbotOwners } from "../reads/abbots.js";
import { session } from "../session.js";
import { AVATAR_SVG, RAIL } from "./abbot-fixtures.js";
import { push } from "./Notifications.jsx";
import { pilot } from "./Desk.jsx";
import { Settings } from "./Settings.jsx";

// Settings over seeded reads: one machine, two workflows, three journals of which one is an abbot's,
// and a memory candidate waiting.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const step = (id) => ({ id, kind: "reversible", decides: "model", edges: [] });
const task = (id, key, state, workflow, more = {}) => ({ id, key, state, workflow, step: "implement", since: ago(30), title: key, ...more });
const TASKS = [task(1, "ENG-212", "running", "implement"), task(2, "ENG-213", "blocked", "implement", { turn: { party: "you", why: "Tests failed" } }), task(3, "ENG-214", "running", "review")];
const ELSEWHERE = [
  task(null, "ENG-301", "running", "implement", { runner: "desktop", last_seen: ago(1) }),
  task(null, "ENG-302", "running", "review", { runner: "laptop", last_seen: ago(95) }),
];
const FLOWS = { workflows: [{ name: "implement", steps: ["plan", "implement", "review", "merge"].map(step) }, { name: "review", steps: ["read", "comment"].map(step) }], paths: [], irreversible: [] };
const JOURNALS = { journals: [
  { trigger: "abbot-lookout", summary: "**40 lines** of the morning report read; 3 picks left open" },
  { trigger: "weekly-retro", summary: "Ranked 5 fixes; the CI cache first" },
  { trigger: "nightly-dependency-upgrade-across-every-repository-of-the-factory", summary: "Bumped 12 packages, held vite at 7.2 because its plugin API changed" },
] };
const CANDIDATE = { id: "c1", name: "release-day", description: "When releases go out. Read it before you plan or merge a change near a release.", replaces: true, task: "ENG-7", text: "Releases go out on Tuesdays." };
const PILOT = { window: 3, since: ago(120), until: new Date(Date.now() + 4 * 3600_000).toISOString(), level: "high", lanes: [], answered: 4, left: 1 };

const seeded = ({ tasks = TASKS, unheard = [], flows = FLOWS, journals = JOURNALS, candidates = [CANDIDATE], autopilot = null, repos = ["example/shop"], skip = [] } = {}) => (cache) => {
  const data = { desk: { autopilot, items: candidates.length ? [{ kind: "memories", candidates }] : [] }, tasks: { tasks }, queue: { runner: "workstation", unheard }, flows, journals, request: { repos }, views: { factory: "shop", abbots: RAIL } };
  for (const [key, value] of Object.entries(data)) if (!skip.includes(key)) cache.setQueryData(keyOf(key), value);
  seedAvatar(cache, RAIL[0].avatar, AVATAR_SVG);
  cache.setQueryData(abbotOwners(RAIL.map(({ id }) => id)).queryKey, RAIL.map(({ id }) => ({ id, journal: `abbot-${id}`, automations: [], projects: [] })));
};

// A tap lands where a finger would, so the control is scrolled into view first.
const press = async (element) => {
  element.scrollIntoView({ block: "center", behavior: "instant" });
  await tap(element);
};

// A tap on a link of Settings changes the address, as the app's router does.
const Navigated = ({ start, name }) => {
  const [href, setHref] = useState(start);
  const follow = (event) => {
    const link = event.target.closest("a[href^='/menu']");
    if (!link) return;
    event.preventDefault();
    setHref(link.getAttribute("href"));
  };
  return <div style={{ display: "contents" }} onClickCapture={follow}><Framed href={href} abbots={RAIL} name={name}><Settings /></Framed></div>;
};

// This device's notifications, as a status read would have left them.
const pushed = (status) => () => {
  const kept = push.get();
  push.set({ ...kept, status, kinds: status === "on" ? { ask: true, stopped: true, intake: false, uncertain: true, cap: true, landed: true, stall: false, jam: true } : null });
  return () => push.set(kept);
};

export default {
  title: "Settings",
  component: Settings,
  render: ({ href = "/menu", name }) => <Navigated start={href} name={name} />,
  parameters: { layout: "fullscreen", seed: seeded() },
  globals: { viewport: { value: "desktop" } },
  beforeEach: pushed("off"),
};

/** One machine: every group beside the index, rows of 62 px or more on the white ground. */
export const OneMachine = {
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(page.getByRole("navigation", { name: "Groups of settings" })).toBeVisible();
    const rows = [...canvasElement.ownerDocument.querySelectorAll(".setrow")].filter((row) => row.offsetParent);
    for (const row of rows) await expect(row.getBoundingClientRect().height).toBeGreaterThanOrEqual(62);
    await expect(page.getByText("The machine this page is served from")).toBeVisible();
  },
};

/** The phone's index: a row per group, then Sign out apart; a group opens alone with Back. */
export const PhoneIndex = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await press(page.getByRole("link", { name: /^Factory/ }));
    await waitFor(() => expect(page.getByRole("heading", { level: 1, name: "Factory" })).toBeVisible());
    await expect(page.getByRole("link", { name: "Settings" })).toHaveAttribute("href", "/menu");
    await expect(page.queryByRole("heading", { name: "Appearance" })).toBeNull();
  },
};

/** A group on a phone, scrolled to its end: Workflows' chains wrap under each name. */
export const PhoneGroup = { args: { href: "/menu?group=workflows" }, globals: { viewport: { value: "phone" } } };

const box = (element) => element.getBoundingClientRect();
// Nothing on the page is wider than the screen.
const noSideScroll = async (canvasElement) => {
  const doc = canvasElement.ownerDocument;
  await expect(doc.documentElement.scrollWidth).toBeLessThanOrEqual(doc.documentElement.clientWidth);
  for (const scroller of doc.querySelectorAll("#storybook-root .scroll")) await expect(scroller.scrollWidth).toBeLessThanOrEqual(scroller.clientWidth);
};

/** Appearance on a phone: a checkbox's label stands beside its box, and Mode's and Theme's controls go under their words, at the left edge. */
export const PhoneAppearance = {
  args: { href: "/menu?group=appearance" },
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await step("the guide's label stands beside its box, its first line level with it", async () => {
      const label = page.getByText(/Start a review's guide/);
      const check = label.closest("label").querySelector("input");
      await expect(box(label).left).toBeGreaterThanOrEqual(box(check).right);
      await expect(Math.abs(box(label).top - box(check).top)).toBeLessThanOrEqual(2);
    });
    await step("Mode's and Theme's controls sit under their words, at the left edge", async () => {
      for (const name of ["Mode", "Theme"]) {
        const row = page.getByText(name, { selector: "b, b > span" }).closest(".setrow");
        const words = box(row.querySelector(".setbody"));
        const control = box(row.querySelector(".setctl"));
        await expect(control.top).toBeGreaterThanOrEqual(words.bottom);
        await expect(Math.abs(control.left - words.left)).toBeLessThanOrEqual(1);
        await expect(words.width).toBeGreaterThanOrEqual(200);
      }
    });
    await step("a short button stays beside its words", async () => {
      await press(page.getByRole("link", { name: "Settings" }));
      const row = (await page.findByRole("button", { name: "Sign out" })).closest(".setrow");
      await expect(box(row.querySelector(".setctl")).top).toBeLessThan(box(row.querySelector(".setbody")).bottom);
    });
  },
};

/** The narrowest phone: every group draws with no sideways scroll, its controls under its words. */
export const Narrowest = {
  args: { href: "/menu?group=appearance" },
  globals: { viewport: { value: "narrowest" } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    for (const group of ["Appearance", "Factory", "Notifications", "Workflows", "Journals", "Memories"]) {
      await press(page.getByRole("link", { name: "Settings" }));
      await press(await page.findByRole("link", { name: new RegExp(`^${group}`) }));
      await waitFor(() => expect(page.getByRole("heading", { level: 1, name: group })).toBeVisible());
      await noSideScroll(canvasElement);
    }
  },
};

/** The phone's list says this device's notifications in words: blocked by the browser here. */
export const PhoneIndexBlocked = {
  globals: { viewport: { value: "phone" } },
  beforeEach: pushed("blocked"),
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(page.getByRole("link", { name: /^Notifications/ })).toHaveTextContent("Blocked by this browser");
    await noSideScroll(canvasElement);
  },
};

/** Three machines: this one, one heard from a minute ago and a laptop away for 95 minutes. */
export const Machines = { args: { href: "/menu?group=factory" }, parameters: { seed: seeded({ tasks: [...TASKS, ...ELSEWHERE], unheard: ["laptop"] }) } };

/** A factory with no workflow says how to add one. */
export const NoWorkflow = { args: { href: "/menu?group=workflows" }, parameters: { seed: seeded({ flows: { workflows: [], paths: [], irreversible: [] } }) } };

/** No journal and no memory candidate wait. */
export const NothingWaits = { args: { href: "/menu?group=journals" }, parameters: { seed: seeded({ journals: { journals: [] }, candidates: [] }) } };

/** The browser blocks notifications for this site: the row says so in words, with no button. */
export const Blocked = { args: { href: "/menu?group=notifications" }, beforeEach: pushed("blocked") };

/** Notifications on: a row per kind the daemon has, each a checkbox. */
export const NotificationsOn = { args: { href: "/menu?group=notifications" }, beforeEach: pushed("on") };

// The page lost the server: the strip says it once, and autopilot's Turn off waits for it.
const Offline = (props) => {
  useLayoutEffect(() => {
    const kept = session.get();
    session.set({ ...kept, failed: "the server did not answer" });
    return () => session.set(kept);
  }, []);
  return <Navigated start={props.href} />;
};

/** Offline: the strip says it once, and Turn off takes no press. */
export const Offline_ = {
  name: "Offline",
  render: () => <Offline href="/menu?group=factory" />,
  parameters: { seed: seeded({ autopilot: PILOT }) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await waitFor(() => expect(page.getAllByText(/Reconnecting|reconnecting/)).toHaveLength(1));
    await expect(page.getByRole("button", { name: "Turn off" })).toHaveAttribute("aria-disabled", "true");
  },
};

/** The workflows, the journals and the tasks could not be read: each group says why, with Retry, and the rest draw. */
export const ReadFailed = {
  parameters: {
    seed: seeded({ skip: ["flows", "journals", "tasks"] }),
    server: { "GET /api/flows": fail(500, { error: "the daemon is restarting" }), "GET /api/journals": fail(500, { error: "the daemon is restarting" }), "GET /api/tasks*": fail(500, { error: "the daemon is restarting" }) },
  },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await waitFor(() => expect(page.getByText(/Could not read the workflows/)).toBeVisible(), { timeout: 8000 });
    await waitFor(() => expect(page.getByText(/Could not read the journals/)).toBeVisible(), { timeout: 8000 });
    await expect(page.getByRole("link", { name: "release-day" })).toBeVisible();
  },
};

/** Another factory: its own name and repositories, read as it serves them. */
export const SecondFactory = { args: { name: "kiln", href: "/menu?group=factory" }, parameters: { seed: seeded({ repos: ["example/kiln", "example/glaze"] }) } };

/** A theme takes effect at once and says so, with Undo for 5 s. */
export const ThemeUndo = {
  args: { href: "/menu?group=appearance" },
  beforeEach: () => {
    const was = document.documentElement.dataset.theme;
    holdTimers();
    return () => { document.documentElement.dataset.theme = was; localStorage.removeItem("priory.theme"); };
  },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    const was = document.documentElement.dataset.theme;
    const next = was === "slate" ? "Ink" : "Slate";
    await step("a theme applies at once and says so", async () => {
      await press(page.getByRole("button", { name: "Choose a theme" }));
      await press(await page.findByRole("radio", { name: next }));
      await expect(document.documentElement.dataset.theme).toBe(next.toLowerCase());
      await expect(page.getByText(`${next}, on this device.`).closest("[role=status]")).not.toBeNull();
    });
    await step("Undo puts the theme before back", async () => {
      // The browser takes a second tap this soon for a double tap, and clicks nothing: a person reads first.
      await new Promise((read) => setTimeout(read, 600));
      await press(page.getByRole("button", { name: "Undo" }));
      await expect(document.documentElement.dataset.theme).toBe(was);
      await expect(page.queryByRole("button", { name: "Undo" })).toBeNull();
    });
  },
};

// Turn off arms, a second press 300 ms on sends, and a late reply says it is under way.
const turnsOff = (reply) => ({
  args: { href: "/menu?group=factory" },
  parameters: { seed: seeded({ autopilot: PILOT }), server: { "POST /api/autopilot/off": reply } },
  beforeEach: () => {
    holdTimers();
    stopClock();
    const kept = pilot.get();
    return () => pilot.set(kept);
  },
});

/** Turn off takes two presses: a double tap only arms it, and the press after sends, with a late reply. */
export const AutopilotOff = {
  ...turnsOff(late({ ok: true })),
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await step("a double tap only arms it", async () => {
      await press(page.getByRole("button", { name: "Turn off" }));
      await tap(page.getByRole("button", { name: /Tap again to turn autopilot off/ }));
      await expect(server.sent.filter((request) => request.method === "POST")).toHaveLength(0);
    });
    await step("the press after sends, and the late reply says it is under way", async () => {
      await later(400);
      await press(page.getByRole("button", { name: /Tap again to turn autopilot off/ }));
      await waitFor(() => expect(server.sent.some((request) => request.path === "/api/autopilot/off")).toBe(true));
      await waitFor(() => expect(page.getByRole("button", { name: "Turning off" })).toBeVisible());
      server.release();
    });
  },
};

/** A refused Turn off says why under its row. */
export const AutopilotOffRefused = {
  ...turnsOff(fail(500, { error: "the daemon is restarting" })),
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await press(page.getByRole("button", { name: "Turn off" }));
    await later(400);
    await press(page.getByRole("button", { name: /Tap again to turn autopilot off/ }));
    await waitFor(() => expect(page.getByText(/Not sent: the daemon is restarting/)).toBeVisible());
  },
};

/** Sign out stands apart and arms on its first press; left alone, it lapses back. */
export const SignOutArms = {
  args: { href: "/menu?group=signout" },
  beforeEach: () => { holdTimers(); },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await press(page.getByRole("button", { name: "Sign out" }));
    await expect(page.getByRole("button", { name: /Tap again to sign out/ })).toBeVisible();
    await later(ARM_MS);
    await waitFor(() => expect(page.getByRole("button", { name: "Sign out" })).toBeVisible());
  },
};
