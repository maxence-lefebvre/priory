// The factory menu (DESIGN.md, Factory menu): what the factory holds besides its places, under its
// name. `/menu` draws it as a page; the name opens it as a sheet over any page. Its addresses draw
// Flows, Memories, Appearance, Notifications and the journals of triggers no abbot owns.
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Face } from "../components/Face.jsx";
import { Icon } from "../components/Icon.jsx";
import { moveId, movedLine } from "../abbots.js";
import { cache } from "../data.js";
import { autopilotWords, plural } from "../desk.js";
import { navPanels, panelHref } from "../frame.js";
import { say, useSaveOrder } from "../hooks/useAbbotOrder.js";
import { useDesk, useStore } from "../hooks/useData.js";
import { useJournals, useOwners } from "../hooks/useJournals.js";
import { journalHref, owned } from "../journals.js";
import { PANELS } from "../pages.js";
import { newest } from "../queries.js";
import { signOut } from "../session.js";
import { ago, clock } from "../times.js";
import { menuShown, opener } from "../components/MenuButton.jsx";
import { SearchButton } from "../components/SearchButton.jsx";
import { Flows } from "./Flows.jsx";
import { Journals } from "./Journals.jsx";
import { Memories } from "./Memories.jsx";
import { NotFound } from "./NotFound.jsx";
import { Settings, THEMES, push } from "./Settings.jsx";
import { listClass, usePlace } from "./place.js";

// Drawn as it renders, since the pages it names import this module's button through their tops.
const SCREENS = { workflows: Flows, memories: Memories, appearance: Settings, notifications: Settings, journals: Journals };
const screenOf = (name) => {
  const Screen = Object.hasOwn(SCREENS, name) ? SCREENS[name] : NotFound;
  return <Screen />;
};

const Row = ({ href, icon, name, meta, mono }) => (
  <li><a href={href}><Icon name={icon} size="s20" /><span className="mrow"><span className={mono ? "mono" : "mname"}>{name}</span>{meta ? <span className="mmeta">{meta}</span> : null}</span><span className="chev"><Icon name="chevron-right" size="s15" /></span></a></li>
);

/** The abbots, each a link, or with "Edit order" a row with up and down buttons until "Done" saves. */
export function Abbots({ abbots, editing: start = false }) {
  const [editing, setEditing] = useState(start);
  const [draft, setDraft] = useState(null);
  const save = useSaveOrder();
  const focus = useRef(null);
  const list = draft ?? abbots;
  // A moved row keeps the focus on its button, or on the other one once it reaches an end.
  useLayoutEffect(() => {
    const wanted = focus.current;
    focus.current = null;
    if (!wanted) return;
    const row = document.querySelector(`[data-abbot="${CSS.escape(wanted.id)}"]`);
    const [up, down] = row?.querySelectorAll("button") ?? [];
    const button = wanted.step < 0 ? (up?.disabled ? down : up) : down?.disabled ? up : down;
    button?.focus();
  });
  const move = (index, step) => {
    const next = moveId(list, index, index + step);
    focus.current = { id: list[index].id, step };
    setDraft(next);
    say(movedLine(list[index].name, index + step, next.length));
  };
  const done = () => {
    const ids = list.map((abbot) => abbot.id);
    if (ids.some((id, index) => id !== abbots[index].id)) save(ids, "Order saved.");
    setDraft(null);
    setEditing(false);
  };
  const toggle = editing ? <button type="button" className="ghost" onClick={done}>Done</button> : <button type="button" className="ghost" onClick={() => setEditing(true)}>Edit order</button>;
  return (
    <section className="abbots" aria-labelledby="abbots-head">
      <div className="ghead"><h2 id="abbots-head">Abbots</h2>{abbots.length > 1 ? toggle : null}</div>
      <ul className="links">{list.map((abbot, index) => editing ? (
        <li key={abbot.id} className="order" data-abbot={abbot.id}><span className="who"><Face name={abbot.name} path={abbot.avatar} />{abbot.name}</span>
          <button type="button" className="step" aria-label={`Move ${abbot.name} up`} disabled={index === 0} onClick={() => move(index, -1)}><Icon name="chevron-up" size="s20" /></button>
          <button type="button" className="step" aria-label={`Move ${abbot.name} down`} disabled={index === list.length - 1} onClick={() => move(index, 1)}><Icon name="chevron-down" size="s20" /></button></li>
      ) : (
        <li key={abbot.id}><a href={`/abbots/${encodeURIComponent(abbot.id)}`}><Face name={abbot.name} path={abbot.avatar} />{abbot.name}<span className="chev"><Icon name="chevron-right" size="s15" /></span></a></li>
      ))}</ul>
    </section>
  );
}

