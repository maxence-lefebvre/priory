import { useEffect, useState } from "react";
import { sectionInView } from "../desk.js";

/**
 * The key of the section in view, for the `.jump` strip of in-page links beside the `scroll` ref.
 * It lights again after each draw, which may move the sections.
 */
export function useLit(scroll) {
  const [lit, setLit] = useState(null);
  useEffect(() => {
    const element = scroll.current;
    const strip = element?.parentElement.querySelector(".jump");
    if (!strip) return undefined;
    const light = () => {
      const chips = [...strip.querySelectorAll("a")];
      const pairs = chips.map((chip) => [chip, element.querySelector(`[id="${chip.hash.slice(1)}"]`)]).filter(([, section]) => section);
      const top = element.getBoundingClientRect().top - element.scrollTop;
      const tops = pairs.map(([, section]) => section.getBoundingClientRect().top - top);
      // A chip lands its section at the section's scroll-margin-top, under a chip bar in the scroll.
      const bar = pairs.length ? parseFloat(getComputedStyle(pairs[0][1]).scrollMarginTop) || 0 : 0;
      const at = sectionInView({ tops, scrollTop: element.scrollTop, height: element.clientHeight, scrollHeight: element.scrollHeight, bar });
      if (at < 0) return;
      const [chip, section] = pairs[at];
      setLit(section.id);
      // On a phone the chips scroll sideways: keep the lit one in view.
      if (strip.scrollWidth > strip.clientWidth) strip.scrollLeft = chip.offsetLeft - (strip.clientWidth - chip.offsetWidth) / 2;
    };
    element.addEventListener("scroll", light, { passive: true });
    light();
    return () => element.removeEventListener("scroll", light);
  });
  return lit;
}
