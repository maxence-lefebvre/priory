import { expect, waitFor } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { fail, late } from "../.storybook/server.js";
import { holdTimers, later, pressKey, tap } from "../.storybook/hands.js";
import { useShortcuts } from "../hooks/useShortcuts.js";
import { session } from "../session.js";
import { UsageRow, UsageSheet } from "./UsageMeters.jsx";

const minutes = (count) => new Date(Date.now() + count * 60_000).toISOString();
const WEEKDAYS = { ceiling: 60, when: "mon-fri 08:00-18:00 Europe/Paris", applies: true };
const five = (more) => ({ window: "five_hour", used: 46, at: minutes(-2), resets_at: minutes(130), pace: 52, cap: null, state: "fresh", ...more });
const seven = (more) => ({ window: "seven_day", used: 40, at: minutes(-2), resets_at: minutes(3 * 24 * 60), pace: 45, cap: WEEKDAYS, state: "fresh", ...more });
const read = (...windows) => ({ accounts: [{ account: "default", api: false, windows }] });

const READS = {
  under: read(five(), seven()),
  near: read(five(), seven({ used: 54, pace: 49.5 })),
  at: read(five({ used: 71 }), seven({ used: 61, pace: 49.5 })),
  stale: read(five({ state: "stale", at: minutes(-40) }), seven({ state: "stale", at: minutes(-40) })),
  staleNoCap: read(five({ state: "stale", at: minutes(-40) }), seven({ cap: null })),
  none: read(five({ used: null, at: null, resets_at: null, pace: null, state: "none" }), seven({ used: null, at: null, resets_at: null, pace: null, state: "none" })),
  idle: read(five(), seven({ used: 58, pace: 60, cap: { ...WEEKDAYS, applies: false } })),
  api: { accounts: [{ account: "default", api: true, windows: [] }] },
};

// The keys, as the app listens for them while signed in.
const Keys = () => {
  useShortcuts({ ask: null }, "/", null);
  return null;
};

const Page = ({ row = false }) => (
  <Framed href="/"><div className="list page">{row ? <div className="turns brief"><UsageRow /></div> : null}</div><UsageSheet /><Keys /></Framed>
);

const seeded = (body) => ({ seed: (cache) => cache.setQueryData(["usage"], body) });
const dialog = () => document.getElementById("usage");
const button = (canvas) => canvas.querySelector("button.usage");

export default {
  title: "Plan usage",
  render: () => <Page />,
  parameters: { layout: "fullscreen" },
  globals: { viewport: { value: "desktop" } },
};

/** Both windows under: no word, the 7-day cap line and hatch, the pace ticks. */
export const Under = { parameters: seeded(READS.under), play: async ({ canvasElement }) => {
  await expect(button(canvasElement)).toHaveAccessibleName(/5h\s*46%\s*7d\s*40%\s*, plan usage: open the detail$/);
  await expect(canvasElement.querySelector(".usage em")).toBeNull();
} };

/** The 7-day reading within 10 points of its cap says Near cap. */
export const Near = { parameters: seeded(READS.near), play: async ({ canvasElement }) => {
  await expect(canvasElement.querySelector(".usage em")).toHaveTextContent("Near cap");
} };

/** At the cap the word is At cap, and the 5-hour window ahead of pace says it only in its detail. */
export const AtCap = { parameters: seeded(READS.at), play: async ({ canvasElement }) => {
  await expect(canvasElement.querySelector(".usage em")).toHaveTextContent("At cap");
} };

/** A stale reading with a cap: the clock's word, a faded fill, and the detail says new runs wait for a fresh one. */
export const Stale = { parameters: seeded(READS.stale), play: async ({ canvasElement }) => {
  await expect(canvasElement.querySelector(".usage em")).toHaveTextContent("Stale");
  await tap(button(canvasElement));
  await waitFor(() => expect(dialog().open).toBe(true));
  await expect(dialog()).toHaveTextContent("As of 40 min ago. New runs wait for a fresh reading.");
} };

