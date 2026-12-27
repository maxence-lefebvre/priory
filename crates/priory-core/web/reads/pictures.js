// An ask's picture or video as an object URL, since an image or video request carries no token,
// and the pictures that failed, which lock the ask's answer until the person sees they did.
import { session } from "../session.js";
import { store } from "../store.js";

// The address names the bytes' hash (`?v=`), so it never serves other bytes: a later revision's
// picture has an address of its own, and a refresh need not read one again.
export const picture = (url) => ({
  queryKey: ["picture", url],
  staleTime: Infinity,
  meta: { once: true },
  queryFn: async ({ signal }) => {
    const response = await fetch(url, { headers: { Authorization: `Bearer ${session.get().token}` }, signal });
    // The error names the path without its 64-digit hash, which tells a person nothing.
    if (!response.ok) throw new Error(`${url.split("?")[0]} answered ${response.status}`);
    return URL.createObjectURL(await response.blob());
  },
});

/** Each picture address that did not load or draw, with why. */
export const broken = store(new Map());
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

/** The person answers revision `ask.revision` of `ask` without the pictures that failed. */
export function answerWithout(ask) {
  answeredWithout.set(new Set(answeredWithout.get()).add(`${ask.id}:${ask.revision}`));
}

/** The pictures `ask` shows, from its listing and its task's plan. */
const picturesOf = (ask, task) => [...(ask.pictures ?? []), ...(task?.plan_file?.ask === ask.id ? task.plan_file.pictures ?? [] : [])];

/**
 * How many of the pictures an open `ask` shows failed to load or draw, while the person has not
 * chosen to answer without them: its answer waits as it waits for an unread plan. Else 0.
 */
export const failedPictures = (ask, task) =>
  ask.state !== "open" || answeredWithout.get().has(`${ask.id}:${ask.revision}`) ? 0 : picturesOf(ask, task).filter((item) => item.url && broken.get().has(item.url)).length;
