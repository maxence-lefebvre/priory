// A row of Settings (DESIGN.md, Settings): what it sets and for whom, then its control, and the two
// presses a hard act takes.
import { memo, useEffect, useRef, useState } from "react";
import { ARM_MS } from "../asks.js";
import { ARMING_MS } from "../runbookedits.js";
import { failureWords } from "../session.js";
import { timers } from "../times.js";
import { Countdown } from "./Countdown.jsx";
import { Icon } from "./Icon.jsx";

/**
 * `title` and `line` say what the row sets; `children` is its control. `said` replaces the line
 * with what a press just did, in the same place, so nothing under it moves. `as="label"` makes the
 * whole row press its checkbox.
 */
export const SetRow = memo(function SetRow({ title, line, said, children, as: Tag = "div", className = "" }) {
  return (
    <Tag className={`setrow ${className}`.trim()}>
      <div className="setbody"><b>{title}</b>{said ?? (line ? <span className="setline">{line}</span> : null)}</div>
      {children ? <div className="setctl">{children}</div> : null}
    </Tag>
  );
});

/** What a press just did, said in a row's line with Undo, for `UNDO_MS`. */
const UNDO_MS = 5000;

/** `{ text, undo }` for UNDO_MS after each `say`, then null; a new `say` restarts it. */
export function useSaid() {
  const [said, setSaid] = useState(null);
  const timer = useRef(null);
  useEffect(() => () => timers.clear(timer.current), []);
  const say = (text, undo = null) => {
    timers.clear(timer.current);
    setSaid({ text, undo });
    timer.current = timers.set(() => setSaid(null), UNDO_MS);
  };
  const drop = () => {
    timers.clear(timer.current);
    setSaid(null);
  };
  return [said, say, drop];
}

/** The line `useSaid` gives: its words in a status region, then Undo when it has one. */
export const Said = memo(function Said({ said, onUndo }) {
  return <span className="setline setsaid" role="status"><Icon name="check" size="s15" /><span>{said.text}</span>{said.undo ? <button type="button" className="ghost" onClick={onUndo}>Undo</button> : null}</span>;
});

/**
 * A button for an act that is hard to undo: the first press arms it for ARM_MS, and a second press
 * from ARMING_MS after the first does it, so a double tap does nothing it did not mean.
 */
export const SecondPress = memo(function SecondPress({ id, label, again, disabled = false, onPress }) {
  const [armed, setArmed] = useState(null);
  const timer = useRef(null);
  useEffect(() => () => timers.clear(timer.current), []);
  const press = () => {
    if (disabled) return;
    if (!armed) {
      const at = Date.now();
      setArmed(at);
      timer.current = timers.set(() => setArmed(null), ARM_MS);
      return;
    }
    if (Date.now() - armed < ARMING_MS) return;
    timers.clear(timer.current);
    setArmed(null);
    onPress();
  };
  if (armed) return <button type="button" id={id} className="btn danger act armed" onClick={press}><span><small>{`Tap again to ${again}`}</small>{label}</span><Countdown at={armed} /></button>;
  return <button type="button" id={id} className="btn secondary setdanger" aria-disabled={disabled ? "true" : "false"} onClick={press}>{label}</button>;
});

/** A group's read that failed with nothing to show: why, and Retry. */
export const GroupFailed = memo(function GroupFailed({ what, error, onRetry }) {
  return <p className="setrow setfail" role="alert"><Icon name="unplug" size="s15" /><span>{`Could not read ${what}: ${failureWords(error)}.`}</span><button type="button" className="ghost" onClick={onRetry}>Retry</button></p>;
});
