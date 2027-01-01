// The frame around a page: the stale strip, the top bar, the places and the grid the page sits in.
import { memo, useCallback, useSyncExternalStore } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { mode, pick } from "../appearance.js";
import { navPanels, panelHref } from "../frame.js";
import { PANELS } from "../pages.js";
import { oldestRead, unread } from "../queries.js";
import { failureWords, session } from "../session.js";
import { ago } from "../times.js";
import { useStore } from "../hooks/useData.js";
import { useMinute } from "../hooks/useScreen.js";
import { Icon } from "./Icon.jsx";
import { SearchButton } from "./SearchButton.jsx";
import { UsageButton } from "./UsageMeters.jsx";

/** The connection state, shown only while it is lost: a live connection shows nothing. */
export const Connection = memo(function Connection() {
  const off = Boolean(useStore(session).failed);
  return off ? <span className="conn off">reconnecting</span> : null;
});

// What a page says when one of its listings could not be read again, while answers still go.
function useUnread(cache) {
  const watch = useCallback((changed) => cache.getQueryCache().subscribe(changed), [cache]);
  const words = () => {
    const found = unread(cache);
    if (!found) return null;
    return `Could not read the ${found.name} again: ${failureWords(found.error)}. This is its last read.`;
  };
  return useSyncExternalStore(watch, words, words);
}

const StaleStrip = memo(function StaleStrip({ onRetry }) {
  const { failed } = useStore(session);
  const cache = useQueryClient();
  const page = useUnread(cache);
  useMinute();
  if (!failed && !page) return null;
  const retry = <button type="button" className="ghost" data-retry onClick={onRetry}>Retry</button>;
  if (!failed) return <div className="stale" role="status"><Icon name="unplug" size="s15" /><span>{page}</span>{retry}</div>;
  const read = oldestRead(cache);
  // Before any listing lands nothing on screen is stale: each page says why in its own region.
  if (read === null) return null;
  const since = `Last update ${ago(new Date(read).toISOString())}.`;
  return <div className="stale" role="status"><Icon name="unplug" size="s15" /><span>{`Reconnecting: ${failed}. ${since}`}</span>{retry}</div>;
});

// The book with its ribbon, from design/logo/mark.svg.
const MARK = "M6 2h16a2 2 0 0 1 2 2v18H6Z M8 24h8v4H8Z M10 6h6a4 4 0 0 1 0 8h-3v4h-3Z M13 9h3a1 1 0 0 1 0 2h-3Z";

const SYSTEM_DARK = "(prefers-color-scheme: dark)";
const systemDark = () => Boolean(globalThis.matchMedia?.(SYSTEM_DARK).matches);
const watchSystem = (changed) => {
  const query = globalThis.matchMedia?.(SYSTEM_DARK);
  query?.addEventListener("change", changed);
  return () => query?.removeEventListener("change", changed);
};

/** The moon pins dark and the sun pins light; Appearance keeps System beside them, and either one's pick shows here. */
const ModeButton = memo(function ModeButton() {
  const pinned = useStore(mode);
  const system = useSyncExternalStore(watchSystem, systemDark, () => false);
  const dark = pinned === "dark" || (pinned !== "light" && system);
  const flip = () => pick("mode", dark ? "light" : "dark");
  const label = dark ? "Use light mode" : "Use dark mode";
  return <button type="button" className="iconbtn" data-action="mode" aria-label={label} title={label} onClick={flip}><Icon name={dark ? "sun" : "moon"} size="s20" /></button>;
});

// Settings and the pages under it: Settings is current on each of them.
const SETTINGS = ["menu", "journals", "workflow"];

/**
 * The factory's name, which opens Settings at its Factory group. No read names another factory, so
 * it switches none; until the views are read it says Factory.
 */
export const FactoryName = memo(function FactoryName({ factory }) {
  return <a className="fac" href="/menu?group=factory">{factory ?? "Factory"}</a>;
});

