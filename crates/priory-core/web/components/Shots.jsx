// The task's screenshots on the review page (DESIGN.md, Review): each large, its before beside it
// when there is one, and the person's pins on points of it. A picture is a button: a click or a tap
// pins a note where it lands, and the keyboard moves a cross with the arrows and pins with Enter.
import { memo, useState } from "react";
import { useShot } from "../hooks/useReview.js";
import { pointOf, screenName } from "../reviewdrafts.js";
import { Icon } from "./Icon.jsx";
import { Segmented } from "./Segmented.jsx";

const STEP = 0.02;
const pct = (value) => `${(value * 100).toFixed(2)}%`;

/** One picture with its pins, and while it has the focus, the cross the keyboard moves. */
const Picture = memo(function Picture({ item, name, pins, pending, onPoint }) {
  const read = useShot(item.id);
  const [cross, setCross] = useState(null);
  const onKeyDown = (event) => {
    const moves = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
    const move = moves[event.key];
    const at = cross ?? { x: 0.5, y: 0.5 };
    if (move) {
      event.preventDefault();
      event.stopPropagation();
      const by = event.shiftKey ? STEP * 5 : STEP;
      setCross({ x: Math.min(Math.max(at.x + move[0] * by, 0), 1), y: Math.min(Math.max(at.y + move[1] * by, 0), 1) });
    } else if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      event.stopPropagation();
      onPoint(item, at);
    }
  };
  const failed = read.isError;
  return (
    <figure className="shot">
      <button type="button" className="shotpic" aria-label={`${name}. Press Enter to pin a note at the cross, which the arrow keys move.`} disabled={!read.data}
        onFocus={() => setCross((now) => now ?? { x: 0.5, y: 0.5 })} onBlur={() => setCross(null)} onKeyDown={onKeyDown}
        onClick={(event) => {
          // A click with no pointer, such as a screen reader's, pins at the cross.
          if (event.detail === 0) onPoint(item, cross ?? { x: 0.5, y: 0.5 });
          else onPoint(item, pointOf(event.clientX, event.clientY, event.currentTarget.getBoundingClientRect()));
        }}>
        {read.data ? <img src={read.data} alt="" draggable={false} /> : <span className="shotwait" aria-hidden="true" />}
        {pins.map((pin) => <span key={pin.key} className={`pin${pin.pending ? " pending" : ""}`} style={{ left: pct(pin.x), top: pct(pin.y) }} aria-hidden="true">{pin.number}</span>)}
        {pending ? <span className="pin pending" style={{ left: pct(pending.x), top: pct(pending.y) }} aria-hidden="true">+</span> : null}
        {cross ? <span className="cross" style={{ left: pct(cross.x), top: pct(cross.y) }} aria-hidden="true" /> : null}
      </button>
      {failed ? <p className="note fail" role="status">{`This screenshot did not load: ${read.error.message}. `}<button type="button" className="ghost" onClick={() => read.refetch()}>Retry</button></p> : null}
    </figure>
  );
});

/**
 * `screens` from `screensOf`, `at` the one on screen, `pins` the shot drafts by evidence id, each
 * `{ key, number, x, y }`, `writing` the pin being written, and `onPoint(item, point)` a new pin.
 * `notes` is what lists the screen's notes and the box under the pictures.
 */
export const Shots = memo(function Shots({ screens, at, onAt, pins, writing, onPoint, notes, wide, onDiff }) {
  const [side, setSide] = useState("after");
  const screen = screens[at] ?? screens[0];
  if (!screen) return <p className="note pad">This task has no screenshot.</p>;
  const name = (item, which) => screenName(item, `${which}, ${at + 1} of ${screens.length}`);
  const pending = (item) => (writing?.evidence === item.id ? writing : null);
  const picture = (item, which) => <Picture key={`${which}:${item.id}`} item={item} name={name(item, which)} pins={pins.get(item.id) ?? []} pending={pending(item)} onPoint={onPoint} />;
  const both = Boolean(screen.before);
  const shown = !both || wide ? null : side;
  const bar = (
    <div className="shotbar">
      <button type="button" className="ghost icon" aria-label="Previous screenshot" aria-keyshortcuts="[" disabled={at === 0} onClick={() => onAt(at - 1)}><Icon name="chevron-left" size="s15" /></button>
      <p className="shotname"><b>{`${at + 1} of ${screens.length}`}</b>{`: ${screenName(screen.after)}`}<span>{wide ? "Click the picture to pin a note." : "Tap the picture to pin a note."}</span></p>
      <button type="button" className="ghost icon" aria-label="Next screenshot" aria-keyshortcuts="]" disabled={at >= screens.length - 1} onClick={() => onAt(at + 1)}><Icon name="chevron-right" size="s15" /></button>
      {onDiff ? <button type="button" className="ghost" aria-keyshortcuts="F" onClick={onDiff}>Show the diff<kbd>F</kbd></button> : null}
    </div>
  );
  // A desktop keeps the bar above the pictures; a phone shows the picture first, as its drawing does.
  return (
    <div className="rvshots">
      {wide ? bar : <h2 className="shothead">Screenshots</h2>}
      {both && !wide ? <Segmented options={[["before", "Before"], ["after", "After"]]} value={side} onPick={setSide} label="Before or after" /> : null}
      <div className={`shotpair${both && wide ? " two" : ""}`}>
        {both && (wide || shown === "before") ? <div className="shotside"><p className="shotlabel">{`Before${screen.before.commit_sha ? `, at ${screen.before.commit_sha.slice(0, 7)}` : ""}`}</p>{picture(screen.before, "before")}</div> : null}
        {!both || wide || shown === "after" ? <div className="shotside"><p className="shotlabel">{`${both ? "After" : "The screenshot"}${screen.after.commit_sha ? `, at ${screen.after.commit_sha.slice(0, 7)}` : ""}`}</p>{picture(screen.after, "after")}</div> : null}
      </div>
      {wide ? null : bar}
      {notes}
      <p className="note">A note on a screenshot goes to the agent only. GitHub does not get it.</p>
    </div>
  );
});
