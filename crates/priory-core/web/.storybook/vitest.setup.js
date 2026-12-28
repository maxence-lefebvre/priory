// A story fails on any console error it logs, as a person's browser would show it, and in Cobalt
// on a mark under 3:1 (marks.js). Its hands (hands.js) reach Chromium through the commands of commands.js.
import { afterEach, beforeEach, expect, onTestFailed, onTestFinished, vi } from "vitest";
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
  const log = []; let last = ""; const t0 = performance.now(); let on = true;
  const geom = () => {
    const a = document.querySelector('a[href$="asks/1"]'), d = document.querySelector(".tdock"), s = document.getElementById("task-scroll"), sent = document.querySelector(".sent"), h = document.querySelector(".taskhead");
    const r = (e) => { const b = e?.getBoundingClientRect(); return b ? `${b.top | 0}-${b.bottom | 0}` : "-"; };
    return `link=${r(a)} head=${r(h)} scroll=${r(s)} st=${s?.scrollTop}/${s?.scrollHeight} dock=${r(d)} dst=${d?.scrollTop} sent=${r(sent)} ${sent?.textContent} fonts=${document.fonts.status} win=${innerWidth}x${innerHeight} sy=${scrollY}`;
  };
  const tick = () => { if (!on) return; const g = geom(); if (g !== last) { log.push(`${(performance.now() - t0) | 0}ms ${g}`); last = g; } requestAnimationFrame(tick); };
  tick();
  onTestFailed(() => {
    on = false;
    const a = document.querySelector('a[href$="asks/1"]');
    const extra = [];
    if (a) {
      const range = document.createRange(); range.selectNodeContents(a);
      for (const r of range.getClientRects()) {
        const x = r.left + r.width / 2, y = r.top + r.height / 2;
        extra.push(`text ${r.left | 0},${r.top | 0} ${r.width | 0}x${r.height | 0} at ${x | 0},${y | 0}: ${document.elementsFromPoint(x, y).slice(0, 6).map((e) => `${e.tagName.toLowerCase()}.${e.getAttribute("class") ?? ""}`).join(" > ")}`);
      }
    }
    for (const c of document.querySelector(".tdock")?.children ?? []) { const b = c.getBoundingClientRect(); extra.push(`dock child ${c.tagName.toLowerCase()}.${c.getAttribute("class")} ${b.top | 0}-${b.bottom | 0}`); }
    console.log(`PROBE ${expect.getState().currentTestName}\n${log.join("\n")}\n${extra.join("\n")}\nPROBE-END ${geom()}`);
  });
  onTestFinished(() => { on = false; });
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
