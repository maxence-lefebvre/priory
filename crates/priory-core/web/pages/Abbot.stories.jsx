import { Framed, seedAvatar } from "../.storybook/framed.jsx";
import { chat } from "../chat.js";
import { keyOf } from "../queries.js";
import { abbot, abbotList } from "../reads/abbots.js";
import { journalEntries, journals } from "../reads/journals.js";
import { ASK, ASLEEP, AVATAR_SVG, BUSY, CHIEF, EMPTY, PROJECTS, FULL, HEARD, LISTED, NEAR_CAP, PAUSED, RAIL, SAID, VIEW_ONLY } from "./abbot-fixtures.js";
import { Abbot } from "./Abbot.jsx";

const AVATAR = RAIL[0].avatar;
const page = (entries) => ({ pages: [{ entries, next: null }], pageParams: [null] });

const seeded = (panel, said, { heard = [], sent = [] } = {}) => (cache) => {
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
  render: (args) => <Framed href={args.href ?? "/abbots/bonjour"} abbots={args.abbots ?? RAIL.slice(0, 1)}><Abbot /></Framed>,
  parameters: { layout: "fullscreen" },
};

export const Work = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(FULL, SAID) } };

export const WorkNothingNeeded = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(EMPTY, []) } };

export const Conversation = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(FULL, SAID, { heard: HEARD }) } };

export const ConversationEmpty = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(EMPTY, []) } };

export const PendingSend = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(FULL, SAID, { heard: HEARD, sent: [SENDING] }) } };

export const FailedSend = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded(FULL, SAID, { heard: HEARD, sent: [{ ...SENDING, state: "failed", error: "the server answered 500" }] }) } };

export const Thinking = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded({ ...FULL, state: "awake" }, SAID, { heard: HEARD }) } };

export const Paused = { args: { href: "/abbots/bonjour#talk" }, parameters: { seed: seeded({ ...FULL, state: "paused", breaker: { ask: 4, task: 1 } }, SAID, { heard: HEARD }) } };

export const AsleepNoCaps = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(ASLEEP, []) } };

export const NearDayCap = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(NEAR_CAP, SAID) } };

export const PausedByBreaker = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(PAUSED, SAID) } };

export const TwoWorkersFiveWakes = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(BUSY, SAID) } };

export const ViewOnly = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(VIEW_ONLY, SAID) } };

export const Projects = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded(CHIEF, SAID) } };

export const OneProjectAllDone = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded({ ...CHIEF, projects: [{ ...PROJECTS[0], progress: { done: 8, planned: 8 }, next: [] }] }, SAID) } };

export const ProjectsViewOnly = { args: { href: "/abbots/bonjour#work" }, parameters: { seed: seeded({ ...VIEW_ONLY, projects: PROJECTS.map((project) => ({ ...project, workers: { ...project.workers, running: null } })) }, SAID) } };

const LONG = { id: "a-very-long-abbot-id-that-keeps-going", name: "An abbot whose name runs far past the width of any row it sits in", avatar: null };
const ROSTER = [...RAIL, LONG];
const listed = (panels) => (cache) => {
  cache.setQueryData(abbotList.queryKey, { abbots: panels });
  seedAvatar(cache, AVATAR, AVATAR_SVG);
};
const asleep = (id, name, extra = {}) => ({ ...ASLEEP, id, name, journal: `abbot-${id}`, ...extra });

export const List = {
  args: { href: "/abbots", abbots: ROSTER },
  parameters: { seed: listed([
    { ...FULL, ...asleep("bonjour", "Bonjour"), needs: [ASK] },
    { ...BUSY, id: "lookout", name: "Lookout", journal: "abbot-lookout", needs: [] },
    asleep("scribe", "Scribe", { automations: [{ ...FULL.automations[0], next: "2026-12-25T16:00:00Z" }] }),
    { ...VIEW_ONLY, ...asleep(LONG.id, LONG.name), state: null, from: null },
  ]) },
};

export const ListEmpty = { args: { href: "/abbots", abbots: [] }, parameters: { seed: listed([]) } };

export const ListUnread = { args: { href: "/abbots", abbots: ROSTER } };

const LIMIT = 8 * 1048576;
const withJournal = (cache) => {
  seeded(FULL, SAID, { heard: HEARD })(cache);
  cache.setQueryData(journals().queryKey, { journals: [{ trigger: "abbot-bonjour", entries: SAID.length + HEARD.length, documents: 0, bytes: 2048, limit: LIMIT, written: SAID[0].written, keep: 200, reads: [] }, { trigger: "standup", entries: 0, documents: 0, bytes: 0, limit: LIMIT, written: SAID[0].written, keep: 200, reads: [] }] });
  cache.setQueryData(journalEntries("abbot-bonjour", null).queryKey, { pages: [{ trigger: "abbot-bonjour", kinds: ["heard", "said"], entries: [...SAID, ...HEARD], next: null }], pageParams: [null] });
  cache.setQueryData(journalEntries("standup", null).queryKey, page([]));
};

export const Journal = { args: { href: "/abbots/bonjour#journal" }, parameters: { seed: withJournal } };
