import { Framed, seedAvatar, seedOrder } from "../.storybook/framed.jsx";
import { AVATAR_SVG, RAIL } from "./abbot-fixtures.js";
import { abbotOwners } from "../reads/abbots.js";
import { Menu } from "./Menu.jsx";

const JOURNALS = [
  { trigger: "daily-report", summary: "Sent the morning report; 3 picks left open" },
  { trigger: "weekly-retro", summary: "Ranked 5 fixes; CI cache first" },
  { trigger: "nightly-dependency-upgrade-across-every-repository-of-the-factory", summary: "Bumped 12 packages, held vite at 7.2 because its plugin API changed and two stories stopped rendering" },
];
const owns = (cache) => {
  cache.setQueryData(["views"], { abbots: RAIL });
  cache.setQueryData(abbotOwners(RAIL.map(({ id }) => id)).queryKey, RAIL.map(({ id }) => ({ id, journal: `abbot-${id}`, automations: id === "lookout" ? [{ trigger: "daily-report" }] : [], projects: [] })));
};

const seed = (journals = JOURNALS) => (cache) => {
  seedAvatar(cache, RAIL[0].avatar, AVATAR_SVG);
  seedOrder(cache, ["scribe", "bonjour", "lookout"]);
  cache.setQueryData(["desk"], { items: [{ kind: "memories", candidates: [{ id: "c1" }] }] });
  cache.setQueryData(["journals"], { journals });
  owns(cache);
};

export default {
  title: "Menu",
  component: Menu,
  parameters: { layout: "fullscreen", seed: seed() },
};

/** The factory menu as a page: its own pages, then on a phone the panels past four and the abbots, the journals no abbot owns, and the sign-out. A long trigger name wraps. */
export const Page = { render: () => <Framed href="/menu" abbots={RAIL}><Menu /></Framed> };

/** Edit order: up and down buttons in place of each chevron, the ends disabled, and Done. */
export const EditOrder = { render: () => <Framed href="/menu" abbots={RAIL}><Menu editing /></Framed> };

/** No journal yet, and no abbot: the menu holds only the factory's own pages. */
export const Empty = { parameters: { seed: seed([]) }, render: () => <Framed href="/menu" abbots={[]}><Menu /></Framed> };

/** While what the abbots own is not read, the menu lists no journal as having no abbot. */
export const Reading = { parameters: { seed: (cache) => { cache.setQueryData(["journals"], { journals: JOURNALS }); } }, render: () => <Framed href="/menu" abbots={RAIL}><Menu /></Framed> };
