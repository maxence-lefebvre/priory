// The factory menu (DESIGN.md, Factory menu): what the factory holds besides its places, under its
// name. `/menu` draws it as a page; the name opens it as a sheet over any page. Its addresses draw
// Flows, Memories, Appearance, Notifications and the journals of triggers no abbot owns.
import { memo, useEffect } from "react";
import { createPortal } from "react-dom";
import { Face } from "../components/Face.jsx";
import { Icon } from "../components/Icon.jsx";
import { cache } from "../data.js";
import { autopilotWords, plural } from "../desk.js";
import { OrderList } from "../components/RailAbbots.jsx";
import { useDesk, useStore } from "../hooks/useData.js";
import { useJournals, useOwners } from "../hooks/useJournals.js";
import { journalHref, ownerOf } from "../journals.js";
import { newest } from "../queries.js";
import { signOut } from "../session.js";
import { ago, clock } from "../times.js";
import { menuShown, opener } from "../components/MenuButton.jsx";
import { SearchButton } from "../components/SearchButton.jsx";
import { closeOnBack } from "../sheets.js";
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

/**
 * The abbots, each a link with how many of its items wait on the person, or with "Edit order" a row
 * with up and down buttons until "Done" saves.
 */
const Abbots = ({ abbots, counts = {}, editing = false }) => (
  <OrderList abbots={abbots} editing={editing} title={<h2>Abbots</h2>}>
    <ul className="links">{abbots.map((abbot) => <li key={abbot.id}><a href={`/abbots/${encodeURIComponent(abbot.id)}`}><Face name={abbot.name} path={abbot.avatar} />{abbot.name}{counts[abbot.id] ? <span className="tag yours num">{`${counts[abbot.id]} yours`}</span> : null}<span className="chev"><Icon name="chevron-right" size="s15" /></span></a></li>)}</ul>
  </OrderList>
);

const MODE_WORDS = { system: "follows the system", light: "light", dark: "dark" };

/**
 * What the menu lists: the factory's own pages, the abbots, the journals no abbot owns and the sign-out.
 * As the page Settings opens it is titled Settings, with the factory's name beside it; as the sheet
 * the factory's name opens, it is titled with that name.
 */
const MenuList = memo(function MenuList({ page = true, editing = false }) {
  const { size, abbots: ordered, factory } = usePlace();
  const abbots = ordered ?? [];
  const desk = useDesk().data;
  const candidates = desk?.items.find((item) => item.kind === "memories")?.candidates;
  const pilot = desk?.autopilot;
  const journals = useJournals().data?.journals;
  const { status } = useStore(push);
  const owners = useOwners();
  const free = owners && journals?.filter((journal) => !ownerOf(journal.trigger, owners));
  const flows = newest(cache, "flows")?.workflows;
  const phone = size !== "wide";
  const root = document.documentElement.dataset;
  const theme = THEMES.find(([key]) => key === root.theme)?.[1] ?? "Cobalt";
  return (
    <>
      <div className="fhead">{page ? <div className="ftitle"><h1 id="menu-title">Settings</h1>{factory ? <span className="fac">{factory}</span> : null}</div> : <h2 id="menu-title">{factory ?? "This factory"}</h2>}{phone ? <SearchButton compact /> : null}</div>
      <ul className="links">
        <Row href="/menu/workflows" icon="workflow" name="Workflows" meta={flows ? `${flows.length}, drawn step by step` : "Drawn step by step"} />
        <Row href="/menu/memories" icon="brain" name="Memories" meta={candidates ? (candidates.length ? `${plural(candidates.length, "candidate")} on your Desk` : "No candidate waits") : null} />
        <Row href="/work/runbooks" icon="book-open" name="Runbooks" />
        <Row href="/" icon="bot" name="Autopilot" meta={desk ? (pilot ? autopilotWords(pilot, {}, { clock, ago }) : "Off") : null} />
        <Row href="/menu/appearance" icon="settings" name="Appearance" meta={`${theme}, ${MODE_WORDS[root.mode] ?? root.mode}`} />
        <Row href="/menu/notifications" icon="bell" name="Notifications" meta={status === "on" ? "On for this device" : status === "off" ? "Off for this device" : null} />
        <Row href="/menu/journals" icon="journal" name="Journals" meta={journals ? plural(journals.length, "trigger") : null} />
      </ul>
      {abbots.length ? <Abbots abbots={abbots} counts={desk?.abbots} editing={editing} /> : null}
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
  // The person's own Back or Forward closes it; the app's own moves under it keep it open.
  useEffect(() => closeOnBack(document.getElementById("menu")), []);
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
  return createPortal(open ? <><MenuList page={false} /><p className="sr announce" aria-live="polite" /></> : null, document.getElementById("menu"));
});
