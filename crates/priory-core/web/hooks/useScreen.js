// The screen's layout, and a clock that repaints ages once a minute.
import { useCallback, useState, useSyncExternalStore } from "react";
import { shown } from "../shown.js";

const WIDE = "(min-width: 1024px)";
const MEDIUM = "(min-width: 600px)";

const size = () => (matchMedia(WIDE).matches ? "wide" : matchMedia(MEDIUM).matches ? "medium" : "compact");
const watchSize = (changed) => {
  const queries = [WIDE, MEDIUM].map((query) => matchMedia(query));
  queries.forEach((query) => query.addEventListener("change", changed));
  return () => queries.forEach((query) => query.removeEventListener("change", changed));
};

/** "compact", "medium" or "wide". */
export const useSize = () => useSyncExternalStore(watchSize, size, () => "compact");

// A phone with its keyboard open: the page asks the layout to resize for it (index.html).
const SHORT = "(max-height: 600px)";
const short = () => matchMedia(SHORT).matches;
const watchShort = (changed) => {
  const query = matchMedia(SHORT);
  query.addEventListener("change", changed);
  return () => query.removeEventListener("change", changed);
};

/** Whether the screen is short, as a phone's is above its keyboard. */
export const useShort = () => useSyncExternalStore(watchShort, short, () => false);

// Below 761 px the places sit in the bottom bar, with Add in the middle; from 761 px, in the top bar.
const NARROW = "(max-width: 760px)";
const narrow = () => matchMedia(NARROW).matches;
const watchNarrow = (changed) => {
  const query = matchMedia(NARROW);
  query.addEventListener("change", changed);
  return () => query.removeEventListener("change", changed);
};

/** Whether the places sit in the bottom bar. */
export const useBottomBar = () => useSyncExternalStore(watchNarrow, narrow, () => true);

// From 1121 px an abbot's page has a column beside the view (app.css, the abbot's `.abody`).
const BESIDE = "(min-width: 1121px)";
const beside = () => matchMedia(BESIDE).matches;
const watchBeside = (changed) => {
  const query = matchMedia(BESIDE);
  query.addEventListener("change", changed);
  return () => query.removeEventListener("change", changed);
};

/** Whether an abbot's page shows the column beside its view, so the talk can sit beside a report. */
export const useBeside = () => useSyncExternalStore(watchBeside, beside, () => false);

const minute = () => Math.floor(Date.now() / 60000);
// One clock for every component that shows an age, stopped while the tab is hidden.
const clocks = new Set();
let timer = null;
const tick = () => clocks.forEach((changed) => changed());
function turn() {
  const on = clocks.size > 0 && shown.get();
  if (on) timer ??= setInterval(tick, 5000);
  else timer = clearInterval(timer) ?? null;
}
shown.subscribe(() => {
  turn();
  if (shown.get()) tick();
});
const watchMinute = (changed) => {
  clocks.add(changed);
  turn();
  return () => {
    clocks.delete(changed);
    turn();
  };
};

/** Redraws the component once a minute, since its ages read in minutes. */
export const useMinute = () => useSyncExternalStore(watchMinute, minute, minute);

/**
 * Calls `set` with whether the scroller around `element` is at least `min` px wide. It measures the
 * scroller's border box, which its own scrollbar does not narrow, so a scrollbar that a wider
 * layout brings cannot take that layout away again. Returns the cleanup.
 */
export function watchWidth(element, min, set) {
  const target = element.closest(".scroll") ?? element;
  const watch = new ResizeObserver(([entry]) => set(entry.borderBoxSize[0].inlineSize >= min));
  watch.observe(target, { box: "border-box" });
  return () => watch.disconnect();
}

/**
 * Whether the panel the returned ref is in is at least `min` px wide: a panel's own width, which a
 * view file's tree can make narrower than the screen. `fallback` holds until it is measured.
 */
export function useWidth(min, fallback) {
  const [wide, setWide] = useState(fallback);
  const ref = useCallback((element) => (element && typeof ResizeObserver !== "undefined" ? watchWidth(element, min, setWide) : undefined), [min]);
  return [ref, wide];
}
