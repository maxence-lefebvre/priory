// The large view of a chart or a picture: a modal dialog that zooms, pans and pinches what it shows.
import { memo, useId, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Icon } from "./Icon.jsx";

// The large view's zoom, as a share of the drawing's own size.
const ZOOM_LEAST = 0.25;
const ZOOM_MOST = 4;
export const zoomed = (zoom) => Math.round(Math.min(ZOOM_MOST, Math.max(ZOOM_LEAST, zoom)) * 100) / 100;
/** The zoom at which `drawn` fits a box of `width` by `height`, never over its own size. */
export const fitOf = (drawn, width, height) => zoomed(Math.min(1, width / drawn.width, height / drawn.height));
const apart = ([a, b]) => Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);

/**
 * "Open large": a modal dialog with a chart or a picture, `drawn` as `{ url, alt, width, height }`,
 * a zoom, a box that scrolls to pan and that two fingers pinch, Close and Esc. It mounts only while
 * open, under `body`, so a scroll never reaches the page. `children(open)`, when given, draws what
 * else opens it, such as the picture itself, before the Open large button.
 */
export const Large = memo(function Large({ drawn, children = null }) {
  const title = useId();
  const button = useRef(null);
  const dialog = useRef(null);
  const pan = useRef(null);
  const centre = useRef(null);
  const pinch = useRef(null);
  // null while closed, "fit" until the open box is measured.
  const [zoom, setZoom] = useState(null);
  const zoomTo = (next) => {
    const box = pan.current;
    centre.current = [(box.scrollLeft + box.clientWidth / 2) / box.scrollWidth, (box.scrollTop + box.clientHeight / 2) / box.scrollHeight];
    setZoom(zoomed(next));
  };
  useLayoutEffect(() => {
    if (zoom === "fit") {
      if (!dialog.current.open) dialog.current.showModal();
      const style = getComputedStyle(pan.current);
      setZoom(fitOf(drawn, pan.current.clientWidth - 2 * parseFloat(style.paddingLeft), pan.current.clientHeight - 2 * parseFloat(style.paddingTop)));
    } else if (centre.current && pan.current) {
      const [x, y] = centre.current;
      centre.current = null;
      pan.current.scrollLeft = x * pan.current.scrollWidth - pan.current.clientWidth / 2;
      pan.current.scrollTop = y * pan.current.scrollHeight - pan.current.clientHeight / 2;
    }
  }, [zoom, drawn]);
  const closed = () => {
    setZoom(null);
    button.current?.focus();
  };
  const shown = typeof zoom === "number";
  return (
    <>
      {children ? children(() => setZoom("fit")) : null}
      <button ref={button} type="button" className="openlarge" onClick={() => setZoom("fit")}><Icon name="maximize-2" size="s15" />Open large</button>
      {zoom === null ? null : createPortal(
        <dialog ref={dialog} className="chartlarge" aria-labelledby={title} onClose={closed}>
          <div className="lhead">
            <h2 id={title}>{drawn.alt}</h2>
            <label>Zoom<input type="range" min={ZOOM_LEAST * 100} max={ZOOM_MOST * 100} step="1" value={shown ? Math.round(zoom * 100) : 100} aria-valuetext={shown ? `${Math.round(zoom * 100)} %` : undefined} onChange={(event) => zoomTo(event.target.value / 100)} /></label>
            <button type="button" className="btn secondary" onClick={() => dialog.current.close()}>Close</button>
          </div>
          {/* oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- the box scrolls to pan, so a keyboard must reach it */}
          <div ref={pan} className="lpan" tabIndex="0" role="region" aria-label={`${drawn.alt}, ${shown ? Math.round(zoom * 100) : 100} %`}
            onTouchStart={(event) => { pinch.current = event.touches.length === 2 && shown ? { from: apart(event.touches), zoom } : null; }}
            onTouchMove={(event) => { if (event.touches.length === 2 && pinch.current) zoomTo(pinch.current.zoom * apart(event.touches) / pinch.current.from); }}
            onTouchEnd={(event) => { if (event.touches.length < 2) pinch.current = null; }}>
            {shown ? <img src={drawn.url} alt={drawn.alt} width={Math.round(drawn.width * zoom)} height={Math.round(drawn.height * zoom)} draggable="false" /> : null}
          </div>
        </dialog>,
        document.body,
      )}
    </>
  );
});
