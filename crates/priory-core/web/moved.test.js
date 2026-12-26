import { test } from "node:test";
import assert from "node:assert/strict";
import { moved } from "./moved.js";

test("each address History took lands on its filter, with the rest of its query and its hash", () => {
  assert.equal(moved("/tasks?view=changed&lane=payments&q=eng"), "/history?lane=payments&q=eng");
  assert.equal(moved("/reports"), "/history?kind=report");
  assert.equal(moved("/reports/21"), "/history?report=21");
  assert.equal(moved("/reports/laptop%3A4"), "/history?report=laptop%3A4");
  assert.equal(moved("/costs"), "/history?lens=costs");
  assert.equal(moved("/costs?view=attention"), "/history?lens=attention");
  assert.equal(moved("/inbox"), "/history?kind=unrouted");
  assert.equal(moved("/inbox?view=unrouted#unheard"), "/history?kind=unrouted#unheard");
  assert.equal(moved("/inbox?view=unrouted#dropped"), "/history?kind=unrouted#dropped");
});

test("every other address stays", () => {
  for (const href of ["/", "/tasks", "/tasks?view=ended", "/tasks/7", "/asks/3", "/history?kind=report", "/costs/x/y", "/inboxes"]) assert.equal(moved(href), null, href);
});
