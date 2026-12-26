// The abbots in the person's order (DESIGN.md, Abbot panel), on the rail and on the Abbots page: a
// press held 150 ms, then moved, lifts one to drag it while the others make way, and Alt+Up and
// Alt+Down move the focused one. Each move saves at once. Edit order does the same with buttons.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { DragDropProvider, useDragDropManager } from "@dnd-kit/react";
import { useComputed } from "@dnd-kit/react/hooks";
import { isSortable, useSortable } from "@dnd-kit/react/sortable";
import { Accessibility, Feedback, PointerSensor } from "@dnd-kit/dom";
import { moveById, moveId, movedLine, stepOf, turnOf } from "../abbots.js";
import { HoldThenMove } from "../hold.js";
import { say, useSaveOrder } from "../hooks/useAbbotOrder.js";
import { useDesk } from "../hooks/useData.js";
import { useAbbotList } from "../hooks/useJournals.js";
import { useMinute } from "../hooks/useScreen.js";
import { Face } from "./Face.jsx";
import { Icon } from "./Icon.jsx";

// --dur-2 and --ease-out (DESIGN.md, Motion). dnd-kit makes both 0 under prefers-reduced-motion.
export const SLIDE = { duration: 160, easing: "cubic-bezier(0.2, 0, 0, 1)" };
export const sensors = [PointerSensor.configure({ activationConstraints: () => [new HoldThenMove()] })];
// No keyboard sensor, so Space and Enter open the abbot, and the rail's own live region speaks.
export const plugins = (defaults) => defaults.filter((plugin) => plugin !== Accessibility).map((plugin) => (plugin === Feedback ? Feedback.configure({ dropAnimation: SLIDE }) : plugin));

// During a drag, Escape cancels it and must not reach the page's own Escape, which closes an open ask.
// dnd-kit hears it on the row or on the body, so a listener on the body stops it before the document.
export const keepEscape = (event) => event.key === "Escape" && event.stopPropagation();

// Calls `settled` with dnd-kit's manager each time it is idle again: after a drop has settled, and after
// a cancel has put the rows back where they were.
export function Settled({ settled }) {
  const manager = useDragDropManager();
  const idle = useComputed(() => manager?.dragOperation.status.idle ?? true, [manager]).value;
  useEffect(() => {
    if (idle && manager) settled(manager);
  }, [idle, manager, settled]);
  return null;
}

function Abbot({ abbot, index, className, current, rows, onKey, children }) {
  const { ref } = useSortable({ id: abbot.id, index, transition: { ...SLIDE, idle: true } });
  // A row's own context menu is off during a press. dnd-kit captures the pointer on the body, so the
  // press ends wherever the pointer is let go.
  const pressed = useRef(false);
  const press = (event) => {
    if (event.button !== 0) return;
    pressed.current = true;
    const off = new AbortController();
    const end = () => {
      pressed.current = false;
      off.abort();
    };
    window.addEventListener("pointerup", end, { capture: true, signal: off.signal });
    window.addEventListener("pointercancel", end, { capture: true, signal: off.signal });
  };
  return (
    <a
      ref={(row) => {
        ref(row);
        if (row) rows.current.set(abbot.id, row);
        else rows.current.delete(abbot.id);
      }}
      className={className}
      href={`/abbots/${encodeURIComponent(abbot.id)}`}
      aria-current={current ? "page" : "false"}
      aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
      draggable={false}
      onDragStart={(event) => event.preventDefault()}
      onPointerDown={press}
      onContextMenu={(event) => pressed.current && event.preventDefault()}
      onKeyDown={(event) => onKey(event, index)}
    >
      {children}
    </a>
  );
}

