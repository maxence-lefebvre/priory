// The abbots on the rail (DESIGN.md, Abbot panel): a press held 150 ms, then moved, lifts one to drag
// it while the others make way, and Alt+Up and Alt+Down move the focused one. Each move saves at once.
import { useLayoutEffect, useRef, useState } from "react";
import { DragDropProvider } from "@dnd-kit/react";
import { isSortable, useSortable } from "@dnd-kit/react/sortable";
import { Accessibility, Feedback, PointerSensor } from "@dnd-kit/dom";
import { moveId, movedLine, stepOf } from "../abbots.js";
import { HoldThenMove } from "../hold.js";
import { useSaveOrder } from "../hooks/useAbbotOrder.js";
import { Face } from "./Face.jsx";

// --dur-2 and --ease-out (DESIGN.md, Motion). dnd-kit makes both 0 under prefers-reduced-motion.
const SLIDE = { duration: 160, easing: "cubic-bezier(0.2, 0, 0, 1)" };
const sensors = [PointerSensor.configure({ activationConstraints: () => [new HoldThenMove()] })];
// No keyboard sensor, so Space and Enter open the abbot, and the rail's own live region speaks.
const plugins = (defaults) => defaults.filter((plugin) => plugin !== Accessibility).map((plugin) => (plugin === Feedback ? Feedback.configure({ dropAnimation: SLIDE }) : plugin));

function Abbot({ abbot, index, current, here, rows, onKey }) {
  const { ref } = useSortable({ id: abbot.id, index, transition: { ...SLIDE, idle: true } });
  const pressed = useRef(false);
  return (
    <a
      ref={(row) => {
        ref(row);
        if (row) rows.current.set(abbot.id, row);
        else rows.current.delete(abbot.id);
      }}
      className="abbot"
      href={`/abbots/${encodeURIComponent(abbot.id)}`}
      aria-current={current === "abbots" && here === abbot.id ? "page" : "false"}
      aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
      draggable={false}
      onDragStart={(event) => event.preventDefault()}
      onPointerDown={(event) => (pressed.current = event.button === 0)}
      onPointerUp={() => (pressed.current = false)}
      onPointerCancel={() => (pressed.current = false)}
      onContextMenu={(event) => pressed.current && event.preventDefault()}
      onKeyDown={(event) => onKey(event, index)}
    >
      <Face name={abbot.name} path={abbot.avatar} />
      <span className="name">{abbot.name}</span>
    </a>
  );
}

export function RailAbbots({ abbots, current, here }) {
  const save = useSaveOrder();
  const rows = useRef(new Map());
  const focus = useRef(null);
  // A move draws before the saved order comes back; a new list from the server replaces it.
  const [local, setLocal] = useState(null);
  const shown = local?.base === abbots ? local.list : abbots;

  // A row React moved loses the focus: give it back to the abbot the keys moved.
  useLayoutEffect(() => {
    const id = focus.current;
    focus.current = null;
    if (id) rows.current.get(id)?.focus();
  });

  const move = (from, to) => {
    if (to === from || to < 0 || to >= shown.length) return;
    const list = moveId(shown, from, to);
    setLocal({ base: abbots, list });
    save(list.map((abbot) => abbot.id), movedLine(shown[from].name, to, list.length));
  };

  const key = (event, index) => {
    const step = stepOf(event);
    if (!step) return;
    event.preventDefault();
    move(index, index + step);
    focus.current = shown[index].id;
  };

  const drop = ({ operation, canceled }) => {
    if (!canceled && isSortable(operation.source)) move(operation.source.initialIndex, operation.source.index);
  };

  return (
    <DragDropProvider sensors={sensors} plugins={plugins} onDragEnd={drop}>
      {shown.map((abbot, index) => (
        <Abbot key={abbot.id} abbot={abbot} index={index} current={current} here={here} rows={rows} onKey={key} />
      ))}
    </DragDropProvider>
  );
}
