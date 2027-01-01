// What the person sends an abbot from its Conversation: each abbot's draft, and each message this page
// sent that its journal does not hold yet. A failed send keeps its text for a retry. Each message's
// key becomes its `heard` entry's id, so the page drops it once its journal holds it.
import { refresh } from "./data.js";
import { onSignOut, post, refuse } from "./session.js";
import { keepDrafts, keptDrafts } from "./keptdrafts.js";
import { store } from "./store.js";

const EMPTY = () => ({ drafts: new Map(), sent: new Map() });
export const chat = store({ ...EMPTY(), drafts: keptDrafts("talk") });
keepDrafts("talk", chat, (value) => value.drafts);
onSignOut(() => chat.set(EMPTY()));

export function draftTo(abbot, text) {
  const drafts = new Map(chat.get().drafts);
  drafts.set(abbot, text);
  chat.set({ ...chat.get(), drafts });
}

const put = (abbot, message) => {
  const { drafts, sent } = chat.get();
  const list = (sent.get(abbot) ?? []).filter((each) => each.key !== message.key);
  chat.set({ drafts, sent: new Map(sent).set(abbot, [...list, message]) });
};

/**
 * The draft, sent, about the report of `about`'s chip when there is one: it shows at once as
 * `sending`, then `sent` with its `heard` id, or `failed`.
 */
export function sendTo(abbot, now = new Date(), about = null) {
  const text = (chat.get().drafts.get(abbot) ?? "").trim();
  if (!text) return undefined;
  const drafts = new Map(chat.get().drafts);
  drafts.delete(abbot);
  chat.set({ ...chat.get(), drafts });
  const message = { key: crypto.randomUUID(), text, at: now.toISOString() };
  return deliver(abbot, about ? { ...message, about } : message);
}

/** A failed message, sent again with the same text, key and report, so the server hears it once. */
export function retry(abbot, key) {
  const message = (chat.get().sent.get(abbot) ?? []).find((each) => each.key === key);
  return message ? deliver(abbot, message) : undefined;
}

async function deliver(abbot, message) {
  put(abbot, { ...message, state: "sending", error: null });
  let reply;
  try {
    const body = { text: message.text, key: message.key };
    reply = await post(`/api/abbots/${encodeURIComponent(abbot)}/say`, message.about ? { ...body, about: message.about.report } : body);
  } catch {
    reply = { status: 0, body: { error: "the connection dropped" } };
  }
  if (reply.status === 401) return refuse();
  if (reply.status === 200 && reply.body.heard) put(abbot, { ...message, state: "sent", heard: reply.body.heard, error: null });
  else put(abbot, { ...message, state: "failed", error: reply.body.error || `the server answered ${reply.status}` });
  return refresh();
}
