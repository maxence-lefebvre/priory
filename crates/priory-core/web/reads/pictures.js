// An ask's picture or video as an object URL, since an image or video request carries no token,
// and the pictures that failed, which lock the ask's answer until the person sees they did.
import { session } from "../session.js";
import { store } from "../store.js";
import { ago, timers } from "../times.js";

// The waits between reads of another runner's picture while this machine fetches it: a minute in
// all, counted again from each read that finds more of its parts.
const WAITS = [1000, 2000, 4000, 8000, 15000, 30000];

const sleep = (ms, signal) => new Promise((done, fail) => {
  const timer = timers.set(done, ms);
  signal?.addEventListener("abort", () => {
    timers.clear(timer);
    fail(signal.reason);
  }, { once: true });
});

/** Why the server shows no picture, in its own words: `refused` bytes, or a runner `away`. */
class Unshown extends Error {
  constructor(message, kind, said = {}) {
    super(message);
    this.kind = kind;
    this.runner = said.runner ?? null;
    this.lastSeen = said.last_seen ?? null;
    this.late = Boolean(said.late);
  }
}

/** The runner that holds the picture at `url`, another runner's, or null for this machine's own. */
export const holderOf = (url) => /^\/api\/asks\/([^/:]+):/.exec(url ?? "")?.[1] ?? null;

const SAID = { 422: "refused", 503: "away" };

// The address names the bytes' hash (`?v=`), so it never serves other bytes: a later revision's
// picture has an address of its own, and a refresh need not read one again. Another runner's
// picture answers 202 until this machine holds a copy, so the read waits and asks again, and the
// ask's answer waits meanwhile, as it waits for a picture that failed.
export const picture = (url) => ({
  queryKey: ["picture", url],
  staleTime: Infinity,
  meta: { once: true },
  queryFn: async ({ signal }) => {
    try {
      return await fetched(url, signal);
    } finally {
      markFetching(url, false);
    }
  },
});

async function fetched(url, signal) {
  let held = 0;
  for (let at = 0; ; at += 1) {
    const response = await fetch(url, { headers: { Authorization: `Bearer ${session.get().token}` }, signal });
    if (response.status === 202) {
      markFetching(url, true);
      const said = await response.json().catch(() => ({}));
      if ((said.held ?? 0) > held) [held, at] = [said.held, 0];
      if (at === WAITS.length) throw new Unshown("it did not arrive within a minute", "away", { runner: said.fetching ?? holderOf(url), late: true });
      await sleep(WAITS[at], signal);
      continue;
    }
    if (SAID[response.status]) {
      const said = await response.json().catch(() => ({}));
      if (said.error) throw new Unshown(said.error, SAID[response.status], said);
    }
    // The error names the path without its 64-digit hash, which tells a person nothing.
    if (!response.ok) throw new Error(`${url.split("?")[0]} answered ${response.status}`);
    return URL.createObjectURL(await response.blob());
  }
}

/** What a person reads when the picture at an address did not load: the server's reason, or the error. */
export function unloaded(error) {
  if (!(error instanceof Unshown)) return `Could not load it: ${error.message}.`;
  if (error.kind === "refused") return `Not shown: ${error.message}.`;
  if (error.late) return `This picture is on ${error.runner}. It did not arrive within a minute.`;
  if (error.runner) return `This picture is on ${error.runner}, last seen ${error.lastSeen ? ago(error.lastSeen) : "never"}. It cannot be read now.`;
  return `${error.message[0].toUpperCase()}${error.message.slice(1)}.`;
}

/** Each picture address that did not load or draw, with why. */
export const broken = store(new Map());
/** Each picture address another runner is still sending. */
export const fetching = store(new Set());
/** Each `ask:revision` whose failed pictures the person chose to answer without. */
export const answeredWithout = store(new Set());

/** Notes that the picture at `url` did not load or draw, or, with no `why`, that it now did. */
export function markBroken(url, why = null) {
  const now = broken.get();
  if ((now.get(url) ?? null) === why) return;
  const next = new Map(now);
  if (why) next.set(url, why);
  else next.delete(url);
  broken.set(next);
}

/** Notes that another runner is sending the picture at `url`, or, with `on` false, that it no longer is. */
function markFetching(url, on) {
  const now = fetching.get();
  if (now.has(url) === on) return;
  const next = new Set(now);
  if (on) next.add(url);
  else next.delete(url);
  fetching.set(next);
}

/** The person answers revision `ask.revision` of `ask` without the pictures that failed. */
export function answerWithout(ask) {
  answeredWithout.set(new Set(answeredWithout.get()).add(`${ask.id}:${ask.revision}`));
}

/** The pictures `ask` shows, from its listing and its task's plan. */
const picturesOf = (ask, task) => [...(ask.pictures ?? []), ...(task?.plan_file?.ask === ask.id ? task.plan_file.pictures ?? [] : [])];

// The pictures of an open `ask` that `held` holds, while the person has not chosen to answer without them.
const waitedOn = (ask, task, held) =>
  ask.state !== "open" || answeredWithout.get().has(`${ask.id}:${ask.revision}`) ? 0 : picturesOf(ask, task).filter((item) => item.url && held(item.url)).length;

/**
 * How many of the pictures an open `ask` shows failed to load or draw, while the person has not
 * chosen to answer without them: its answer waits as it waits for an unread plan. Else 0.
 */
export const failedPictures = (ask, task) => waitedOn(ask, task, (url) => broken.get().has(url));

/** How many of the pictures an open `ask` shows another runner is still sending, which its answer waits for too. */
export const fetchingPictures = (ask, task) => waitedOn(ask, task, (url) => fetching.get().has(url) && !broken.get().has(url));
