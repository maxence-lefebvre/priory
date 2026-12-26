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

test("the Asks list lands on the Desk's lists with its facets, and the Desk's old views on today's lists", () => {
  assert.equal(moved("/asks"), "/?list=yours");
  assert.equal(moved("/asks?view=snoozed&band=core"), "/?band=core&list=snoozed");
  assert.equal(moved("/asks?view=answered"), "/?list=answered");
  assert.equal(moved("/asks?view=all&risk=irreversible#x"), "/?risk=irreversible&list=asks#x");
  assert.equal(moved("/?view=running"), "/tasks?view=running");
  assert.equal(moved("/?view=queue&lane=a"), "/queue?lane=a");
  assert.equal(moved("/index.html?view=asleep"), "/tasks");
  assert.equal(moved("/?view=needs"), null, "Needs me is the deck");
});

test("every other address stays", () => {
  for (const href of ["/", "/tasks", "/tasks?view=ended", "/tasks/7", "/asks/3", "/history?kind=report", "/costs/x/y", "/inboxes"]) assert.equal(moved(href), null, href);
});

test("each page the factory menu took lands under /menu, with its query and its hash", () => {
  assert.equal(moved("/more"), "/menu");
  assert.equal(moved("/workflow#flow-build"), "/menu/workflows#flow-build");
  assert.equal(moved("/memories"), "/menu/memories");
  assert.equal(moved("/settings"), "/menu/appearance");
  assert.equal(moved("/settings/appearance"), "/menu/appearance");
  assert.equal(moved("/settings/notifications"), "/menu/notifications");
  assert.equal(moved("/journals?x=1"), "/menu/journals?x=1");
  assert.equal(moved("/settings/other"), "/menu/appearance", "Settings drew Appearance for a screen it did not know");
  for (const href of ["/more/x", "/menu", "/menu/workflows", "/constructor", "/toString", "/__proto__", "/hasOwnProperty"]) assert.equal(moved(href), null, href);
});

test("a journal moves under the menu once the abbots are read, and only when no abbot owns its trigger", () => {
  const abbots = { ids: ["lookout"], triggers: new Set(["abbot-lookout", "daily-report", "abbot-lookout.web"]) };
  assert.equal(moved("/journals/nightly%2Fsweep"), null, "the abbots are not read yet");
  assert.equal(moved("/journals/nightly%2Fsweep", abbots), "/menu/journals/nightly%2Fsweep");
  assert.equal(moved("/journals/nightly/documents", abbots), "/menu/journals/nightly/documents");
  for (const trigger of ["abbot-lookout", "daily-report", "abbot-lookout.web", "abbot-lookout-compact", "abbot-lookout.web-compact"]) assert.equal(moved(`/journals/${trigger}`, abbots), null, trigger);
  assert.equal(moved("/journals/abbot-gone", abbots), "/menu/journals/abbot-gone", "a trigger whose abbot left has no abbot");
  assert.equal(moved("/journals/nightly/other", abbots), null);
});
