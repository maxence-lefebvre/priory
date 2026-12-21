import { Framed, seedAvatar } from "../.storybook/framed.jsx";
import { keepView } from "../abbots.js";
import { chat } from "../chat.js";
import { keyOf } from "../queries.js";
import { abbot } from "../reads/abbots.js";
import { journalEntries } from "../reads/journals.js";
import { ASLEEP, AVATAR_SVG, BUSY, CHIEF, EMPTY, PROJECTS, FULL, HEARD, LISTED, NEAR_CAP, PAUSED, RAIL, SAID, VIEW_ONLY } from "./abbot-fixtures.js";
import { Abbot } from "./Abbot.jsx";

const AVATAR = RAIL[0].avatar;
const page = (entries) => ({ pages: [{ entries, next: null }], pageParams: [null] });

const seeded = (panel, said, view, { heard = [], sent = [] } = {}) => (cache) => {
  keepView(view);
  cache.setQueryData(abbot("bonjour").queryKey, { ...panel, avatar: AVATAR });
  cache.setQueryData(journalEntries("abbot-bonjour", "said").queryKey, page(said));
  cache.setQueryData(journalEntries("abbot-bonjour", "heard").queryKey, page(heard));
  cache.setQueryData(keyOf("asks"), { asks: panel.needs.length ? [LISTED] : [], bands: [], older: { answered: 0, withdrawn: 0 } });
  chat.set({ drafts: new Map(), sent: new Map([["bonjour", sent]]) });
  seedAvatar(cache, AVATAR, AVATAR_SVG);
};

const SENDING = { key: "sent-1", text: "Move the standup to 08:00 on Fridays.", at: "2026-12-18T06:20:00Z", state: "sending" };

export default {
  title: "Abbot",
  component: Abbot,
  render: () => <Framed href="/abbots/bonjour" abbots={RAIL.slice(0, 1)}><Abbot /></Framed>,
  parameters: { layout: "fullscreen" },
};

export const ControlRoom = { parameters: { seed: seeded(FULL, SAID, "control") } };

export const ControlRoomNothingNeeded = { parameters: { seed: seeded(EMPTY, [], "control") } };

export const Conversation = { parameters: { seed: seeded(FULL, SAID, "conversation", { heard: HEARD }) } };

export const ConversationEmpty = { parameters: { seed: seeded(EMPTY, [], "conversation") } };

export const PendingSend = { parameters: { seed: seeded(FULL, SAID, "conversation", { heard: HEARD, sent: [SENDING] }) } };

export const FailedSend = { parameters: { seed: seeded(FULL, SAID, "conversation", { heard: HEARD, sent: [{ ...SENDING, state: "failed", error: "the server answered 500" }] }) } };

export const Thinking = { parameters: { seed: seeded({ ...FULL, state: "awake" }, SAID, "conversation", { heard: HEARD }) } };

export const Paused = { parameters: { seed: seeded({ ...FULL, state: "paused", breaker: { ask: 4, task: 1 } }, SAID, "conversation", { heard: HEARD }) } };

export const AsleepNoCaps = { parameters: { seed: seeded(ASLEEP, [], "control") } };

export const NearDayCap = { parameters: { seed: seeded(NEAR_CAP, SAID, "control") } };

export const PausedByBreaker = { parameters: { seed: seeded(PAUSED, SAID, "control") } };

export const TwoWorkersFiveWakes = { parameters: { seed: seeded(BUSY, SAID, "control") } };

export const ViewOnly = { parameters: { seed: seeded(VIEW_ONLY, SAID, "control") } };

export const Projects = { parameters: { seed: seeded(CHIEF, SAID, "control") } };

export const OneProjectAllDone = { parameters: { seed: seeded({ ...CHIEF, projects: [{ ...PROJECTS[0], progress: { done: 8, planned: 8 }, next: [] }] }, SAID, "control") } };

export const ProjectsViewOnly = { parameters: { seed: seeded({ ...VIEW_ONLY, projects: PROJECTS.map((project) => ({ ...project, workers: { ...project.workers, running: null } })) }, SAID, "control") } };
