import { useLayoutEffect, useRef } from "react";

// Each scroll a person left, by the place it was left at.
const kept = new Map();
const HOLDS = ["wheel", "touchstart", "keydown", "pointerdown"];
const SETTLE_MS = 1500;

/**
 * A ref for a `.scroll` element that keeps its scroll under `key`, such as its address, once `ready`
 * draws it. With `end`, a place with no kept scroll opens at its end, as a thread does, and stays
 * there while its parts finish drawing, for SETTLE_MS or until the person moves it.
 */
export function useKeptScroll(key, ready = true, end = false) {
  const ref = useRef(null);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return undefined;
    const atEnd = end && !kept.has(key);
    element.scrollTop = kept.get(key) ?? (end ? element.scrollHeight : 0);
    const keep = () => kept.set(key, element.scrollTop);
    // The parts that draw late, such as long Markdown, keep the end in view for a moment.
    const follow = atEnd ? new ResizeObserver(() => { element.scrollTop = element.scrollHeight; }) : null;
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
  }, [key, ready, end]);
  return ref;
}
