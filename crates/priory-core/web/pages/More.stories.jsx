import { Framed, seedAvatar, seedOrder } from "../.storybook/framed.jsx";
import { AVATAR_SVG, RAIL } from "./abbot-fixtures.js";
import { More } from "./More.jsx";

const seed = (cache) => {
  seedAvatar(cache, RAIL[0].avatar, AVATAR_SVG);
  seedOrder(cache, ["scribe", "bonjour", "lookout"]);
};

export default {
  title: "More",
  component: More,
  parameters: { layout: "fullscreen", seed },
};

/** The phone's More page, with the abbots in the saved order. */
export const Abbots = { render: () => <Framed href="/more" abbots={RAIL}><More /></Framed> };

/** Edit order: up and down buttons in place of each chevron, the ends disabled, and Done. */
export const EditOrder = { render: () => <Framed href="/more" abbots={RAIL}><More editing /></Framed> };
