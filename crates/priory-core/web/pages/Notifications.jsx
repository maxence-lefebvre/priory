// Settings, Notifications (DESIGN.md, Settings): Web Push on this device, and the kinds it gets.
import { memo, useEffect } from "react";
import { Icon } from "../components/Icon.jsx";
import { SetRow } from "../components/SetRow.jsx";
import { useStore } from "../hooks/useData.js";
import { PUSH_KINDS, confirmPush, saveKinds } from "../push.js";
import { KEPT_KINDS, api, post } from "../session.js";
import { store } from "../store.js";

// Notifications on this device: its status, a request in flight, and why the last one failed, and
// the browser's install prompt, kept until the person taps Install. `check` counts status reads, so a
// read that a tap or a newer read overtook is dropped.
export const push = store({ status: null, kinds: null, busy: false, error: null, check: 0, checking: false, install: null });
const change = (part) => push.set({ ...push.get(), ...part });

// The browser offers to install only once the page handles this; Notifications shows it.
if (typeof window !== "undefined") {
  addEventListener("beforeinstallprompt", (event) => {
    event.preventDefault();
    change({ install: event });
  });
}

// iOS lets only a Home Screen web app subscribe, so Safari in a tab lacks PushManager.
const iosTab = () => /iPhone|iPad|iPod/.test(navigator.userAgent) && !navigator.standalone;

const pushIo = {
  send: (body) => post("/api/push/subscribe", body),
  async kept() {
    const hit = await (await caches.open("priory-push")).match(KEPT_KINDS);
    return hit ? hit.json().catch(() => null) : null;
  },
  async keep(kinds) {
    const cache = await caches.open("priory-push");
    if (!kinds) return cache.delete(KEPT_KINDS);
    return cache.put(KEPT_KINDS, new Response(JSON.stringify(kinds)));
  },
};

async function pushStatus() {
  if (!window.isSecureContext) return { status: "insecure" };
  if (!("serviceWorker" in navigator) || !("PushManager" in window) || !("Notification" in window)) {
    return { status: iosTab() ? "install" : "unsupported" };
  }
  if (Notification.permission === "denied") return { status: "blocked" };
  const registration = await navigator.serviceWorker.ready;
  const subscription = await registration.pushManager.getSubscription();
  if (!subscription) return { status: "off" };
  // The browser keeps a subscription the daemon may have dropped or never stored: send it again.
  // Only the daemon's refusal ends it; a dropped connection or a stopped daemon proves nothing.
  const { status, kinds, confirmed } = await confirmPush(subscription.toJSON(), pushIo)
    .catch(() => ({ status: 0, kinds: null, confirmed: false }));
  if (status === 200) return { status: confirmed ? "on" : "unconfirmed", kinds };
  if (status !== 422) return { status: "unconfirmed" };
  await subscription.unsubscribe().catch(() => {});
  return { status: "off" };
}

/** Reads this device's status once, unless a read or a tap is under way. */
export function checkPush() {
  const { status, checking } = push.get();
  if (status !== null || checking) return;
  const check = push.get().check + 1;
  change({ check, checking: true });
  const settle = ({ status, kinds = null }) => {
    if (check === push.get().check) change({ status, kinds, checking: false });
  };
  pushStatus().then(settle, () => settle({ status: "unsupported" }));
}

/** Each status in words: what Settings' row says, and what its index says in short. */
const PUSH_NOTES = {
  on: "On for this device.",
  off: "Off for this device.",
  unconfirmed: "On in this browser, but the daemon did not confirm it. Check that the daemon runs, then reload the page.",
  blocked: "This browser blocks notifications for this site. Allow them in the browser's site settings, then come back.",
  install: "On iPhone and iPad, only Priory on the Home Screen can get notifications. Tap Share, then Add to Home Screen, and open Priory from there.",
  insecure: "Notifications need HTTPS. Open Priory at its https address, such as the one tailscale serve gives, or at localhost on this machine.",
  unsupported: "This browser cannot get notifications from a web page.",
};
export const PUSH_SHORT = { on: "On for this device", off: "Off for this device", unconfirmed: "On, but the daemon did not confirm it", blocked: "Blocked by this browser", install: "Not available here", insecure: "Not available here", unsupported: "Not available here" };
const PLAIN = new Set(["on", "off"]);

/** A row per kind the daemon replied with, each a checkbox; nothing for a daemon with none. */
export const KindBoxes = memo(function KindBoxes({ kinds, busy }) {
  if (!kinds) return null;
  const rows = PUSH_KINDS.filter(([kind]) => kind in kinds);
  return (
    <>
      <fieldset className="setkinds"><legend className="sr">Notify this device about</legend>{rows.map(([kind, name, line]) =>
        <label key={kind} className="setrow"><span className="setbody"><b>{name}</b><span className="setline">{line}</span></span>
          <span className="setctl"><input type="checkbox" id={`push-kind-${kind}`} checked={Boolean(kinds[kind])} aria-disabled={String(busy)} onChange={(event) => chooseKind(kind, event.target.checked)} /></span></label>)}</fieldset>
      {rows.some(([kind]) => kinds[kind]) ? null : <p className="note setnote" role="status">Nothing is chosen, so this device gets no notification.</p>}
    </>
  );
});

