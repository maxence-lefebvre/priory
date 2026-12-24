// Draws a mermaid fence as an SVG image. The page imports dist/chart.js only when it shows a chart.
import mermaid from "@mermaid-js/mermaid-base";
import { flowchart } from "@mermaid-js/diagram-flowchart";
import { sequence } from "@mermaid-js/diagram-sequence";

// Past these, a layout could hold the page's thread longer than the page's timer can stop it. Md.jsx
// keeps the same limit of characters, so a longer chart never loads this file.
const MOST = { text: 20000, edges: 500 };

// "stricter" drops every link and image source that is not relative, which an image never loads.
mermaid.initialize({
  securityLevel: "stricter",
  maxTextSize: MOST.text,
  maxEdges: MOST.edges,
  theme: "base",
  secure: ["theme", "themeVariables", "themeCSS", "fontFamily", "fontSize", "darkMode", "look"],
});
const ready = mermaid.registerPlugins([flowchart, sequence]);

const KINDS = { "flowchart-v2": "Flowchart", sequence: "Sequence diagram" };
const TOKENS = {
  background: "--surface", primaryColor: "--raised", primaryTextColor: "--text", primaryBorderColor: "--control-line",
  secondaryColor: "--surface", tertiaryColor: "--bg", lineColor: "--text-2", textColor: "--text",
  clusterBkg: "--bg", clusterBorder: "--line", edgeLabelBackground: "--surface",
  actorBkg: "--raised", actorBorder: "--control-line", actorTextColor: "--text", signalColor: "--text-2", signalTextColor: "--text",
  noteBkgColor: "--action-soft", noteTextColor: "--text", noteBorderColor: "--line",
};

// An image reads no custom property, so each token is resolved to rgb() through an element.
function colors() {
  const probe = document.createElement("span");
  probe.hidden = true;
  document.body.append(probe);
  const out = {};
  for (const [name, token] of Object.entries(TOKENS)) {
    probe.style.setProperty("color", `var(${token})`);
    out[name] = getComputedStyle(probe).color;
  }
  probe.remove();
  return out;
}

const why = (error, line) => {
  if (error?.code === "LIMIT") return error.limit === "maxEdges" ? `it has more than ${MOST.edges} edges` : `it is over the limit of ${MOST.text.toLocaleString("en")} characters`;
  if (error?.code === "SYNTAX" && Number.isInteger(error.line)) return `line ${line + error.line} does not parse`;
  if (error?.code === "UNSUPPORTED_DIAGRAM") return "only flowcharts and sequence diagrams draw";
  return "its source does not parse";
};

let drawn = 0;

/**
 * `source`, a fence's text, as `{ url, alt, width, height }`: a blob: URL of its SVG. `line` is the
 * fence's opening line, so a failure, `{ error }`, names the line of the text that holds it.
 */
export async function render(source, line) {
  await ready;
  let result;
  try {
    drawn += 1;
    result = await mermaid.render(`chart-${drawn}`, source, { config: { themeVariables: { ...colors(), fontFamily: "system-ui, sans-serif", fontSize: "14px" } } });
  } catch (error) {
    return { error: why(error, line) };
  }
  const title = source.match(/^[ \t]*accTitle[ \t]*:[ \t]*(.+)$/m)?.[1].trim();
  const kind = KINDS[result.diagramType] ?? "Chart";
  const lines = source.trim().split("\n").length;
  return {
    url: URL.createObjectURL(new Blob([result.svg], { type: "image/svg+xml" })),
    alt: title ? `${kind}: ${title}` : `${kind}, ${lines} ${lines === 1 ? "line" : "lines"}`,
    width: Math.ceil(result.width),
    height: Math.ceil(result.height),
  };
}