/** `abbots` as links of `className`, each drawn by `row`, in an order the person drags. `current` names the open one. */
export function SortedAbbots({ abbots, className, current = null, row }) {
  const save = useSaveOrder();
  const rows = useRef(new Map());
  const focus = useRef(null);
  // A move draws before the saved order comes back; a new list from the server replaces it.
  const [local, setLocal] = useState(null);
  const live = local?.base === abbots ? local.list : abbots;
  // A drag holds the rows in the order it started from, since dnd-kit moves them in the page itself.
  // React draws a newer order, or a refused save, once dnd-kit is idle again.
  const [held, setHeld] = useState(null);
  const shown = held ? held.list : live;

  useEffect(() => () => document.body.removeEventListener("keydown", keepEscape), []);

  // A row React moved loses the focus: give it back to the abbot the keys moved.
  useLayoutEffect(() => {
    const id = focus.current;
    focus.current = null;
    if (id) rows.current.get(id)?.focus();
  });

  const saveList = (list, name, to) => {
    setLocal({ base: abbots, list });
    save(list.map((abbot) => abbot.id), movedLine(name, to, list.length));
  };

  const key = (event, index) => {
    const step = stepOf(event);
    if (!step || held) return;
    event.preventDefault();
    const to = index + step;
    focus.current = shown[index].id;
    if (to >= 0 && to < shown.length) saveList(moveId(shown, index, to), shown[index].name, to);
  };

  const lift = ({ operation }) => {
    if (!isSortable(operation.source)) return;
    document.body.addEventListener("keydown", keepEscape);
    setHeld({ list: shown, id: operation.source.id });
  };

  // The move goes by the dragged abbot's id, onto the newest order, so an order another device saved
  // during the drag keeps its change. The held rows take the place dnd-kit already moved the row to.
  const drop = ({ operation, canceled }) => {
    const { source } = operation;
    // A drop back in its own place saves nothing, so a move another device made to it stays.
    if (canceled || !isSortable(source) || !held || source.index === source.initialIndex) return;
    const to = source.index;
    setHeld({ ...held, list: moveById(held.list, source.id, to) });
    const place = (list) => list.findIndex((abbot) => abbot.id === source.id);
    const list = moveById(live, source.id, to);
    if (place(live) !== -1 && place(list) !== place(live)) saveList(list, list[place(list)].name, place(list));
  };

  // dnd-kit is idle: draw the newest order. dnd-kit gives the focus back only after a keyboard drag,
  // so give it to the dragged abbot, unless the person has put it somewhere since. A row dnd-kit
  // moved in the page lost its focus to the body.
  const settled = (manager) => {
    if (!held || !manager.dragOperation.status.idle) return;
    document.body.removeEventListener("keydown", keepEscape);
    if (document.activeElement === document.body) focus.current = held.id;
    setHeld(null);
  };

  return (
    <DragDropProvider sensors={sensors} plugins={plugins} onBeforeDragStart={lift} onDragEnd={drop}>
      <Settled settled={settled} />
      {shown.map((abbot, index) => (
        <Abbot key={abbot.id} abbot={abbot} index={index} className={className} current={abbot.id === current} rows={rows} onKey={key}>{row(abbot)}</Abbot>
      ))}
    </DragDropProvider>
  );
}

/** What each abbot's panel says of its turn, by id, once the abbots are read. */
export function useTurns(wanted = true) {
  const listed = useAbbotList(wanted).data?.abbots;
  const now = useMinute() * 60000;
  return new Map(listed?.map((panel) => [panel.id, { panel, turn: turnOf(panel, now) }]));
}

/** What the rail says after an abbot's name: how many of its items wait on the person, if any. */
export const yoursWord = (count) => (count ? `, ${count} yours` : "");

/**
 * The rail's group: its head opens the Abbots page, and each abbot shows how many of its items wait
 * on the person, as the desk it already reads counts them, so the rail reads no panel.
 */
export function RailAbbots({ abbots, current, here }) {
  const counts = useDesk().data?.abbots ?? {};
  if (!abbots.length) return null;
  const open = current === "abbots" ? here ?? "" : null;
  const row = (abbot) => {
    const yours = counts[abbot.id];
    return (<><Face name={abbot.name} path={abbot.avatar} /><span className="name">{abbot.name}</span>
      {yours ? <span className="badge num" aria-hidden="true">{yours}</span> : null}<span className="sr">{yoursWord(yours)}</span></>);
  };
  return (
    <>
      <a className="rhead" href="/abbots" aria-current={open === "" ? "page" : "false"}><Icon name="users" size="s20" />Abbots</a>
      <SortedAbbots abbots={abbots} className="abbot" current={open} row={row} />
    </>
  );
}

/**
 * The abbots under `title`, drawn by `children`, or with "Edit order" a row with up and down
 * buttons for each until "Done" saves. With `foot`, the button sits under the rows.
 */
export function OrderList({ abbots, title, editing: start = false, foot = false, children }) {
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
    if (ids.some((id, index) => id !== abbots[index]?.id)) save(ids, "Order saved.");
    setDraft(null);
    setEditing(false);
  };
  const toggle = editing ? <button type="button" className="ghost" onClick={done}>Done</button> : <button type="button" className="ghost" onClick={() => setEditing(true)}>Edit order</button>;
  const head = <div className="ghead">{title}{abbots.length > 1 ? toggle : null}</div>;
  return (
    <section className="abbots" aria-label="Abbots">
      {foot ? null : head}
      {editing ? <ul className="links">{list.map((abbot, index) => (
        <li key={abbot.id} className="order" data-abbot={abbot.id}><span className="who"><Face name={abbot.name} path={abbot.avatar} />{abbot.name}</span>
          <button type="button" className="step" aria-label={`Move ${abbot.name} up`} disabled={index === 0} onClick={() => move(index, -1)}><Icon name="chevron-up" size="s20" /></button>
          <button type="button" className="step" aria-label={`Move ${abbot.name} down`} disabled={index === list.length - 1} onClick={() => move(index, 1)}><Icon name="chevron-down" size="s20" /></button></li>
      ))}</ul> : children}
      {foot ? head : null}
    </section>
  );
}
