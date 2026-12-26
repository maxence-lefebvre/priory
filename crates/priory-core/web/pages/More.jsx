// More (DESIGN.md, More): a phone's panels past the first four, its abbots, Runbooks, Journals, Settings and the sign-out.
import { memo, useLayoutEffect, useRef, useState } from "react";
import { Icon } from "../components/Icon.jsx";
import { Face } from "../components/Face.jsx";
import { moveId, movedLine } from "../abbots.js";
import { navPanels, panelHref } from "../frame.js";
import { say, useSaveOrder } from "../hooks/useAbbotOrder.js";
import { PANELS } from "../pages.js";
import { signOut } from "../session.js";
import { listClass, usePlace } from "./place.js";

const Link = ({ href, icon, children }) => (
  <li><a href={href}><Icon name={icon} size="s20" />{children}<span className="chev"><Icon name="chevron-right" size="s15" /></span></a></li>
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

export const More = memo(function More({ editing = false }) {
  const { size, layout, abbots = [] } = usePlace();
  const rest = navPanels(layout).slice(4);
  return (
    <div className={listClass(size, "list ")}>
      <div className="top"><h1>More</h1></div>
      <div className="scroll">
        {rest.length ? <ul className="links">{rest.map((panel) => <Link key={panel} href={panelHref(panel, layout)} icon={PANELS[panel][1]}>{PANELS[panel][0]}</Link>)}</ul> : null}
        {abbots.length ? <Abbots abbots={abbots} editing={editing} /> : null}
        <ul className="links">
          <Link href="/work/runbooks" icon="book-open">Runbooks</Link>
          <Link href="/journals" icon="journal">Journals</Link>
          <Link href="/settings/appearance" icon="settings">Appearance</Link>
          <Link href="/settings/notifications" icon="bell">Notifications</Link></ul>
        <div className="signout"><button type="button" className="btn secondary" onClick={() => signOut(null)}><Icon name="lock" size="s20" />Sign out of this device</button></div></div>
    </div>
  );
});
