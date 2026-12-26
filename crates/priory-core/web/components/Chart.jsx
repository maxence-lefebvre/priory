// A mermaid fence, drawn as an image that runs nothing and loads nothing, and shown as code until then.
// It never holds an answer back: a chart that fails keeps its code under a note that says why.
import { memo, useEffect, useState, useSyncExternalStore } from "react";
import { useIsFetching } from "@tanstack/react-query";
import { CHART_MOST, CHART_SMALLEST, chartOf, chartRisk, loadCharts } from "../charts.js";
import { Icon } from "./Icon.jsx";
import { Large } from "./Viewer.jsx";

const plural = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;
// Words, and not only lines, so one long line still says how much a closed part holds.
export const countOf = (lines, label) => `${plural(lines.length, label)}, ${plural(lines.join("\n").match(/[\p{L}\p{N}]+/gu)?.length ?? 0, "word")}`;

// Its colours are fixed in the image, so a chart draws again when the theme or the mode changes.
const DARK = "(prefers-color-scheme: dark)";
const lookOf = () => `${document.documentElement.dataset.theme} ${document.documentElement.dataset.mode} ${matchMedia(DARK).matches}`;
const onLook = (changed) => {
  const seen = new MutationObserver(changed);
  seen.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-mode"] });
  const media = matchMedia(DARK);
  media.addEventListener("change", changed);
  return () => {
    seen.disconnect();
    media.removeEventListener("change", changed);
  };
};

const Note = ({ children }) => <p className="chartnote" role="note"><Icon name="triangle-alert" size="s15" /><span>{children}</span></p>;

/**
 * A drawn chart, `drawn` as chart.js gives it, with its Source row. In `strict` text the row counts
 * the fence's lines and words, its opening line's other words included, and it starts open under a
 * note when the drawing may not show all of its text.
 */
export const Figure = memo(function Figure({ drawn, node, code, strict }) {
  const open = strict && chartRisk(node).open;
  const lines = node.meta ? [node.meta, ...node.value.split("\n")] : node.value.split("\n");
  return (
    <figure className="chart">
      {/* oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- a chart never draws under its smallest size, so a wide one scrolls sideways and a keyboard must reach it */}
      <div className="chartbox" role="region" aria-label={drawn.alt} tabIndex="0">
        <img src={drawn.url} alt={drawn.alt} width={drawn.width} height={drawn.height} style={{ minWidth: `${Math.round(drawn.width * CHART_SMALLEST)}px` }} />
      </div>
      {open ? <Note>This chart sets styles or holds text that the drawing may not show.</Note> : null}
      <details className="chartsrc" open={open}>
        <summary><span className="kind">{drawn.alt}{strict ? <span className="count">{countOf(lines, "line")}</span> : null}</span><span className="srcbtn"><Icon name="file-text" size="s15" />Source</span></summary>
        {code}
      </details>
      <Large drawn={drawn} />
    </figure>
  );
});

/** A mermaid fence. `code` is the fence as code, which shows until the chart draws and when it fails. */
export const Chart = memo(function Chart({ node, code, strict }) {
  const look = useSyncExternalStore(onLook, lookOf, () => "");
  const line = node.position?.start.line ?? 0;
  const tooLong = node.value.length > CHART_MOST;
  // A drawing would show these characters as they act, so a person approving the text reads it as code.
  const hidden = strict && chartRisk(node).hidden;
  const [drawn, setDrawn] = useState(null);
  const [drawer] = useState(() => chartOf({ load: loadCharts, show: setDrawn, online: () => navigator.onLine }));
  // A module that did not load is tried again when the page reads again.
  const fetching = useIsFetching();
  const retry = Boolean(drawn?.unloaded) && fetching > 0;
  useEffect(() => () => drawer.stop(), [drawer]);
  useEffect(() => {
    if (!tooLong && !hidden) drawer.draw(node.value, line);
  }, [drawer, node.value, line, look, tooLong, hidden, retry]);
  const error = tooLong
    ? `it is ${node.value.length.toLocaleString("en")} characters, over the limit of ${CHART_MOST.toLocaleString("en")}`
    : hidden ? "it holds a character that shows nothing or reorders text" : drawn?.error;
  if (error) return <><Note>{`This chart did not draw: ${error}.`}</Note>{code}</>;
  if (!drawn?.url) return code;
  return <Figure drawn={drawn} node={node} code={code} strict={strict} />;
});