/** Settings: every setting, the factory's own pages and Sign out, at /menu. */
export const SettingsLink = memo(function SettingsLink({ current = null }) {
  return <a className="iconbtn" href="/menu" aria-label="Settings" title="Settings" aria-current={SETTINGS.includes(current) ? "page" : "false"}><Icon name="settings" size="s20" /></a>;
});

/** The places from 761 px, or in the bottom bar: Desk with the person's turns, Work, History, Abbots in a factory that has one, then Reports. */
const placesOf = (layout, tab) => [...navPanels(layout).filter((panel) => panel !== "workflow" && panel !== "reports"), ...(tab ? ["abbots"] : []), "reports"];

const Place = memo(function Place({ panel, current, open, unread, layout }) {
  const [label, name] = PANELS[panel] ?? ["Abbots", "users"];
  const href = panel === "abbots" ? "/abbots" : panelHref(panel, layout);
  return (
    <a href={href} aria-current={current === panel ? "page" : "false"}>
      <Icon name={name} size="s20" /><span>{label}</span>{panel === "desk" && open ? <span className="badge num" aria-label={`${open} ${open === 1 ? "turn" : "turns"} yours`}>{open}</span> : null}
      {panel === "reports" && unread ? <><span className="pdot" aria-hidden="true" /><span className="visually-hidden">, unread reports</span></> : null}
    </a>
  );
});

const AddButton = memo(function AddButton({ onAdd }) {
  return <button type="button" className="add" data-action="add-open" aria-keyshortcuts="N" aria-haspopup="dialog" onClick={onAdd}><Icon name="plus" size="s20" /><span>Add task</span></button>;
});

/**
 * The top bar from 600 px: the mark, the factory's name, the places from 761 px,
 * then the plan usage meters from 1024 px, Search, Add, the mode and Settings.
 */
const TopBar = memo(function TopBar({ factory, onAdd, places, current }) {
  return (
    <header className="wtop">
      <span className="brand"><svg className="mark" viewBox="0 0 32 32" aria-hidden="true"><path fillRule="evenodd" d={MARK} /><path d="M18 20h4v11l-2-2.5L18 31Z" /></svg>Priory</span>
      <FactoryName factory={factory} /><Connection />{places}<span className="sp" /><UsageButton /><SearchButton />
      <AddButton onAdd={onAdd} /><ModeButton /><SettingsLink current={current} />
    </header>
  );
});

/** The places, in the top bar from 761 px, else in the bottom bar. */
const Places = memo(function Places({ layout, current, open, unread, tab, bottom }) {
  const places = placesOf(layout, tab).map((panel) => <Place key={panel} panel={panel} current={current} open={open} unread={unread} layout={layout} />);
  return <nav className={bottom ? "tabbar" : "places"} aria-label="Places">{places}</nav>;
});

/**
 * `factory` and `open` are unknown until the views and the desk are read: the frame draws without
 * them. `bottom` is whether the places sit in the bottom bar, below 761 px, as they always do on a phone.
 * `unread` is whether a report waits unread, which puts a dot on Reports.
 */
export const Frame = memo(function Frame({ shell, size, factory, tab = false, layout, open, unread = false, bottom = true, onRetry, onAdd, children }) {
  const strip = <StaleStrip key="strip" onRetry={onRetry} />;
  const compact = size === "compact";
  const below = compact || bottom;
  const places = (at) => <Places layout={layout} current={shell.nav} open={open} unread={unread} tab={tab} bottom={at} />;
  // One tree for every size, so a rotation keeps the page's elements.
  return (
    <>
      {strip}{compact ? null : <TopBar factory={factory} onAdd={onAdd} places={below ? null : places(false)} current={shell.nav} />}
      <main className={compact ? "flat" : shell.grid}>{children}</main>
      {below && shell.nav ? places(true) : null}
    </>
  );
});
