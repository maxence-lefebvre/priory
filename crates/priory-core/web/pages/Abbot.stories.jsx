import { Framed, seedAvatar } from "../.storybook/framed.jsx";
import { keepView } from "../abbots.js";
import { abbot } from "../reads/abbots.js";
import { journalEntries } from "../reads/journals.js";
import { AVATAR_SVG, EMPTY, FULL, RAIL, SAID } from "./abbot-fixtures.js";
import { Abbot } from "./Abbot.jsx";

const AVATAR = RAIL[0].avatar;

const seeded = (panel, said, view) => (cache) => {
  keepView(view);
  cache.setQueryData(abbot("bonjour").queryKey, { ...panel, avatar: AVATAR });
  cache.setQueryData(journalEntries("abbot-bonjour", "said").queryKey, { pages: [{ entries: said, next: null }], pageParams: [null] });
  seedAvatar(cache, AVATAR, AVATAR_SVG);
};

export default {
  title: "Abbot",
  component: Abbot,
  render: () => <Framed href="/abbots/bonjour" abbots={RAIL.slice(0, 1)}><Abbot /></Framed>,
  parameters: { layout: "fullscreen" },
};

export const ControlRoom = { parameters: { seed: seeded(FULL, SAID, "control") } };

export const ControlRoomNothingNeeded = { parameters: { seed: seeded(EMPTY, [], "control") } };

export const Conversation = { parameters: { seed: seeded(FULL, SAID, "conversation") } };

export const ConversationEmpty = { parameters: { seed: seeded(EMPTY, [], "conversation") } };
