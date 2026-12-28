// What a story checks in a dock's options (DESIGN.md, Desk): every option drawn whole, in a row or
// a column, and an armed option that keeps its place, so the second tap lands on it.
import { expect, waitFor } from "storybook/test";
import { tap } from "./hands.js";

const box = (node) => {
  const { left, top, width, height } = node.getBoundingClientRect();
  return [left, top, width, height].map((value) => Math.round(value));
};

/** The dock's options in `canvas`: each of `count` drawn, none cut to "N options", and whether they stand in a column. */
export async function dockOptions(canvas, count) {
  const group = await waitFor(() => canvas.querySelector(".tdock .card-opts") ?? Promise.reject(new Error("no options yet")));
  const options = [...group.querySelectorAll(".opt")];
  await expect(options).toHaveLength(count);
  await expect(options.every((option) => option.checkVisibility())).toBe(true);
  await expect(canvas.querySelector(".allopts")).toBeNull();
  await expect(document.querySelector("dialog[open]")).toBeNull();
  // Each option's words show whole, wrapped in a column and on one line in a row.
  for (const option of options) await expect(option.scrollWidth).toBeLessThanOrEqual(option.clientWidth + 1);
  return { group, options, column: group.classList.contains("column") };
}

/** Taps `option` once, then checks that it armed and that no option of the dock moved or changed size. */
export async function armsInPlace(canvas, option) {
  const options = [...option.closest(".card-opts").querySelectorAll(".opt")];
  const before = options.map(box);
  await tap(option);
  await waitFor(() => expect(option).toHaveClass("armed"));
  await new Promise((go) => requestAnimationFrame(() => requestAnimationFrame(go)));
  await expect(options.map(box)).toEqual(before);
}

/** The armed command, above the options and whole in the screen: a long one scrolls inside its own block. */
export async function commandAbove(canvas) {
  const command = await waitFor(() => canvas.querySelector(".tdock .cmd") ?? Promise.reject(new Error("no command yet")));
  const first = canvas.querySelector(".tdock .card-opts .opt");
  const shown = command.getBoundingClientRect();
  await expect(shown.top).toBeGreaterThanOrEqual(0);
  await expect(shown.bottom).toBeLessThanOrEqual(first.getBoundingClientRect().top);
  if (command.scrollHeight > command.clientHeight + 1) await expect(getComputedStyle(command).overflowY).toBe("auto");
  return command;
}
