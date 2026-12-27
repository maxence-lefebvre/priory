import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { check } from "./contrast.js";

const CSS = readFileSync(new URL("../../../design/tokens/themes.css", import.meta.url), "utf8");
const brief = ({ theme, mode, fg, ground, ratio, minimum }) => `${theme} ${mode}: --${fg} on --${ground} ${ratio.toFixed(2)} < ${minimum}`;

/** Replaces one token's value inside one theme's block. */
function broken(theme, token, value) {
  const start = CSS.indexOf(`[data-theme="${theme}"]`);
  const end = CSS.indexOf("}", start);
  return CSS.slice(0, start) + CSS.slice(start, end).replace(new RegExp(`--${token}: [^;]+;`), `--${token}: ${value};`) + CSS.slice(end);
}

test("every theme passes every pair in both modes", () => {
  const result = check(CSS);
  assert.deepEqual(result.themes, ["cobalt", "graphite", "indigo", "ink", "parchment", "abbey", "slate"]);
  // Each theme and mode also checks the 12 faces on a card, a card that waits on the person and a stopped one.
  assert.equal(result.pairs, 7 * 2 * (49 + 6 * 6) + 2 * 3 + 2 * 10 + 2 * (3 + 7 * 3 + 1) + 7 * 2 * 12 * 3);
  assert.deepEqual(result.failures.map(brief), []);
  assert.deepEqual(result.missing, []);
});

test("a broken token fails its pairs, named with their ratio", () => {
  const stockAmber = broken("slate", "warn-text", "light-dark(oklch(0.769 0.188 70.08), oklch(0.769 0.188 70.08))");
  assert.deepEqual(check(stockAmber).failures.map(brief), [
    "slate light: --warn-text on --bg 2.05 < 4.5",
    "slate light: --warn-text on --surface 2.15 < 4.5",
    "slate light: --warn-text on --tile-warn 1.70 < 3",
    "slate light: --warn-text on --raised 1.96 < 4.5",
  ]);
  const faint = broken("graphite", "on-emph-2", "light-dark(#A3A3A3, #D0D0D0)");
  assert.deepEqual(check(faint).failures.map(brief), ["graphite dark: --on-emph-2 on --emph 1.32 < 4.5"]);
  const whiteOnGold = broken("slate", "on-you", "light-dark(#FFFFFF, #1A1300)");
  assert.deepEqual(check(whiteOnGold).failures.map(brief), ["slate light: --on-you on --you 1.84 < 4.5"]);
  const paleKeyword = broken("ink", "syn-keyword", "light-dark(#A78BFA, #C4B5FD)");
  assert.deepEqual(check(paleKeyword).failures.map(brief).filter((line) => line.includes("light")), [
    "ink light: --syn-keyword on --surface 2.61 < 4.5",
    "ink light: --syn-keyword on --ok-soft 2.42 < 4.5",
    "ink light: --syn-keyword on --danger-soft 2.26 < 4.5",
    "ink light: --syn-keyword on --you-soft 2.37 < 4.5",
    "ink light: --syn-keyword on --diff-add-word 1.84 < 4.5",
    "ink light: --syn-keyword on --diff-del-word 1.74 < 4.5",
  ]);
});

test("a theme that leaves out a token fails", () => {
  assert.deepEqual(check(broken("slate", "ok-text", "x").replace("--ok-text: x;", "")).missing, ["slate: --ok-text"]);
});
