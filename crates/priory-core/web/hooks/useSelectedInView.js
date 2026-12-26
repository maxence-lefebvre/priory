// A strip of tabs or chips that scrolls sideways keeps its selected one fully in view.
import { useLayoutEffect } from "react";

/** Scrolls `strip` sideways, the least it takes, so its selected child shows whole. @param {HTMLElement} strip */
function reveal(strip) {
  const item = strip.querySelector('[aria-selected="true"], [aria-current="page"], [aria-current="true"]');
  if (!item || strip.scrollWidth <= strip.clientWidth) return;
  const box = strip.getBoundingClientRect();
  const at = item.getBoundingClientRect();
  if (at.left < box.left) strip.scrollLeft -= box.left - at.left;
  else if (at.right > box.right) strip.scrollLeft += Math.min(at.right - box.right, at.left - box.left);
}

/**
 * Keeps the child of the strip `ref` holds that is `aria-selected` or `aria-current` whole in view:
 * when the strip draws, each time `key` changes, and when the strip or a child changes size, as
 * when a font loads. It scrolls only the strip, never the page.
 * @param {{ current: HTMLElement | null }} ref @param {unknown} key what the selection is
 */
export function useSelectedInView(ref, key) {
  useLayoutEffect(() => {
    const strip = ref.current;
    if (!strip) return;
    reveal(strip);
    if (typeof ResizeObserver === "undefined") return;
    const sized = new ResizeObserver(() => reveal(strip));
    for (const each of [strip, ...strip.children]) sized.observe(each);
    return () => sized.disconnect();
  }, [ref, key]);
}
