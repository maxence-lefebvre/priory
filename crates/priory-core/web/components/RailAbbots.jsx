// The abbots on the rail (DESIGN.md, Abbot panel): a press held 150 ms, then moved, lifts one to drag
// it, and Alt+Up and Alt+Down move the focused one. Each move saves at once.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { moveId, movedLine, pressPhase, stepOf } from "../abbots.js";
import { useSaveOrder } from "../hooks/useAbbotOrder.js";
import { Face } from "./Face.jsx";

export const HOLD = 150;

/** Where a drag at `y` drops among rows whose middles are `mids`: the gap before row N, or after the last. */
export const slotAt = (mids, y) => mids.filter((mid) => mid < y).length;
/** The place the dragged row from `from` takes when dropped in gap `slot`. */
export const placeOf = (from, slot) => (slot > from ? slot - 1 : slot);

export function RailAbbots({ abbots, current, here }) {
  const save = useSaveOrder();
  const rows = useRef(new Map());
  const press = useRef(null);
  const dragging = useRef(null);
  const [drag, setDragState] = useState(null);
  const after = useRef(null);
  const swallow = useRef(false);
  // A move draws before the saved order comes back; a new list from the server replaces it.
  const [local, setLocal] = useState(null);
  const shown = local?.base === abbots ? local.list : abbots;

  const setDrag = (next) => {
    dragging.current = next;
    setDragState(next);
  };

  const move = (from, to, focus) => {
    const top = rows.current.get(shown[from].id)?.getBoundingClientRect().top;
    after.current = { id: shown[from].id, top, focus };
    if (to === from) return;
    const list = moveId(shown, from, to);
    setLocal({ base: abbots, list });
    save(list.map((abbot) => abbot.id), movedLine(shown[from].name, to, list.length));
  };

  // The dropped row settles from where it was let go, and a moved row keeps the focus.
  useLayoutEffect(() => {
    const settled = after.current;
    if (!settled || dragging.current) return;
    after.current = null;
    const row = rows.current.get(settled.id);
    if (!row) return;
    if (settled.focus) row.focus();
    const from = settled.top - row.getBoundingClientRect().top;
    if (!from) return;
    row.style.transition = "none";
    row.style.transform = `translateY(${from}px)`;
    row.getBoundingClientRect();
    row.style.transition = "";
    row.style.transform = "";
  });

  const end = (drop) => {
    const held = dragging.current;
    if (!held) return;
    setDrag(null);
    swallow.current = true;
    move(held.from, drop ? placeOf(held.from, held.slot) : held.from, false);
  };

  useEffect(() => {
    if (!drag) return undefined;
    const escape = (event) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      end(false);
    };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  });

  const lift = (pressed, index) => {
    const mids = shown.map((abbot) => {
      const box = rows.current.get(abbot.id).getBoundingClientRect();
      return box.top + box.height / 2;
    });
    try {
      pressed.row.setPointerCapture(pressed.pointer);
    } catch {
      // The pointer is already gone: the drop comes with no capture.
    }
    setDrag({ id: shown[index].id, from: index, slot: index, y: pressed.y, dy: 0, mids });
  };

  const release = () => {
    if (press.current) clearTimeout(press.current.timer);
    press.current = null;
  };

  // Once held, a touch's moves drag the row instead of scrolling the rail: a browser reads
  // touch-action as the touch starts, before the hold.
  const [touch] = useState(() => (event) => {
    if (event.cancelable && (press.current?.phase === "armed" || dragging.current)) event.preventDefault();
  });
  const watchTouch = (on) => {
    if (on) window.addEventListener("touchmove", touch, { passive: false });
    else window.removeEventListener("touchmove", touch);
  };
  useEffect(() => () => window.removeEventListener("touchmove", touch), [touch]);

  const down = (event, index) => {
    swallow.current = false;
    release();
    if (event.button !== 0 || shown.length < 2) return;
    const pressed = { row: event.currentTarget, pointer: event.pointerId, x: event.clientX, y: event.clientY, index, phase: "pressed" };
    pressed.timer = setTimeout(() => {
      pressed.phase = pressPhase(pressed.phase, "hold");
    }, HOLD);
    press.current = pressed;
    watchTouch(true);
  };

  const moveTo = (event) => {
    const pressed = press.current;
    if (pressed) {
      const phase = pressPhase(pressed.phase, "move", Math.hypot(event.clientX - pressed.x, event.clientY - pressed.y));
      if (phase === "lifted") {
        release();
        lift(pressed, pressed.index);
      } else if (phase) pressed.phase = phase;
      else release();
    }
    const held = dragging.current;
    if (held) setDrag({ ...held, dy: event.clientY - held.y, slot: slotAt(held.mids, event.clientY) });
  };

  const up = (drop) => {
    release();
    watchTouch(false);
    end(drop);
  };

  const key = (event, index) => {
    const step = stepOf(event);
    if (!step) return;
    event.preventDefault();
    const to = index + step;
    if (to >= 0 && to < shown.length) move(index, to, true);
  };

  const target = drag && placeOf(drag.from, drag.slot) !== drag.from ? drag.slot : null;
  return shown.map((abbot, index) => {
    const lifted = drag?.id === abbot.id;
    const line = target === index ? " drop-before" : target === shown.length && index === shown.length - 1 ? " drop-after" : "";
    return (
      <a
        key={abbot.id}
        ref={(row) => (row ? rows.current.set(abbot.id, row) : rows.current.delete(abbot.id))}
        className={`abbot${lifted ? " lifted" : ""}${line}`}
        href={`/abbots/${encodeURIComponent(abbot.id)}`}
        aria-current={current === "abbots" && here === abbot.id ? "page" : "false"}
        aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
        draggable={false}
        style={lifted ? { transform: `translateY(${drag.dy}px)` } : undefined}
        onPointerDown={(event) => down(event, index)}
        onPointerMove={moveTo}
        onPointerUp={() => up(true)}
        onPointerCancel={() => up(false)}
        onDragStart={(event) => event.preventDefault()}
        onContextMenu={(event) => (press.current || dragging.current) && event.preventDefault()}
        onClick={(event) => {
          if (!swallow.current) return;
          swallow.current = false;
          event.preventDefault();
        }}
        onKeyDown={(event) => key(event, index)}
      >
        <Face name={abbot.name} path={abbot.avatar} />{abbot.name}
      </a>
    );
  });
}
