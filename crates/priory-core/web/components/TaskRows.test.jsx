import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { RunningListRow, RunningTableRow, TaskListRow } from "./TaskRows.jsx";

const run = { run: 31, task: 3, key: "linear:ENG-3", title: "Fix the checkout test", step: "build", agent: "claude", started: "2026-11-25T10:00:00Z" };

test("a live run with an open ask draws the server's turn and its sentence, not the agent's", () => {
  const asked = { ...run, turn: { party: "you", why: "Which cluster?" } };
  const list = renderToStaticMarkup(<RunningListRow run={asked} />);
  assert.match(list, /^<div class="row trow" data-href="\/tasks\/3#run-31"><svg class="mk you" [^>]*aria-label="Yours">/);
  assert.match(list, /<p class="turn"><span class="party">Waits on you:<\/span> Which cluster\?<\/p><\/div>$/);
  const table = renderToStaticMarkup(<table><tbody><RunningTableRow run={{ ...run, turn: undefined }} task={{ id: 3, key: run.key, title: run.title, turn: asked.turn }} /></tbody></table>);
  assert.match(table, /<span class="sti"><svg class="mk you" [^>]*>.*?<\/svg>running<\/span>/);
  assert.match(table, /<span class="line"><span>Fix the checkout test<\/span><\/span><p class="turn"><span class="party">Waits on you:<\/span> Which cluster\?<\/p><\/td>/);
  // The agent's own turn adds no sentence: the meta line already names the step.
  const working = renderToStaticMarkup(<RunningListRow run={{ ...run, turn: { party: "agent", why: "build, run 31, 3 min" } }} />);
  assert.match(working, /<svg class="mk agent" /);
  assert.ok(!working.includes('class="turn"'), working);
});

test("a dropped task keeps its muted tile and its reason, and is not called done", () => {
  const task = { id: 9, key: "linear:ENG-9", state: "dropped", workflow: "build", step: "implement", since: run.started, turn: { party: "nobody", why: "dropped: ENG-300 replaces it" } };
  const html = renderToStaticMarkup(<TaskListRow task={task} />);
  assert.match(html, /<span class="tile [a-z]+ " role="img" aria-label="dropped">/);
  assert.ok(!html.includes('class="mk done"'), html);
  assert.match(html, /<p class="turn"><span class="party">Dropped:<\/span> ENG-300 replaces it<\/p>/);
});

test("a key link's name is the whole key, so a screen reader hears it in one piece", () => {
  const task = { id: 9, key: "linear:ENG-239", state: "queued", since: run.started, turn: { party: "room", why: "behind ENG-231" } };
  assert.match(renderToStaticMarkup(<TaskListRow task={task} />), /<a href="\/tasks\/9" aria-label="ENG-239" title="task 9"><span class="key">/);
  assert.match(renderToStaticMarkup(<RunningListRow run={run} />), /<a href="\/tasks\/3#run-31" aria-label="ENG-3" title="task 3, run 31">/);
});
