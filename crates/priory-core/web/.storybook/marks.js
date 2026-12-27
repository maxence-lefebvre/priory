// Cobalt's marks: every icon and turn mark a story draws stands 3:1 on the ground under it
// (DESIGN.md, Accessibility). Text has axe's 4.5:1 check; a mark has none, so this walks them.
const MINIMUM = 3;

/** A computed color's channels from 0 to 255, and its alpha. */
function parse(color) {
  const [r, g, b, a = 1] = (color.match(/[\d.]+/g) ?? []).map(Number);
  return { rgb: [r, g, b].map((channel) => channel / 255), alpha: a };
}
const over = (top, under) => top.rgb.map((channel, at) => channel * top.alpha + under[at] * (1 - top.alpha));
const linear = (channel) => (channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4);
const luminance = ([r, g, b]) => 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);

/** The ground under `element`: its ancestors' backgrounds composited, or null under a picture or a fade. */
function groundOf(element) {
  const layers = [];
  for (let node = element; node instanceof Element; node = node.parentElement) {
    const style = getComputedStyle(node);
    if (style.backgroundImage !== "none" || Number(style.opacity) < 1) return null;
    layers.push(parse(style.backgroundColor));
  }
  return layers.reverse().reduce((under, layer) => over(layer, under), [1, 1, 1]);
}

const named = (mark) => `${mark.closest("[aria-label], button, a, li, [class]")?.outerHTML.slice(0, 140) ?? mark.outerHTML.slice(0, 140)}`;

/** Each mark under 3:1 on its ground, while the page shows Cobalt, as "where: ratio". */
export function faintMarks(root = document) {
  if (document.documentElement.dataset.theme !== "cobalt") return [];
  const faint = [];
  for (const mark of root.querySelectorAll("svg.ico, svg.mk")) {
    // A disabled control, a theme's preview and an element out of sight carry no mark to read.
    if (!mark.getClientRects().length || mark.closest("[disabled], [aria-disabled='true'], [inert], body [data-theme]")) continue;
    const style = getComputedStyle(mark);
    if (style.visibility === "hidden") continue;
    const ground = groundOf(mark);
    if (!ground) continue;
    const ink = style.stroke && style.stroke !== "none" ? style.stroke : style.color;
    const [one, two] = [luminance(over(parse(ink), ground)), luminance(ground)];
    const ratio = (Math.max(one, two) + 0.05) / (Math.min(one, two) + 0.05);
    if (ratio < MINIMUM) faint.push(`${named(mark)}: ${ratio.toFixed(2)}:1`);
  }
  return faint;
}
