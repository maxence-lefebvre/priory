// The service worker: keeps the page's own files for offline starts, and shows Web Push notifications.
// It never stores /api replies; the page keeps its last listings itself.
// A new name whenever the served files change shape, so an offline start never mixes generations:
// the first shell's app.js imported modules, the second's drew half its pages without React, and
// the fourth's parses long markdown in md-worker.js, the fifth's draws charts with chart.js, and the
// sixth's keeps chart.js only once a page asked for it.
const SHELL = "priory-shell-6";
// The page loaded these before the worker controlled it, so it fetches them again for offline starts.
const FILES = ["/", "/boot.js", "/app.js", "/md-worker.js", "/app.css", "/tokens/structure.css", "/tokens/themes.css", "/favicon.svg", "/icon-192.png"];
// chart.js under the hash of its bytes, which only the app.js of the same build imports.
const CHART = /^\/chart\.[0-9a-f]+\.js$/;

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(SHELL).then((cache) => cache.addAll(FILES)));
  self.skipWaiting();
});
// Drops the older shells, and never the kept token and notification ids.
self.addEventListener("activate", (event) => event.waitUntil(
  caches.keys()
    .then((names) => Promise.all(names.filter((name) => name.startsWith("priory-shell") && name !== SHELL).map((name) => caches.delete(name))))
    .then(() => self.clients.claim()),
));

// Network first, so a new build shows at once; the cached copy only when the network fails.
self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  const page = url.origin === location.origin && !url.pathname.startsWith("/api") && !url.pathname.startsWith("/hooks");
  if (event.request.method !== "GET" || !page) return;
  if (CHART.test(url.pathname)) return event.respondWith(chart(event.request, url.pathname));
  // Every page path serves the same index, so one copy covers /asks/42 too.
  const key = event.request.mode === "navigate" ? "/" : event.request;
  event.respondWith(
    fetch(event.request)
      .then((response) => {
        if (response.ok) {
          const copy = response.clone();
          event.waitUntil(caches.open(SHELL).then((cache) => cache.put(key, copy)));
        }
        return response;
      })
      // Only this shell's copy: an older shell kept until activate would pair its files with this one's.
      .catch(() => caches.open(SHELL).then((cache) => cache.match(key)).then((hit) => hit || Response.error())),
  );
});

// Cache first, since a hashed path's bytes never change. The copy it keeps replaces the other
// builds' copies, which no page of this shell imports.
async function chart(request, path) {
  const cache = await caches.open(SHELL);
  const hit = await cache.match(path);
  if (hit) return hit;
  let response;
  try {
    response = await fetch(request);
  } catch {
    return Response.error();
  }
  if (response.ok) {
    const others = (await cache.keys()).filter((key) => CHART.test(new URL(key.url).pathname) && new URL(key.url).pathname !== path);
    await Promise.all(others.map((key) => cache.delete(key)));
    await cache.put(path, response.clone());
  }
  return response;
}

// A path on this origin only, so a payload can never send the person elsewhere. The query names the
// Desk's card, and the hash an entry of the page.
function own(path) {
  try {
    const url = new URL(path, location.origin);
    return url.origin === location.origin ? url.pathname + url.search + url.hash : "/";
  } catch {
    return "/";
  }
}

// What the worker keeps between its starts: the page's token, and the ids of the last notifications.
// The keys sit under /api, which the fetch handler never serves from a cache.
const KEPT = "priory-push";
const TOKEN = "/api/worker/token";
const SEEN = "/api/worker/seen";
const KINDS = "/api/worker/kinds";
const SEEN_KEPT = 50;

async function keptText(key) {
  const hit = await (await caches.open(KEPT)).match(key);
  return hit ? hit.text() : null;
}

// Whether a notification with this id came before, and records it. A daemon stopped mid-send, or a
// retry after a lost answer, sends the same id again.
async function seenBefore(id) {
  if (typeof id !== "string" || !id) return false;
  let seen = [];
  try {
    seen = JSON.parse((await keptText(SEEN)) || "[]");
  } catch {}
  if (seen.includes(id)) return true;
  const cache = await caches.open(KEPT);
  await cache.put(SEEN, new Response(JSON.stringify([...seen, id].slice(-SEEN_KEPT))));
  return false;
}

self.addEventListener("push", (event) => {
  let notice = {};
  try {
    notice = event.data?.json() || {};
  } catch {}
  const url = own(notice.url);
  const body = typeof notice.title === "string" ? notice.title : "Something needs you.";
  // A copy still shows, as a browser that subscribed with userVisibleOnly needs, but silently and in
  // the first one's place, so it never alerts twice.
  event.waitUntil(seenBefore(notice.id).catch(() => false).then((again) =>
    self.registration.showNotification("Priory", { body, tag: url, data: { url }, icon: "/icon-192.png", ...(again ? { silent: true } : {}) })));
});

// The push service replaced or expired the subscription: subscribe again with the same key and
// tell the daemon, with the token the page kept for the worker. Without one, the page sends the
// new subscription the next time its Notifications screen opens.
async function resubscribe(old, given) {
  const token = await keptText(TOKEN);
  const send = (path, body) => fetch(path, { method: "POST", headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, body: JSON.stringify(body) });
  let fresh = given || null;
  if (!fresh) {
    let key = old?.options?.applicationServerKey || null;
    if (!key && token) {
      const response = await fetch("/api/push/key", { headers: { Authorization: `Bearer ${token}` }, cache: "no-store" });
      if (response.ok) key = Uint8Array.from(atob((await response.json()).key.replace(/-/g, "+").replace(/_/g, "/")), (char) => char.charCodeAt(0));
    }
    if (!key) return;
    fresh = await self.registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
  }
  if (!token) return;
  // The daemon knows the choice by the endpoint that went away, so the kept copy goes with the new one.
  const kinds = await keptText(KINDS).then(JSON.parse).catch(() => null);
  let stored = await send("/api/push/subscribe", { ...fresh.toJSON(), ...(kinds ? { kinds } : {}) });
  // A daemon that does not know the kinds refuses them; it still takes the subscription.
  if (kinds && stored.status === 400) stored = await send("/api/push/subscribe", fresh.toJSON());
  if (stored.status === 200 && old?.endpoint && old.endpoint !== fresh.endpoint) await send("/api/push/unsubscribe", { endpoint: old.endpoint });
}

self.addEventListener("pushsubscriptionchange", (event) => {
  event.waitUntil(resubscribe(event.oldSubscription, event.newSubscription).catch(() => {}));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const url = new URL(own(event.notification.data?.url), location.origin).href;
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((windows) => {
      const open = windows.find((window) => new URL(window.url).origin === location.origin);
      if (!open) return self.clients.openWindow(url);
      // navigate rejects for a window this worker does not control yet; a new window still opens the ask.
      return open.focus().then((window) => window.navigate(url)).catch(() => self.clients.openWindow(url));
    }),
  );
});
