// A story fails on any console error it logs, as a person's browser would show it, and in Cobalt
// on a mark under 3:1 (marks.js). Its hands (hands.js) reach Chromium through the commands of commands.js.
import { afterEach, beforeEach, vi } from "vitest";
import { commands } from "vitest/browser";
import { faintMarks } from "./marks.js";

globalThis.priorySeat = commands;

// The checks read the page settled: in the project's mode, which the browser's own preference
// matches, so nothing ever draws in the other one, and with no transition or finite animation
// running, so no colour is caught between two values. vitest.config.js sets both up.
export function unsettled(mode = import.meta.env.STORY_MODE) {
  const faults = [];
  if (mode && matchMedia("(prefers-color-scheme: dark)").matches !== (mode === "dark")) faults.push(`the browser prefers the other mode than ${mode}`);
  if (mode && document.documentElement.dataset.mode !== mode) faults.push(`the page is in ${document.documentElement.dataset.mode ?? "no"} mode, not ${mode}`);
  const running = document.getAnimations().filter((one) => one.playState === "running" && Number.isFinite(one.effect?.getComputedTiming().endTime));
  for (const one of running) faults.push(`${one.transitionProperty ? `a transition of ${one.transitionProperty}` : `the animation ${one.animationName}`} still runs on ${one.effect?.target?.tagName?.toLowerCase()}.${one.effect?.target?.getAttribute?.("class")}`);
  return faults;
}

let errors;
beforeEach(() => {
  errors = vi.spyOn(console, "error");
});
afterEach(() => {
  const logged = errors.mock.calls.map((args) => args.map(String).join(" "));
  errors.mockRestore();
  if (logged.length) throw new Error(`console.error during the story:\n${logged.join("\n")}`);
  const restless = unsettled();
  if (restless.length) throw new Error(`the story ended unsettled:\n${restless.join("\n")}`);
  const faint = faintMarks();
  if (faint.length) throw new Error(`marks under 3:1 in Cobalt:\n${faint.join("\n")}`);
});