/** A stale reading with no cap holds nothing, so it says only how old it is. */
export const StaleWithNoCap = { parameters: seeded(READS.staleNoCap) };

/** No reading yet: a dashed track and "none", never 0%. */
export const NoReading = { parameters: seeded(READS.none), play: async ({ canvasElement }) => {
  await expect(canvasElement.querySelector(".usage em")).toHaveTextContent("No reading");
  await expect(button(canvasElement).querySelectorAll(".meter.m-none")).toHaveLength(2);
  await expect(button(canvasElement)).toHaveTextContent("none");
  await expect(button(canvasElement)).not.toHaveTextContent("0%");
} };

/** A cap whose hours do not hold now draws no line, and the detail says so. */
export const CapNotNow = { parameters: seeded(READS.idle) };

/** An account billed by use has no window. */
export const BilledByUse = { parameters: seeded(READS.api) };

/** A press opens the detail with its focus on the title, Esc closes it and gives the focus back. */
export const DetailByPress = {
  parameters: seeded(READS.near),
  play: async ({ canvasElement }) => {
    await tap(button(canvasElement));
    await waitFor(() => expect(dialog().open).toBe(true));
    await expect(document.activeElement).toBe(document.getElementById("usage-title"));
    await expect(dialog()).toHaveTextContent("4.5 points ahead of an even spend. 6 points left before new runs wait at the cap of 60% (mon-fri 08:00-18:00 Europe/Paris).");
    await pressKey("Escape");
    await waitFor(() => expect(dialog().open).toBe(false));
    await expect(document.activeElement).toBe(button(canvasElement));
  },
};

/** U opens the same detail by keyboard alone. */
export const DetailByKey = {
  parameters: seeded(READS.at),
  play: async () => {
    document.body.focus();
    await pressKey("u");
    await waitFor(() => expect(dialog().open).toBe(true));
    await expect(dialog()).toHaveTextContent("New runs wait: the reading is at the cap of 60%");
    await pressKey("Escape");
  },
};

/** Under 1024 px the meters are one row of the list; a double tap on it leaves the sheet open. */
export const RowOnAPhone = {
  render: () => <Page row />,
  parameters: seeded(READS.near),
  globals: { viewport: { value: "phone" } },
  beforeEach: () => holdTimers(),
  play: async ({ canvasElement }) => {
    const row = canvasElement.querySelector(".usagerow button");
    await expect(row).toHaveTextContent("Plan usage 7d 54%");
    await expect(row).toHaveTextContent("Near cap, new runs wait at 60%");
    await tap(row);
    await waitFor(() => expect(dialog().open).toBe(true));
    await tap(row);
    await expect(dialog().open).toBe(true);
    await later(600);
    await tap(document.querySelector('[data-action="usage-close"]'));
    await waitFor(() => expect(dialog().open).toBe(false));
  },
};

/** Offline, the detail keeps the last reading and says it is not read again. */
export const Offline = {
  parameters: seeded(READS.under),
  play: async ({ canvasElement }) => {
    session.set({ ...session.get(), failed: "the server did not answer" });
    await tap(button(canvasElement));
    await waitFor(() => expect(dialog().open).toBe(true));
    await expect(dialog()).toHaveTextContent("as of 2 min ago. Not read again while the connection is lost.");
    await pressKey("Escape");
  },
};

/** A late read draws nothing until it lands, so no meter is drawn from a guess. */
export const LateRead = {
  parameters: { server: { "/api/usage": late(READS.near) } },
  play: async ({ canvasElement, server }) => {
    await expect(button(canvasElement)).toBeNull();
    server.release();
    await waitFor(() => expect(button(canvasElement)).not.toBeNull());
  },
};

/** A failed first read draws no meter, and the top bar keeps its place. */
export const FailedRead = {
  parameters: { server: { "/api/usage": fail(500) } },
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(server.sent.some((sent) => sent.path === "/api/usage")).toBe(true));
    await expect(button(canvasElement)).toBeNull();
    await expect(canvasElement.querySelector(".wtop .srchbtn")).not.toBeNull();
  },
};
