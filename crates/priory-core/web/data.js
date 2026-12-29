// The app's QueryClient, its copy on this device, and its refreshes.
import { heldUntil } from "./asks.js";
import { client, heldRevision, moved, params, refreshMounted, restore, snapshot } from "./queries.js";
import { EARLIER_SNAPSHOT, SNAPSHOT, api, earlyStart, failureWords, onSignOut, refuse, session, setFailed } from "./session.js";
import { shown } from "./shown.js";
import { store } from "./store.js";

// When the last read of the desk that succeeded began: a change between that read and the visit still
// marks its task next time.
let deskShown = null;
export const deskShownAt = () => deskShown;

export const cache = client({
  api: (path, signal) => {
    // A read boot.js started answered as it began, so a held answer counts down from then.
    const early = earlyStart(path);
    if (path.startsWith("/api/asks")) return api(path, signal).then((body) => heldUntil(body, early ?? Date.now()));
    if (path !== "/api/desk") return api(path, signal);
    const at = new Date(early ?? Date.now()).toISOString().replace(/\.\d+Z$/, "Z");
    return api(path, signal).then((reply) => {
      deskShown = at;
      return reply;
    });
  },
  failed: (error) => setFailed(error && failureWords(error)),
  // A read from before a sign-out must not sign the new session out.
  refused: (error) => error.token === session.get().token && refuse(),
});

// An earlier version's sign-out leaves this version's copy behind.
if (!session.get().token) for (const key of [SNAPSHOT, EARLIER_SNAPSHOT]) localStorage.removeItem(key);
for (const key of [SNAPSHOT, EARLIER_SNAPSHOT]) {
  try {
    const kept = JSON.parse(localStorage.getItem(key) || "null");
    if (!kept) continue;
    restore(cache, kept);
    break;
  } catch {
    localStorage.removeItem(key);
  }
}

// The listings and their times go in one value, so a full storage never pairs old data with a new time.
// Writing it costs as much as drawing a refresh, so it waits for the tab to hide, or for a quiet moment
// at most every KEEP_EVERY ms.
const KEEP_EVERY = 30000;
let unkept = false;
cache.getQueryCache().subscribe((event) => {
  unkept ||= event.type === "updated" && event.action.type === "success";
});
const keep = () => {
  if (!unkept || !session.get().token) return;
  unkept = false;
  try {
    localStorage.setItem(SNAPSHOT, JSON.stringify(snapshot(cache)));
  } catch {}
};
const idle = globalThis.requestIdleCallback ?? ((run) => setTimeout(run));
// A refresh still in flight is kept by the next tick, once all its reads landed.
setInterval(() => unkept && !cache.isFetching() && idle(keep), KEEP_EVERY).unref?.();
shown.subscribe(() => shown.get() || keep());
globalThis.addEventListener?.("pagehide", keep);
onSignOut(() => cache.clear());

export const revision = () => (session.get().token ? heldRevision(cache) : undefined);
export const refresh = async () => Boolean(session.get().token) && refreshMounted(cache);
export const reread = async () => Boolean(session.get().token) && moved(cache);

/**
 * The browser's word that the connection went or came back: the page says it is offline at once, not
 * only at its next failed read, and reads again on the way back, which clears it once a read lands.
 */
function watchConnection(target) {
  target?.addEventListener?.("offline", () => setFailed(failureWords(new TypeError())));
  target?.addEventListener?.("online", () => { refresh(); });
}
watchConnection(globalThis.window);

// Which rows and which report the page asks the server for.
export const asked = store(params());
export const askFor = (part) => asked.set({ ...asked.get(), ...part });
onSignOut(() => asked.set(params()));

export function loadOlder(listing) {
  // A render may call this: the page reads the older rows once it has drawn.
  setTimeout(() => askFor({ all: { ...asked.get().all, [listing]: true } }));
}

// The ask a refused write answered with, in every listing that holds it, as old as the listing it joins.
export async function acceptAsk(reply) {
  const fresh = heldUntil(reply, Date.now());
  // A read that began before the refusal would bring the older ask back.
  await cache.cancelQueries({ queryKey: ["asks"] });
  const patched = (body) => ({ ...body, asks: body.asks.map((ask) => (ask.id === fresh.id ? fresh : ask)) });
  for (const [queryKey, body] of cache.getQueriesData({ queryKey: ["asks"] })) {
    if (!body) continue;
    const { dataUpdatedAt: updatedAt, isInvalidated } = cache.getQueryState(queryKey);
    cache.setQueryData(queryKey, patched(body), { updatedAt });
    if (isInvalidated) cache.invalidateQueries({ queryKey, exact: true, refetchType: "none" });
  }
}
