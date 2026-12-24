// How a page draws a mermaid fence: it loads dist/chart.js once, races each render against a timer,
// and releases each image it no longer shows. Md.jsx's Chart draws what `show` receives.
import { visible } from "./md.js";

// chart.js's limit of characters, so a longer chart never loads the file.
export const CHART_MOST = 20000;
export const CHART_WAIT = 3000;
// Under this share of its own size, a chart's labels would be too small to read.
export const CHART_SMALLEST = 0.75;

const CHART = "/chart.js";
let loading = null;

/** The chart module. A load that fails is tried again by the next call. */
export const loadCharts = () => (loading ??= import(CHART).catch((error) => {
  loading = null;
  throw error;
}));

/**
 * One chart's drawer. `draw` shows `{ url, alt, width, height }` or `{ error }`, or `{ unloaded }` when
 * the module did not load, and drops a result that a later `draw` or `stop` overtook. The timer
 * starts once the module loaded, so a slow download never fails a chart.
 */
export function chartOf({ load, show }) {
  let held = null;
  let turn = 0;
  return {
    draw(source, line) {
      turn += 1;
      const mine = turn;
      let timer = null;
      const finish = (drawn) => {
        clearTimeout(timer);
        if (mine !== turn) return drawn.url && URL.revokeObjectURL(drawn.url);
        turn += 1;
        if (held) URL.revokeObjectURL(held);
        held = drawn.url ?? null;
        show(drawn);
      };
      load().then(
        (charts) => {
          if (mine !== turn) return;
          timer = setTimeout(() => finish({ error: `it took longer than ${CHART_WAIT / 1000} s` }), CHART_WAIT);
          charts.render(source, line).then(finish, () => finish({ error: "its source does not parse" }));
        },
        () => mine === turn && show({ unloaded: true }),
      );
    },
    stop() {
      turn += 1;
      if (held) URL.revokeObjectURL(held);
      held = null;
    },
  };
}

// Words that can colour, size, hide or configure a part, and comments, which never draw. It errs
// towards opening: a plain chart of boxes and arrows names none of them.
const STYLED = /%%|^\s*---|style|class|:::|@\{|fill|stroke|colou?r|opacity|font|rgba?\(|hsla?\(|#[0-9a-f]{3}|transparent|hide|init|config|theme|link|\bbox\b|\brect\b/im;

/**
 * What a person approving `node`, a mermaid fence, must see beside its drawing: `hidden`, a character
 * that shows nothing or reorders text, keeps it as code; `open` starts its Source open.
 */
export const chartRisk = ({ value, meta }) => ({
  hidden: visible(value) !== value || (meta != null && visible(meta) !== meta),
  open: Boolean(meta) || STYLED.test(value),
});
