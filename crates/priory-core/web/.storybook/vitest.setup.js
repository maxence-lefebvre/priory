// A story fails on any console error it logs, as a person's browser would show it. Its hands
// (hands.js) reach Chromium through the commands of commands.js.
import { afterEach, beforeEach, vi } from "vitest";
import { commands } from "vitest/browser";

globalThis.priorySeat = commands;

let errors;
beforeEach(() => {
  errors = vi.spyOn(console, "error");
});
afterEach(() => {
  const logged = errors.mock.calls.map((args) => args.map(String).join(" "));
  errors.mockRestore();
  if (logged.length) throw new Error(`console.error during the story:\n${logged.join("\n")}`);
});
