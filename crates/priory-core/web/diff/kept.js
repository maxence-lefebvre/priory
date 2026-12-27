// Keeps the line of code at the top of an element that scrolls in place when the element changes
// width or a file changes layout: lines wrap again, and every row above that line takes a new height.
// The library scrolls to the line, since only it knows the heights of the rows it has not drawn.
const QUIET_MS = 150;
const HOLDS = ["wheel", "touchstart", "keydown", "pointerdown"];

// A line the library can scroll to: one numbered on the new side.
const newSide = (line) => line.dataset.lineType !== "change-deletion" && !line.closest("[data-deletions]");

/** The new-side line at the top of `root`, in the file whose box spans its top edge, and how far its top sits from that edge. */
function topLine(root, views) {
  const edge = root.getBoundingClientRect().top;
  for (const [container, view] of views) {
    const box = container.getBoundingClientRect();
    if (box.top > edge || box.bottom <= edge) continue;
    let best = null;
    for (const line of container.shadowRoot?.querySelectorAll("[data-code] [data-line]") ?? []) {
      if (!newSide(line)) continue;
      const top = line.getBoundingClientRect();
      if (top.height && top.bottom > edge && (!best || top.top < best.top)) best = { line: Number(line.dataset.line), top: top.top };
    }
    return best && { view, line: best.line, off: best.top - edge };
  }
  return null;
}

/** Watches `root`. Each drawn file joins with `add(container, view)` and leaves with `remove(container)`. */
export function keepTop(root) {
  const views = new Map();
  let anchor = null;
  let quiet = 0;
  let holding = false;
  let width = 0;
  const read = () => {
    if (!holding) anchor = topLine(root, views);
  };
  const onScroll = () => {
    clearTimeout(quiet);
    quiet = setTimeout(read, QUIET_MS);
  };
  const letGo = () => {
    holding = false;
  };
  // Brings the anchor's line back to the top, then to its offset there.
  const keep = () => {
    const kept = anchor;
    if (!kept || !root.clientWidth || ![...views.values()].includes(kept.view)) return;
    holding = true;
    kept.view.scrollToLine(kept.line, "start", (how) => {
      if (anchor !== kept || how !== "settled") return letGo();
      root.scrollTop -= kept.off;
      return requestAnimationFrame(letGo);
    });
  };
  // The border box, which a scrollbar coming or going leaves alone. Showing or hiding the root, as a
  // phone's places do, is no resize either.
  const sized = new ResizeObserver(([entry]) => {
    const was = width;
    width = entry.borderBoxSize[0].inlineSize;
    if (was && width && was !== width) keep();
  });
  sized.observe(root, { box: "border-box" });
  root.addEventListener("scroll", onScroll, { passive: true });
  for (const one of HOLDS) root.addEventListener(one, letGo, { passive: true });
  return {
    add: (container, view) => views.set(container, view),
    remove: (container) => views.delete(container),
    keep,
    stop: () => {
      clearTimeout(quiet);
      sized.disconnect();
      root.removeEventListener("scroll", onScroll);
      for (const one of HOLDS) root.removeEventListener(one, letGo);
    },
  };
}
