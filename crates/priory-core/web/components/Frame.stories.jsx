import { Framed, seedAvatar, seedOrder } from "../.storybook/framed.jsx";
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
