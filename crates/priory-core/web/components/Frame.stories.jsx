import { expect, waitFor } from "storybook/test";
import { Framed, seedAvatar, seedOrder } from "../.storybook/framed.jsx";
import { tap } from "../.storybook/hands.js";
import { pick } from "../appearance.js";
import { AVATAR_SVG, RAIL } from "../pages/abbot-fixtures.js";

export default {
  title: "Frame",
  parameters: { layout: "fullscreen" },
};

/** The rail with three abbots: one with an avatar, one whose avatar does not draw, one with none. */
export const ThreeAbbots = {
  render: () => <Framed href="/abbots/bonjour" abbots={RAIL}><div className="list page" /></Framed>,
  parameters: {
    seed: (cache) => {
      seedAvatar(cache, RAIL[0].avatar, AVATAR_SVG);
      seedAvatar(cache, RAIL[1].avatar, "not an image");
    },
  },
};

/** The rail in the order the person saved: Scribe first, then Bonjour, then Lookout. */
export const AbbotsInSavedOrder = {
  render: () => <Framed href="/abbots/scribe" abbots={RAIL}><div className="list page" /></Framed>,
  parameters: {
    seed: (cache) => {
      seedAvatar(cache, RAIL[0].avatar, AVATAR_SVG);
      seedOrder(cache, ["scribe", "bonjour", "lookout"]);
    },
  },
};

/** Appearance pins the mode through pick(): the top bar's button shows the other mode at once, and its first press flips it back. */
export const ModeFollowsAppearance = {
  render: () => <Framed href="/"><div className="list page" /></Framed>,
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement }) => {
    const button = () => canvasElement.querySelector('[data-action="mode"]');
    const before = document.documentElement.dataset.mode;
    try {
      pick("mode", "dark");
      await waitFor(() => expect(button()).toHaveAccessibleName("Use light mode"));
      pick("mode", "light");
      await waitFor(() => expect(button()).toHaveAccessibleName("Use dark mode"));
      await tap(button());
      await waitFor(() => expect(document.documentElement.dataset.mode).toBe("dark"));
      await expect(button()).toHaveAccessibleName("Use light mode");
    } finally {
      pick("mode", before);
    }
  },
};
