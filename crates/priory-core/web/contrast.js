// Checks DESIGN.md's contrast pairs for every theme of design/tokens/themes.css, light and dark.
// `node contrast.js` prints each pair below its minimum and exits 1 when there is one.
import { readFileSync } from "node:fs";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { FACE_COLORS } from "./faces.js";

const TEXT = ["text", "text-2", "text-3", "warn-text", "danger-text", "ok-text", "action-text"];
const SYNTAX = ["syn-keyword", "syn-function", "syn-constant", "syn-string", "syn-comment"];
// The review page's diff: a line of code sits on the page, on an added, removed or picked line, or on a word change.
const DIFF_GROUNDS = ["surface", "ok-soft", "danger-soft", "you-soft", "diff-add-word", "diff-del-word"];
const TERMINAL = ["term-fg", "term-dim", "term-black", "term-red", "term-green", "term-yellow", "term-blue", "term-magenta", "term-cyan", "term-white"];

/** [foreground, ground, minimum ratio, ground's tint over `--raised`], checked in every theme and mode. */
const PAIRS = [
  ...TEXT.flatMap((token) => [[token, "bg", 4.5], [token, "surface", 4.5]]),
  ["action-text", "action-soft", 4.5],
  ["on-action", "action", 4.5],
  ["on-emph", "emph", 4.5],
  ["on-emph-2", "emph", 4.5],
  ["on-badge", "badge", 4.5],
  ...TERMINAL.map((token) => [token, "term-bg", 4.5]),
  ["on-tile", "tile-danger", 4.5],
  ["on-wait", "wait", 3],
  ["control-line", "bg", 3],
  ["control-line", "surface", 3],
  ["count", "bg", 3],
  // The shelf's open report: its time and its line on the row's selected ground.
  ["text-2", "action-soft", 4.5],
  ["text", "tile-ok", 4.5, 0.16],
  ["text", "tile-danger", 4.5, 0.14],
  ["text", "tile-warn", 4.5, 0.16],
  // A risk callout: its text and its icon on the warn tint.
  ["text", "tile-warn", 4.5, 0.12],
  ["warn-text", "tile-warn", 3, 0.12],
  // The turn: the count on the person's gold, the mark's outline, an agent's words, and each chip on its soft fill.
  ["on-you", "you", 4.5],
  ["you-line", "bg", 3],
  ["you-line", "surface", 3],
  ["agent", "bg", 4.5],
  ["agent", "surface", 4.5],
  ["agent", "agent-soft", 4.5],
  ["text", "you-soft", 4.5],
  ["text", "agent-soft", 4.5],
  ["ok-text", "ok-soft", 4.5],
  ["danger-text", "danger-soft", 4.5],
  ...["text", ...SYNTAX].flatMap((token) => DIFF_GROUNDS.map((ground) => [token, ground, 4.5])),
];
// Where the count is also a word, it is small text on every ground it sits on.
const WORD_COUNT = [["count", "bg", 4.5], ["count", "bar", 4.5], ["count", "raised", 4.5]];
// Cobalt's marks: each state icon and the turn's outline stand 3:1 on the page, a card and the bars, and a control's line on a hover too.
const MARKS = ["tile-live", "tile-warn", "tile-danger", "tile-ok", "tile-hold", "tile-muted", "you-line"];
const ADDED = {
  cobalt: [...WORD_COUNT, ...MARKS.flatMap((token) => ["bg", "surface", "bar"].map((ground) => [token, ground, 3])), ["control-line", "raised", 3]],
  graphite: WORD_COUNT,
  // The docs site's code colours sit on a code block's `--raised`, and its phone bar's labels on `--bar`.
  slate: [
    ...WORD_COUNT,
    ...["text-3", "agent", "ok-text", "warn-text", "danger-text"].map((token) => [token, "raised", 4.5]),
    ["text-2", "bar", 4.5],
    ["text", "raised", 4.5],
  ],
};

const FACE_GROUNDS = ["surface", "you-soft", "danger-soft"];

/** Each `[data-theme]` block's custom properties, by theme name. */
function themes(css) {
  const found = {};
  for (const [, name, body] of css.matchAll(/\[data-theme="([\w-]+)"\]\s*\{([^}]*)\}/g)) {
    found[name] = Object.fromEntries([...body.matchAll(/--([\w-]+):\s*([^;]+);/g)].map(([, token, value]) => [token, value.trim()]));
  }
  return found;
}

/** Splits `light-dark(a, b)` at its top-level comma; any other value is the same in both modes. */
function modes(value) {
  const match = value.match(/^light-dark\((.*)\)$/);
  if (!match) return { light: value, dark: value };
  let depth = 0;
  for (const [at, char] of [...match[1]].entries()) {
    if (char === "(") depth += 1;
    if (char === ")") depth -= 1;
    if (char === "," && depth === 0) return { light: match[1].slice(0, at).trim(), dark: match[1].slice(at + 1).trim() };
  }
  throw new Error(`light-dark() without two colors: ${value}`);
}

