// The review page's panel (DESIGN.md, Review): Files, Description, Guide and Screenshots as tabs of
// one panel that opens on a press and closes again, so the code keeps the window. On a wide screen
// it sits beside the code, as wide as its handle leaves it; on a phone it is a sheet over the code.
import { memo, useCallback, useRef, useState } from "react";
import { Icon } from "./Icon.jsx";

const KEPT = "priory.review.panel";
const PANEL_START = 310;
const PANEL_LEAST = 255;
const PANEL_SHARE = 0.52;
const PANEL_STEP = 25;

const most = () => Math.round(innerWidth * PANEL_SHARE);
const fit = (width) => Math.round(Math.max(PANEL_LEAST, Math.min(most(), width)));
const keptWidth = () => {
  const kept = Number(localStorage.getItem(KEPT));
  return kept > 0 ? kept : PANEL_START;
};

/** The panel's width, kept on this device, and its setter, which holds it between 255 px and 52% of the window. */
export function usePanelWidth() {
  const [width, setWidth] = useState(() => fit(keptWidth()));
  const set = useCallback((next) => {
    const fitted = fit(next);
    setWidth(fitted);
    localStorage.setItem(KEPT, String(fitted));
  }, []);
  return [width, set];
}

/** The tabs, each a button that opens its tab or, pressed again, closes the panel. A tab's parts: name, words, key, count and an icon that stands for its words. */
export const PanelTabs = memo(function PanelTabs({ tabs, open, onPick, label = "Panel" }) {
  return (
    <div className="rvtabs" role="group" aria-label={label}>
      {tabs.map(([name, text, key, count, icon]) => (
        <button key={name} type="button" className="rvtab" aria-pressed={open === name} aria-keyshortcuts={key ?? undefined} onClick={() => onPick(name)}>
          {icon ? <><Icon name={icon} size="s20" /><span className="sr">{text}</span></> : text}{count ? <span className="c">{count}</span> : null}{key ? <kbd>{key}</kbd> : null}
        </button>
      ))}
    </div>
  );
});

/** The handle on the panel's edge: a drag, or the arrow keys by 25 px, Home and End, set the width. */
const Handle = memo(function Handle({ width, onWidth, labelledBy }) {
  const start = useRef(null);
  const onPointerDown = (event) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    start.current = { x: event.clientX, width };
  };
  const onPointerMove = (event) => {
    if (start.current) onWidth(start.current.width + event.clientX - start.current.x);
  };
  const onPointerUp = () => {
    start.current = null;
  };
  const onKeyDown = (event) => {
    const by = { ArrowRight: PANEL_STEP, ArrowLeft: -PANEL_STEP }[event.key];
    if (by) onWidth(width + by);
    else if (event.key === "Home") onWidth(PANEL_LEAST);
    else if (event.key === "End") onWidth(most());
    else return;
    event.preventDefault();
    event.stopPropagation();
  };
  return (
    <div className="rvhandle" role="separator" tabIndex={0} aria-orientation="vertical" aria-label="Width of the panel" aria-controls={labelledBy}
      aria-valuenow={width} aria-valuemin={PANEL_LEAST} aria-valuemax={most()} onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onLostPointerCapture={onPointerUp} onKeyDown={onKeyDown} />
  );
});

/**
 * The open panel: its title and Close, then `children` in a scroll of their own, then `foot`. A
 * wide screen gets the handle; `sheet` draws it over the code, as a phone does.
 */
export const ReviewPanel = memo(function ReviewPanel({ id, title, onClose, width, onWidth, sheet = false, kind = "", foot = null, scrollRef = null, children }) {
  return (
    <aside id={id} className={`rvpanel${sheet ? " over" : ""}${kind ? ` ${kind}` : ""}`} aria-label={title} style={sheet ? undefined : { "--rvpanel": `${width}px` }}>
      {/* The end names itself and has its own way back to the code. */}
      {kind === "ending" ? null : (
        <div className="rvpanelhead">
          <h2>{title}</h2>
          <button type="button" className="iconbtn" aria-label="Close the panel" aria-keyshortcuts="Escape" onClick={onClose}><Icon name="x" size="s20" /></button>
        </div>
      )}
      <div className="rvpanelscroll" ref={scrollRef}>{children}</div>
      {foot}
      {sheet ? null : <Handle width={width} onWidth={onWidth} labelledBy={id} />}
    </aside>
  );
});