const MODE_WORDS = { system: "follows the system", light: "light", dark: "dark" };

/** What the menu lists: the factory's own pages, on a phone the panels past the first four and the abbots, the journals no abbot owns and the sign-out. */
export const MenuList = memo(function MenuList({ heading: Heading = "h1", editing = false }) {
  const { size, layout, abbots: ordered, factory } = usePlace();
  const abbots = ordered ?? [];
  const desk = useDesk().data;
  const candidates = desk?.items.find((item) => item.kind === "memories")?.candidates;
  const pilot = desk?.autopilot;
  const journals = useJournals().data?.journals;
  const { status } = useStore(push);
  const owners = useOwners(ordered);
  const free = owners && journals?.filter((journal) => !owned(journal.trigger, owners));
  const flows = newest(cache, "flows")?.workflows;
  const phone = size !== "wide";
  const rest = phone ? navPanels(layout).slice(4).filter((panel) => panel !== "workflow") : [];
  const root = document.documentElement.dataset;
  const theme = THEMES.find(([key]) => key === root.theme)?.[1] ?? "Graphite";
  return (
    <>
      <div className="fhead"><Heading id="menu-title">{factory ?? "This factory"}</Heading>{phone ? <SearchButton compact /> : null}</div>
      <ul className="links">
        <Row href="/menu/workflows" icon="workflow" name="Workflows" meta={flows ? `${flows.length}, drawn step by step` : "Drawn step by step"} />
        <Row href="/menu/memories" icon="brain" name="Memories" meta={candidates ? (candidates.length ? `${plural(candidates.length, "candidate")} on your Desk` : "No candidate waits") : null} />
        <Row href="/runbooks" icon="book-open" name="Runbooks" />
        <Row href="/" icon="bot" name="Autopilot" meta={desk ? (pilot ? autopilotWords(pilot, {}, { clock, ago }) : "Off") : null} />
        <Row href="/menu/appearance" icon="settings" name="Appearance" meta={`${theme}, ${MODE_WORDS[root.mode] ?? root.mode}`} />
        <Row href="/menu/notifications" icon="bell" name="Notifications" meta={status === "on" ? "On for this device" : status === "off" ? "Off for this device" : null} />
        <Row href="/menu/journals" icon="journal" name="Journals" meta={journals ? plural(journals.length, "trigger") : null} />
      </ul>
      {rest.length ? <ul className="links">{rest.map((panel) => <Row key={panel} href={panelHref(panel, layout)} icon={PANELS[panel][1]} name={PANELS[panel][0]} />)}</ul> : null}
      {phone && abbots.length ? <Abbots abbots={abbots} editing={editing} /> : null}
      {free?.length ? (
        <section aria-labelledby="free-head"><div className="ghead"><h2 id="free-head">Journals with no abbot</h2></div>
          <ul className="links">{free.map((journal) => <Row key={journal.trigger} href={journalHref(journal.trigger, "entries", owners)} icon="journal" name={journal.trigger} meta={journal.summary} mono />)}</ul></section>
      ) : null}
      <div className="signout"><button type="button" className="btn secondary" onClick={() => signOut(null)}><Icon name="lock" size="s20" />Sign out of this device</button></div>
    </>
  );
});

/** The `/menu` page and the pages under it. */
export const Menu = memo(function Menu({ editing = false }) {
  const { size, at } = usePlace();
  if (!at.menu) return <div className={listClass(size, "list ")}><div className="scroll menu-page"><MenuList editing={editing} /></div></div>;
  return screenOf(at.menu);
});

/** The sheet the factory's name opens. A link in it closes it as it opens its page, and closing hands focus back to the name. */
export const MenuSheet = memo(function MenuSheet() {
  const open = useStore(menuShown);
  const { href } = usePlace();
  // Back, or any move to another page, closes it: the page under it changed.
  useEffect(() => {
    const dialog = document.getElementById("menu");
    if (dialog.open) dialog.close();
  }, [href]);
  useEffect(() => {
    const dialog = document.getElementById("menu");
    const clicked = (event) => { if (event.target === dialog || event.target.closest?.("a[href]")) dialog.close(); };
    const closed = () => {
      menuShown.set(false);
      opener()?.focus();
    };
    dialog.addEventListener("click", clicked);
    dialog.addEventListener("close", closed);
    return () => {
      dialog.removeEventListener("click", clicked);
      dialog.removeEventListener("close", closed);
      if (dialog.open) dialog.close();
    };
  }, []);
  // The page's live region is inert behind the modal sheet, so the sheet says what Edit order did in its own.
  return createPortal(open ? <><MenuList heading="h2" /><p className="sr announce" aria-live="polite" /></> : null, document.getElementById("menu"));
});
