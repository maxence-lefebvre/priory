// The frame around a page: the stale strip, the top bar, the navigation and the grid the page sits in.
import { memo, useCallback, useSyncExternalStore } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { navPanels, panelHref } from "../frame.js";
import { PANELS } from "../pages.js";
import { oldestRead, unread } from "../queries.js";
import { failureWords, session } from "../session.js";
import { ago } from "../times.js";
import { useStore } from "../hooks/useData.js";
import { useMinute } from "../hooks/useScreen.js";
import { Icon } from "./Icon.jsx";
import { RailAbbots } from "./RailAbbots.jsx";
import { MenuButton } from "./MenuButton.jsx";
import { SearchButton } from "./SearchButton.jsx";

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

export const StaleStrip = memo(function StaleStrip({ onRetry }) {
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

const TopBar = memo(function TopBar({ factory, onAdd }) {
  return (
    <header className="wtop">
      <MenuButton factory={factory} /><Connection /><span className="sp" /><SearchButton />
      <button type="button" className="addtop" data-action="add-open" aria-label="Add a task" aria-keyshortcuts="N" aria-haspopup="dialog" onClick={onAdd}><Icon name="plus" size="s20" />Add</button>
    </header>
  );
});

const Tab = memo(function Tab({ panel, current, open, layout }) {
  const [label, name] = PANELS[panel];
  return (
    <a href={panelHref(panel, layout)} aria-current={current === panel ? "page" : "false"}>
      <Icon name={name} size="s20" />{label}{panel === "desk" && open ? <span className="badge num" aria-label={`${open} ${open === 1 ? "turn" : "turns"} yours`}>{open}</span> : null}
    </a>
  );
});

/**
 * The navigation: a rail on a wide screen, else a bar of the first four panels, Abbots in a factory
 * that has one, and the factory menu. On a phone Flows is in the menu, which lists it first.
 */
export const Nav = memo(function Nav({ layout, current, rail, open, abbots = [], here = null, tab = false, folded = false }) {
  const panels = navPanels(layout);
  const shown = rail ? panels : panels.filter((panel) => panel !== "workflow").slice(0, 4);
  // Runbooks live under Work: on a wide screen their own link is the current one.
  const runbooks = rail && current === "work" && here === "runbooks";
  const tabs = shown.map((panel) => <Tab key={panel} panel={panel} current={runbooks ? null : current} open={open} layout={layout} />);
  const menu = current === "menu";
  const settings = menu && (here === "appearance" || here === "notifications");
  const journals = current === "journals" || (menu && here === "journals");
  if (rail) return <nav className={folded ? "rail folded" : "rail"} aria-label="Panels">{tabs}<RailAbbots abbots={abbots} current={current} here={here} /><a className="runbooks" href="/work/runbooks" aria-current={runbooks ? "page" : "false"}><Icon name="book-open" size="s20" />Runbooks</a><a className="journals" href="/menu/journals" aria-current={journals ? "page" : "false"}><Icon name="journal" size="s20" />Journals</a><a className="settings" href="/menu/appearance" aria-current={settings ? "page" : "false"}><Icon name="settings" size="s20" />Settings</a></nav>;
  const abbotsTab = tab ? <a href="/abbots" aria-current={current === "abbots" ? "page" : "false"}><Icon name="users" size="s20" />Abbots</a> : null;
  const away = menu || journals || (!tab && current === "abbots") || (PANELS[current] && !shown.includes(current));
  return <nav className="tabbar" aria-label="Panels">{tabs}{abbotsTab}<a href="/menu" aria-current={away ? "page" : "false"}><Icon name="more" size="s20" />Menu</a></nav>;
});

/** `factory` and `open` are unknown until the views and the desk are read: the frame draws without them. */
export const Frame = memo(function Frame({ shell, size, factory, abbots, tab = false, here, layout, open, onRetry, onAdd, children }) {
  const strip = <StaleStrip key="strip" onRetry={onRetry} />;
  const compact = size === "compact";
  const wide = size === "wide";
  // One tree for every size, so a rotation keeps the page's elements.
  return (
    <>
      {strip}{compact ? null : <TopBar factory={factory} onAdd={onAdd} />}
      <main className={compact ? "flat" : shell.grid}>{wide ? <Nav rail layout={layout} current={shell.nav} open={open} abbots={abbots} here={here} folded={shell.grid.includes("reviewing")} /> : null}{children}</main>
      {wide || !shell.nav ? null : <Nav layout={layout} current={shell.nav} open={open} tab={tab} />}
    </>
  );
});
