import { useLayoutEffect, useRef } from "react";

// Each scroll a person left, by the place it was left at.
const kept = new Map();
const HOLDS = ["wheel", "touchstart", "keydown"];
const SETTLE_MS = 1500;
// The room left above an entry a link names, past the sticky head.
const GAP = 8;

/**
 * Where `element` scrolls to show `to`: the element with that id, under the sticky parts at its top,
 * else, for `true` or an id the page does not draw, its end. Its scroll padding leaves the same
 * room, so a scroll the router or a link makes to an id clears the sticky head too.
 */
function placeOf(element, to) {
  const head = [...element.children].filter((child) => getComputedStyle(child).position === "sticky").reduce((sum, child) => sum + child.offsetHeight, 0);
  element.style.scrollPaddingTop = `${head + GAP}px`;
  const target = typeof to === "string" ? element.querySelector(`#${CSS.escape(to)}`) : null;
  if (!target) return element.scrollHeight;
  return element.scrollTop + target.getBoundingClientRect().top - element.getBoundingClientRect().top - head - GAP;
}

/**
 * A ref for a `.scroll` element that keeps its scroll under `key`, such as its address, once `ready`
 * draws it. A place with no kept scroll opens at `to`: an entry's id, as a link names it, or with
 * `true` the end, as a thread does. It stays there while late parts draw, for SETTLE_MS or until the
 * person moves it. Without `to` it opens at the top.
 * @param {string} key @param {boolean} [ready] @param {string | boolean} [to]
 */
export function useKeptScroll(key, ready = true, to = false) {
  const ref = useRef(null);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element || !ready) return undefined;
    const placed = to && !kept.has(key);
    const place = to ? placeOf(element, to) : 0;
    element.scrollTop = kept.get(key) ?? place;
    const keep = () => kept.set(key, element.scrollTop);
    // The parts that draw late, such as long Markdown, keep the place in view for a moment.
    const follow = placed ? new ResizeObserver(() => { element.scrollTop = placeOf(element, to); }) : null;
    const stop = () => {
      follow?.disconnect();
      for (const hold of HOLDS) element.removeEventListener(hold, stop);
    };
    if (follow) {
      for (const child of element.children) follow.observe(child);
      for (const hold of HOLDS) element.addEventListener(hold, stop, { passive: true });
    }
    const settled = setTimeout(stop, SETTLE_MS);
    element.addEventListener("scroll", keep, { passive: true });
    return () => {
      clearTimeout(settled);
      stop();
      element.removeEventListener("scroll", keep);
    };
  }, [key, ready, to]);
  return ref;
}
