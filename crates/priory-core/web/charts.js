// How a page draws a mermaid fence: it loads dist/chart.js once, races each render against a timer,
// and releases each image it no longer shows. Md.jsx's Chart draws what `show` receives.
import { visible } from "./md.js";

// chart.js's limit of characters, so a longer chart never loads the file.
export const CHART_MOST = 20000;
export const CHART_WAIT = 3000;
// Under this share of its own size, a chart's labels would be too small to read.
export const CHART_SMALLEST = 0.75;

let loading = null;

/**
 * The chart module, at the path of this build's chart.js: build.mjs sets CHART_HASH. A load that fails
 * is tried again by the next call.
 */
export const loadCharts = () => (loading ??= import(`/chart.${CHART_HASH}.js`).catch((error) => {
  loading = null;
  throw error;
}));

// Why the module did not load, in a person's words: the worker keeps it once a page fetched it.
export const unloadedWhy = (online) => (online
  ? "the code that draws charts did not load, so reload the page"
  : "you are offline, and this device has not saved the code that draws charts yet");

/**
 * One chart's drawer. `draw` shows `{ url, alt, width, height }` or `{ error }`, or `{ unloaded, error }`
 * when the module did not load, and drops a result that a later `draw` or `stop` overtook. `online`
 * says whether the browser has a network. The timer starts once the module loaded, so a slow
 * download never fails a chart.
 */
export function chartOf({ load, show, online }) {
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
        () => mine === turn && show({ unloaded: true, error: unloadedWhy(online()) }),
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
