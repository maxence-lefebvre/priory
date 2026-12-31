import { expect, waitFor, within } from "storybook/test";
import { tap } from "../.storybook/hands.js";
import DeskMeta, { Busy, All } from "./Desk.stories.jsx";
import WorkMeta, { ByTurn } from "./Work.stories.jsx";
import HistoryMeta, { Night } from "./History.stories.jsx";
import AbbotMeta, { Plan as AbbotWork } from "./Abbot.stories.jsx";
import SettingsMeta, { OneMachine } from "./Settings.stories.jsx";

// The frame around each place, in each theme, at a laptop's 1440 px and a phone's 390 px.
// `web:stories` runs every story light and dark.
const inFrame = (meta, story, theme, viewport, more = {}) => ({
  render: story.render ?? meta.render,
  args: { ...meta.args, ...story.args },
  parameters: { ...meta.parameters, ...story.parameters },
  globals: { theme, viewport: { value: viewport } },
  ...more,
});

export default { title: "Shell", parameters: { layout: "fullscreen" } };

/** The Desk first: the top bar with the four places on a laptop. */
export const DeskCobalt = inFrame(DeskMeta, Busy, "cobalt", "desktop");
/** The Desk on a phone: the bottom bar with Add in the middle. */
export const DeskCobaltPhone = inFrame(DeskMeta, Busy, "cobalt", "phone");
export const DeskGraphite = inFrame(DeskMeta, Busy, "graphite", "desktop");
export const DeskGraphitePhone = inFrame(DeskMeta, Busy, "graphite", "phone");
export const DeskIndigo = inFrame(DeskMeta, Busy, "indigo", "desktop");
export const DeskIndigoPhone = inFrame(DeskMeta, Busy, "indigo", "phone");
export const DeskInk = inFrame(DeskMeta, Busy, "ink", "desktop");
export const DeskInkPhone = inFrame(DeskMeta, Busy, "ink", "phone");
export const DeskParchment = inFrame(DeskMeta, Busy, "parchment", "desktop");
export const DeskParchmentPhone = inFrame(DeskMeta, Busy, "parchment", "phone");
export const DeskAbbey = inFrame(DeskMeta, Busy, "abbey", "desktop");
export const DeskAbbeyPhone = inFrame(DeskMeta, Busy, "abbey", "phone");
export const DeskSlate = inFrame(DeskMeta, Busy, "slate", "desktop");
export const DeskSlatePhone = inFrame(DeskMeta, Busy, "slate", "phone");

/** The Desk's list on a phone: the longest titles wrap inside the frame. */
export const DeskListPhone = inFrame(DeskMeta, All, "cobalt", "phone");
export const Work = inFrame(WorkMeta, ByTurn, "cobalt", "desktop");
export const WorkPhone = inFrame(WorkMeta, ByTurn, "cobalt", "phone");
export const History = inFrame(HistoryMeta, Night, "cobalt", "desktop");
export const HistoryPhone = inFrame(HistoryMeta, Night, "cobalt", "phone");
export const Abbot = inFrame(AbbotMeta, AbbotWork, "cobalt", "desktop");
export const AbbotPhone = inFrame(AbbotMeta, AbbotWork, "cobalt", "phone");
/** Settings: the index beside Appearance, Factory, Notifications, Workflows, Journals, Memories and Sign out. */
export const Settings = inFrame(SettingsMeta, OneMachine, "cobalt", "desktop", { play: undefined });
export const SettingsPhone = inFrame(SettingsMeta, OneMachine, "cobalt", "phone", { play: undefined });

// At 760 px the places sit in the bottom bar, ending with Reports, and Add stays in the top; at 761 px the places move to the top bar.
const navAt = (bottom) => async ({ canvasElement }) => {
  const page = within(canvasElement);
  const places = await page.findByRole("navigation", { name: "Places" });
  await expect(places.classList.contains("tabbar")).toBe(bottom);
  await expect(within(places).queryByRole("button", { name: /Add/ })).toBeNull();
  await expect([...places.querySelectorAll("a")].at(-1).getAttribute("href")).toBe("/reports");
  await expect(canvasElement.ownerDocument.querySelector("[data-action=add-open]")).not.toBeNull();
  await expect(canvasElement.ownerDocument.querySelector(".wtop .places") !== null).toBe(!bottom);
};
export const NavAt760 = inFrame(DeskMeta, Busy, "cobalt", "edge", { play: navAt(true) });
export const NavAt761 = inFrame(DeskMeta, Busy, "cobalt", "past", { play: navAt(false) });

// The Desk offers Cobalt to a person who picked Graphite on this device, once: Try or Close ends it.
const offered = (theme) => () => {
  localStorage.setItem("priory.theme", theme);
  localStorage.removeItem("priory.cobalt");
  document.documentElement.dataset.theme = theme;
  return () => {
    localStorage.removeItem("priory.theme");
    localStorage.removeItem("priory.cobalt");
  };
};
const answers = (button, theme, kept) => async ({ canvasElement }) => {
  const page = within(canvasElement);
  const offer = await page.findByRole("region", { name: "New look" });
  await expect(offer).toHaveTextContent("Priory has a new look, Cobalt.");
  await tap(within(offer).getByRole("button", { name: button }));
  await waitFor(() => expect(page.queryByRole("region", { name: "New look" })).toBeNull());
  await expect(document.documentElement.dataset.theme).toBe(theme);
  await expect([localStorage.getItem("priory.theme"), localStorage.getItem("priory.cobalt")]).toEqual(kept);
};
/** Try Cobalt switches the theme, which Appearance can switch back, and the offer never shows again. */
export const OfferTried = inFrame(DeskMeta, All, "graphite", "desktop", { beforeEach: offered("graphite"), play: answers("Try Cobalt", "cobalt", ["cobalt", "tried"]) });
/** Close keeps the person's theme, and the offer never shows again. */
export const OfferClosed = inFrame(DeskMeta, All, "graphite", "phone", { beforeEach: offered("graphite"), play: answers("Close, keep my theme", "graphite", ["graphite", "closed"]) });