const install = () => {
  push.get().install?.prompt();
  change({ install: null });
};

/** The device's status and its one button, the kinds once on, and Install when the browser offers it. */
export const NotificationRows = memo(function NotificationRows() {
  const { status, kinds, busy, error, install: offered } = useStore(push);
  useEffect(checkPush, [status]);
  const button = status === "on" || status === "unconfirmed"
    ? <button type="button" className="btn secondary" aria-disabled={String(busy)} onClick={() => turnPush(false)}>Turn off</button>
    : status === "off" ? <button type="button" className="btn primary" aria-disabled={String(busy)} onClick={() => turnPush(true)}>Turn on</button> : null;
  const note = PUSH_NOTES[status];
  const line = note ? <span className={PLAIN.has(status) ? "setline" : "setline setwarn"} role="status">{PLAIN.has(status) ? null : <Icon name="unplug" size="s15" />}<span>{note}</span></span> : <span className="setline">Reading this device…</span>;
  return (
    <>
      <SetRow title="This device" said={line}>{button}</SetRow>
      {error ? <p className="note warn setnote" role="alert"><Icon name="unplug" size="s15" /><span>{error}</span></p> : null}
      {status === "on" ? <KindBoxes kinds={kinds} busy={busy} /> : null}
      {offered ? <SetRow title="Install Priory" line="It opens in its own window, so notifications reach it with no tab open."><button type="button" className="btn secondary" onClick={install}>Install</button></SetRow> : null}
      <p className="note setnote">A notification shows a title and opens the item. A snoozed item sends nothing. Each device keeps its own choice, and a change applies at once.</p>
    </>
  );
});

// The VAPID key as the bytes PushManager.subscribe takes.
const keyBytes = (base64url) => Uint8Array.from(atob(base64url.replace(/-/g, "+").replace(/_/g, "/")), (char) => char.charCodeAt(0));

async function turnPush(on) {
  if (push.get().busy) return;
  change({ busy: true, error: null, checking: false, check: push.get().check + 1 });
  try {
    if (on) {
      // iOS asks only from a tap, so this is the first await after it.
      const permission = await Notification.requestPermission();
      if (permission !== "granted") return void change({ status: permission === "denied" ? "blocked" : "off" });
      const { key } = await api("/api/push/key");
      const registration = await navigator.serviceWorker.ready;
      const subscription = await registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(key) });
      // A browser subscription the daemon never stored would read "On" and get nothing.
      try {
        const { status, body, kinds, confirmed } = await confirmPush(subscription.toJSON(), pushIo);
        if (status !== 200) throw new Error(body.error || `the server answered ${status}`);
        change({ kinds, status: confirmed ? "on" : "unconfirmed" });
      } catch (error) {
        await subscription.unsubscribe().catch(() => {});
        throw error;
      }
      return;
    }
    const subscription = await (await navigator.serviceWorker.ready).pushManager.getSubscription();
    if (subscription) {
      const { status, body } = await post("/api/push/unsubscribe", { endpoint: subscription.endpoint });
      if (status !== 200) throw new Error(body.error || `the server answered ${status}`);
      await subscription.unsubscribe();
    }
    change({ status: "off" });
  } catch (error) {
    const verb = on ? "turn on" : "turn off";
    const why = error instanceof TypeError ? "the connection dropped" : error.message;
    change({ error: `Could not ${verb} notifications: ${why}. Check that the daemon runs, then try again.` });
  } finally {
    change({ busy: false });
  }
}

// A refused save shows the choice as it was. A lost reply proves nothing, so the boxes hide until the
// next status read.
async function chooseKind(kind, on) {
  if (push.get().busy) return;
  const before = push.get().kinds;
  change({ busy: true, error: null, kinds: { ...before, [kind]: on } });
  try {
    const subscription = await (await navigator.serviceWorker.ready).pushManager.getSubscription();
    if (!subscription) throw new Error("this browser is no longer subscribed");
    const kinds = await saveKinds(subscription.toJSON(), { [kind]: on }, before, pushIo);
    change({ kinds, status: kinds ? "on" : "unconfirmed" });
  } catch (error) {
    const why = `Could not save what this device gets: ${error.message}.`;
    change({ kinds: before, error: `${why} Check that the daemon runs, then try again.` });
  } finally {
    change({ busy: false });
  }
}
