// The root route: the sign-in, the first load, then the frame around the page the address names.
import { memo, useEffect, useMemo, useRef } from "react";
import { Outlet, useRouterState } from "@tanstack/react-router";
import { AddSheet, openAdd } from "../components/AddSheet.jsx";
import { KeysSheet } from "../components/KeysSheet.jsx";
import { Search } from "../components/Search.jsx";
import { Frame } from "../components/Frame.jsx";
import { UsageSheet } from "../components/UsageMeters.jsx";
import { SHIPPED_LAYOUT, parts, pathOf, placed, shellOf, where } from "../frame.js";
import { useDesk, useKeptAsks, useKeptTask, useKeptTasks, useLinks, useStore, useViews } from "../hooks/useData.js";
import { useOrderedAbbots } from "../hooks/useAbbotOrder.js";
import { useOwners } from "../hooks/useJournals.js";
import { useBatch } from "../hooks/useBatch.js";
import { useUnreadReports } from "../hooks/useUnreadReports.js";
import { useShortcuts } from "../hooks/useShortcuts.js";
import { useBottomBar, useSize } from "../hooks/useScreen.js";
import { pageTitle } from "../pages.js";
import { placeAt, replace } from "../router.js";
import { session, signIn } from "../session.js";
import { asked, refresh } from "../data.js";
import { deckOf, firstAsk, waitingOf } from "../desk.js";
import { taskLabel } from "../tasks.js";
import { Icon } from "../components/Icon.jsx";
import { moved } from "../moved.js";
import { Place } from "./place.js";

const submitToken = (event) => {
  event.preventDefault();
  const token = new FormData(event.currentTarget).get("token").trim();
  if (token) signIn(token);
};

const SignIn = memo(function SignIn({ error }) {
  const field = useRef(null);
  useEffect(() => field.current?.focus(), []);
  return (
    <form className="signin" onSubmit={submitToken}>
      <h1>Priory</h1>
      <p>Paste the token this factory&apos;s daemon was started with. It is the value of <code>PRIORY_TOKEN</code>, or the variable <code>[serve] token_env</code> names. This device keeps it until you sign out.</p>
      <label htmlFor="token">Token</label>
      <input id="token" name="token" type="password" autoComplete="current-password" required ref={field} />
      {error ? <p className="field-error"><Icon name="circle-x" size="s15" />{error}</p> : null}
      <button className="btn primary" type="submit">Sign in</button>
    </form>
  );
});

// Says a new ask to a screen reader: one this session has not seen open.
function useAnnounce(desk) {
  const seen = useRef(null);
  useEffect(() => {
    if (!desk) return;
    const asks = desk.items.filter((item) => item.kind === "ask");
    const fresh = seen.current && asks.find((ask) => !seen.current.has(ask.id));
    seen.current = new Set([...(seen.current ?? []), ...asks.map((ask) => ask.id)]);
    if (fresh) document.getElementById("announce").textContent = `New ask from ${fresh.key ? taskLabel(fresh.key) : `task ${fresh.task}`}.`;
  }, [desk]);
}

const Signed = memo(function Signed() {
  const location = useRouterState({ select: (state) => state.location });
  const size = useSize();
  const bottom = useBottomBar();
  const views = useViews().data;
  const desk = useDesk().data;
  useLinks();
  // The Desk lands once, on every screen, on the first row of its list, so it waits for the asks too.
  const asks = useKeptAsks(useStore(asked));
  const place = placeAt(location, desk, asks);
  const at = useMemo(() => where(place.href), [place.href]);
  const task = useKeptTask(at.task);
  const tasks = useKeptTasks();
  // A batch's tab says the heading its page says, from the read its page makes.
  const batch = useBatch(at.batch ?? null).data;
  useAnnounce(desk);
  useShortcuts(at, place.trail.listUrl, firstAsk(desk));
  useEffect(() => {
    if (place.replace) replace(place.replace);
  }, [place]);
  useEffect(() => {
    document.title = pageTitle(pathOf(place.href), { tasks: [...(tasks ?? []), task].filter(Boolean), abbots: views?.abbots, batch });
  }, [place.href, tasks, task, views, batch]);
  // The frame draws at once: with the view Priory ships until the views are read, and no count until the desk is.
  const named = views?.views.default.layout;
  const layout = useMemo(() => (named ? placed(named) : SHIPPED_LAYOUT), [named]);
  const list = place.trail.list;
  const shell = useMemo(() => shellOf(at, { size, list, layout }), [at, size, list, layout]);
  const section = parts(place.href)[1];
  // The Abbots page draws the abbots in their order. It is read only there, so other pages read no
  // order on each refresh.
  const abbots = useOrderedAbbots(at.here === "abbots" ? views?.abbots : undefined);
  // A journal's address moves under its abbot, or under Settings, once the abbots are read.
  const owners = useOwners(at.here === "journals");
  useEffect(() => {
    const to = owners && moved(place.href, owners);
    if (to) replace(to);
  }, [place.href, owners]);
  const factory = views?.factory;
  const value = useMemo(() => ({ href: place.href, entry: place.entry, trail: place.trail, at, size, shell, section, layout, abbots, factoryAbbots: views?.abbots, factory }), [place, at, size, shell, section, layout, abbots, views?.abbots, factory]);
  // One number on the tab, the Desk's place, the deck's head and the app's icon: the person's turns, a held answer's ask left out.
  const open = desk ? waitingOf(deckOf(desk), asks).length : undefined;
  const unread = useUnreadReports();
  useEffect(() => {
    if (open === undefined || !("setAppBadge" in navigator)) return;
    (open ? navigator.setAppBadge(open) : navigator.clearAppBadge()).catch(() => {});
  }, [open]);
  return <><Place.Provider value={value}><Frame shell={shell} size={size} factory={factory} tab={Boolean(views?.abbots?.length)} layout={layout} open={open} unread={unread} bottom={bottom} onRetry={refresh} onAdd={openAdd}><Outlet /></Frame><Search /></Place.Provider><AddSheet /><KeysSheet /><UsageSheet /></>;
});

export const Shell = memo(function Shell() {
  const { token, signInError } = useStore(session);
  useEffect(() => {
    if (!token) document.title = "Priory";
  }, [token]);
  return <div id="app">{token ? <Signed /> : <SignIn error={signInError} />}</div>;
});
