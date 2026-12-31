import { test } from "node:test";
import assert from "node:assert/strict";
import { moved } from "./moved.js";

test("each address History took lands on its filter, with the rest of its query and its hash", () => {
  assert.equal(moved("/tasks?view=changed&lane=payments&q=eng"), "/history?lane=payments&q=eng");
  assert.equal(moved("/costs"), "/history?lens=costs");
  assert.equal(moved("/costs?view=attention"), "/history?lens=attention");
  assert.equal(moved("/inbox"), "/history?kind=unrouted");
  assert.equal(moved("/inbox?view=unrouted#unheard"), "/history?kind=unrouted#unheard");
  assert.equal(moved("/inbox?view=unrouted#dropped"), "/history?kind=unrouted#dropped");
});

test("the Asks list and the Desk's retired lists land on a Desk filter or on History's asks, with their facets", () => {
  assert.equal(moved("/asks"), "/?list=all");
  assert.equal(moved("/asks?view=snoozed&band=core"), "/?band=core&list=later");
  assert.equal(moved("/asks?view=answered"), "/history?kind=answered");
  assert.equal(moved("/asks?view=all&risk=irreversible#x"), "/history?risk=irreversible&kind=asks#x");
  assert.equal(moved("/?list=yours&card=ask%3A3"), "/?list=all&card=ask%3A3");
  assert.equal(moved("/?list=snoozed"), "/?list=later");
  assert.equal(moved("/?list=answered"), "/history?kind=answered");
  assert.equal(moved("/?list=asks&band=core"), "/history?band=core&kind=asks");
  assert.equal(moved("/?list=quick"), null, "a filter of the Desk stays");
  assert.equal(moved("/?list=all"), null);
});

test("each address Work took lands on its group, with the rest of its query and its hash", () => {
  assert.equal(moved("/tasks"), "/work");
  assert.equal(moved("/tasks?view=active&state=held&lane=web&workflow=build&runner=laptop&q=eng"), "/work?state=held&lane=web&workflow=build&runner=laptop&q=eng");
  assert.equal(moved("/tasks?view=running"), "/work?group=agents");
  assert.equal(moved("/tasks?view=blocked"), "/work?group=you");
  assert.equal(moved("/tasks?view=ended&lane=web"), "/history?lane=web&kind=ended");
  assert.equal(moved("/runs?view=live"), "/work?group=agents");
  assert.equal(moved("/terminal"), "/work?group=agents");
  assert.equal(moved("/queue"), "/work?group=room");
  assert.equal(moved("/queue?view=waiting"), "/work?group=room");
  assert.equal(moved("/queue?view=running"), "/work?group=agents");
  assert.equal(moved("/queue?view=held#queue-held"), "/work?group=world#queue-held");
  assert.equal(moved("/queue?view=ended"), "/history?kind=ended");
  assert.equal(moved("/runbooks"), "/work/runbooks", "the floor lists no runbooks: their page does");
  assert.equal(moved("/runbooks/invoice-review?filter=x"), "/work/runbooks/invoice-review?filter=x");
  assert.equal(moved("/?view=needs"), "/");
  assert.equal(moved("/?view=running"), "/work?group=agents");
  assert.equal(moved("/index.html?view=queue"), "/work?group=room");
  assert.equal(moved("/?view=asleep&lane=web"), "/work?lane=web&group=world");
  assert.equal(moved("/?view=all"), "/work");
});

test("History's report page and its Reports filter land on Reports, with the rest of the query and the hash", () => {
  assert.equal(moved("/history?report=21"), "/reports/21");
  assert.equal(moved("/history?report=laptop%3A4"), "/reports/laptop%3A4");
  assert.equal(moved("/history?kind=report&report=21#report-2"), "/reports/21#report-2");
  assert.equal(moved("/history?kind=report"), "/reports");
  assert.equal(moved("/history?kind=report&range=week"), "/reports?range=week");
});

test("every other address stays", () => {
  for (const href of ["/", "/?view=other", "/tasks/7", "/tasks/laptop:ENG-1", "/runs/7", "/asks/3", "/work", "/work/runbooks/x", "/reports", "/reports/21", "/reports/laptop%3A4", "/history?kind=asks", "/costs/x/y", "/inboxes"]) assert.equal(moved(href), null, href);
});

test("each page Settings took lands under /menu, with its query and its hash", () => {
  assert.equal(moved("/more"), "/menu");
  assert.equal(moved("/workflow#flow-build"), "/menu/workflows#flow-build");
  assert.equal(moved("/memories"), "/menu/memories");
  assert.equal(moved("/settings"), "/menu?group=appearance");
  assert.equal(moved("/settings/appearance"), "/menu?group=appearance");
  assert.equal(moved("/settings/notifications"), "/menu?group=notifications");
  assert.equal(moved("/menu/appearance#mode"), "/menu?group=appearance#mode", "Appearance became a group of Settings");
  assert.equal(moved("/menu/notifications?x=1"), "/menu?x=1&group=notifications");
  assert.equal(moved("/journals?x=1"), "/menu/journals?x=1");
  assert.equal(moved("/settings/other"), "/menu?group=appearance", "Settings drew Appearance for a screen it did not know");
  for (const href of ["/more/x", "/menu", "/menu?group=factory", "/menu/workflows", "/menu/memories", "/menu/journals", "/constructor", "/toString", "/__proto__", "/hasOwnProperty"]) assert.equal(moved(href), null, href);
});

test("a journal moves under its abbot once the abbots are read, else under Settings, with its query and its entry", () => {
  const abbots = { ids: ["lookout"], triggers: new Map([["abbot-lookout", "lookout"], ["daily-report", "lookout"], ["abbot-lookout.web", "lookout"]]) };
  assert.equal(moved("/journals/nightly%2Fsweep"), null, "the abbots are not read yet");
  assert.equal(moved("/journals/nightly%2Fsweep", abbots), "/menu/journals/nightly%2Fsweep");
  assert.equal(moved("/journals/nightly/documents?x=1#entry-4", abbots), "/menu/journals/nightly/documents?x=1#entry-4");
  assert.equal(moved("/journals/abbot-lookout", abbots), "/abbots/lookout#journal", "its own journal needs no name");
  assert.equal(moved("/journals/daily-report?kind=note", abbots), "/abbots/lookout?kind=note&journal=daily-report#journal");
  assert.equal(moved("/journals/daily-report/documents", abbots), "/abbots/lookout?journal=daily-report#documents");
  assert.equal(moved("/journals/abbot-lookout#entry-12", abbots), "/abbots/lookout#entry-12", "a link to one entry lands on it");
  for (const trigger of ["abbot-lookout.web", "abbot-lookout-compact", "abbot-lookout.web-compact"]) assert.match(moved(`/journals/${trigger}`, abbots), /^\/abbots\/lookout\?journal=/, trigger);
  assert.equal(moved("/journals/abbot-gone", abbots), "/menu/journals/abbot-gone", "a trigger whose abbot left has no abbot");
  assert.equal(moved("/journals/nightly/other", abbots), null);
});