const number = (text, whole = 1) => (text.endsWith("%") ? (parseFloat(text) / 100) * whole : parseFloat(text));
const clip = (channel) => Math.min(1, Math.max(0, channel));
const encode = (linear) => (linear <= 0.0031308 ? 12.92 * linear : 1.055 * linear ** (1 / 2.4) - 0.055);
const decode = (channel) => (channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4);

/** A color as gamma-encoded sRGB channels from 0 to 1, and its alpha. Out-of-gamut colors clip. */
export function parse(color) {
  const hex = color.match(/^#([0-9a-f]{6})([0-9a-f]{2})?$/i);
  if (hex) {
    const [r, g, b] = [0, 2, 4].map((at) => parseInt(hex[1].slice(at, at + 2), 16) / 255);
    return { rgb: [r, g, b], alpha: hex[2] ? parseInt(hex[2], 16) / 255 : 1 };
  }
  const call = color.match(/^(rgb|oklch)\(\s*([^\s/]+)\s+([^\s/]+)\s+([^\s/]+)\s*(?:\/\s*([^\s)]+))?\s*\)$/);
  if (!call) throw new Error(`unknown color: ${color}`);
  const [, kind, a, b, c, alpha] = call;
  const opacity = alpha === undefined ? 1 : number(alpha);
  if (kind === "rgb") return { rgb: [a, b, c].map((channel) => number(channel, 255) / 255), alpha: opacity };
  const [lightness, chroma, hue] = [number(a), number(b, 0.4), (parseFloat(c) * Math.PI) / 180];
  const [labA, labB] = [chroma * Math.cos(hue), chroma * Math.sin(hue)];
  const l = (lightness + 0.3963377774 * labA + 0.2158037573 * labB) ** 3;
  const m = (lightness - 0.1055613458 * labA - 0.0638541728 * labB) ** 3;
  const s = (lightness - 0.0894841775 * labA - 1.291485548 * labB) ** 3;
  const linear = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  return { rgb: linear.map((channel) => encode(clip(channel))), alpha: opacity };
}

/** `top` drawn over the opaque `under`, blended in sRGB as browsers do. */
const over = (top, under) => top.rgb.map((channel, at) => channel * top.alpha + under[at] * (1 - top.alpha));
const luminance = ([r, g, b]) => 0.2126 * decode(r) + 0.7152 * decode(g) + 0.0722 * decode(b);

/** The WCAG 2 contrast ratio of `fg` over `ground` at `tint`, where `page` sits under a translucent ground. */
export function ratio(fg, ground, page = "#FFFFFF", tint = 1) {
  const color = parse(ground);
  const base = over({ ...color, alpha: color.alpha * tint }, parse(page).rgb);
  const [one, two] = [luminance(over(parse(fg), base)), luminance(base)];
  return (Math.max(one, two) + 0.05) / (Math.min(one, two) + 0.05);
}

/** Every theme's pairs in both modes, the pairs below their minimum, and the tokens a theme lacks. */
export function check(css) {
  const all = themes(css);
  const tokens = Object.keys(all.graphite ?? {});
  const result = { themes: Object.keys(all), pairs: 0, failures: [], missing: [] };
  for (const [name, values] of Object.entries(all)) {
    result.missing.push(...tokens.filter((token) => !(token in values)).map((token) => `${name}: --${token}`));
    for (const mode of ["light", "dark"]) {
      const color = (token) => modes(values[token])[mode];
      for (const [fg, ground, minimum, tint] of [...PAIRS, ...(ADDED[name] ?? [])]) {
        if (!(fg in values) || !(ground in values)) continue;
        result.pairs += 1;
        const measured = tint ? ratio(color(fg), color(ground), color("raised"), tint) : ratio(color(fg), color(ground), color("bg"));
        if (measured < minimum) result.failures.push({ theme: name, mode, fg, ground, ratio: measured, minimum });
      }
      // An agent's face on Work's cards: a card, one that waits on the person and a stopped one.
      for (const [index, pair] of FACE_COLORS.entries()) {
        for (const ground of FACE_GROUNDS.filter((each) => each in values)) {
          result.pairs += 1;
          const measured = ratio(pair[mode === "light" ? 0 : 1], color(ground), color("bg"));
          if (measured < 3) result.failures.push({ theme: name, mode, fg: `face ${index}`, ground, ratio: measured, minimum: 3 });
        }
      }
    }
  }
  return result;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { themes: names, pairs, failures, missing } = check(readFileSync(new URL("../../../design/tokens/themes.css", import.meta.url), "utf8"));
  for (const token of missing) console.error(`${token} is missing.`);
  for (const { theme, mode, fg, ground, ratio: measured, minimum } of failures) {
    console.error(`${theme} ${mode}: --${fg} on --${ground} is ${measured.toFixed(2)}:1, under ${minimum}:1.`);
  }
  console.log(`contrast: ${names.length} themes, light and dark, ${pairs} pairs, ${failures.length} under their minimum.`);
  if (failures.length || missing.length) process.exit(1);
}
