import { test } from "node:test";
import assert from "node:assert/strict";
import { followLink, go, history, parseSearch, placeAt, replace, selecting, stringifySearch, wellFormed } from "./router.js";

test("a search string goes round as its own text, never as JSON", () => {
  for (const search of ["?view=needs", "?view=all&band=now", "?view=42", "?q=true", "?risk=high&runner=desk-1", ""]) {
    assert.equal(stringifySearch(parseSearch(search)), search);
  }
});

test("an ask opened from a list remembers the list, and Back to it restores the list", () => {
  placeAt({ href: "/?list=answered", state: {} }, { items: [] });
  go("/asks/7");
  assert.equal(history.location.href, "/asks/7");
  assert.deepEqual([history.location.state.list, history.location.state.listUrl], ["desk", "/?list=answered"]);
  const entry = history.location.state;
  placeAt({ href: "/queue", state: {} }, { items: [] });
  const back = placeAt({ href: "/asks/7", state: entry }, { items: [] });
  assert.deepEqual([back.trail.list, back.trail.listUrl], ["desk", "/?list=answered"]);
});

test("a task opened from a list remembers it for its back link, and Back and forward move the address", () => {
  placeAt({ href: "/work?group=world", state: {} }, { items: [] });
  go("/work?group=world");
  go("/tasks/3");
  assert.equal(history.location.state.from, "/work?group=world");
  history.back();
  assert.equal(history.location.href, "/work?group=world");
  history.forward();
  assert.equal(history.location.href, "/tasks/3");
});

const turn = (id) => ({ kind: "ask", id, priority: "warning", turn: { party: "you" } });

test("the Desk lands on its first row as the person arrives, once, and a named card or list stays", () => {
  // Ask 7 ranks first, so the list draws it first in its band.
  const desk = { items: [], ranked: [turn(7), turn(8)] };
  const asks = [{ id: 7, state: "open", options: [] }, { id: 8, state: "open", options: ["a", "b"] }];
  const arrived = { href: "/", state: {} };
  assert.equal(placeAt(arrived, undefined, asks).replace, null, "nothing lands before the desk is read");
  assert.equal(placeAt(arrived, desk, undefined).replace, null, "nor before the asks are read, which order the list");
  const place = placeAt(arrived, desk, asks);
  assert.deepEqual([place.href, place.replace, place.trail.listUrl], ["/?card=ask%3A7", "/?card=ask%3A7", "/?card=ask%3A7"]);
  assert.equal(placeAt(arrived, { items: [], ranked: [turn(9)] }, asks), place, "a new read moves no card");
  assert.equal(placeAt({ href: "/?card=ask%3A7", state: {} }, desk, asks).replace, null);
  assert.equal(placeAt({ href: "/?list=all", state: {} }, desk, asks).replace, null);
  assert.equal(placeAt({ href: "/?view=run", state: {} }, desk, asks).replace, null, "Quick run stays itself");
  assert.equal(placeAt({ href: "/", state: {} }, { items: [], ranked: [] }, []).replace, null, "a quiet Desk lands on no card");
});

test("a phone lands on the Desk's list, where Start opens the first turn", (t) => {
  globalThis.matchMedia = (query) => ({ matches: query !== "(min-width: 600px)" });
  t.after(() => delete globalThis.matchMedia);
  const desk = { items: [], ranked: [turn(7)] };
  assert.equal(placeAt({ href: "/", state: {} }, desk, [{ id: 7, state: "open", options: [] }]).replace, null);
});

// A click on a link to `href`, from `/tasks/1`.
function click(t, href, event = {}) {
  const at = new URL("http://priory/tasks/1");
  const to = new URL(href, at);
  const scrolled = [];
  Object.assign(globalThis, {
    window: { location: at },
    matchMedia: () => ({ matches: true }),
    document: { getElementById: (id) => (id === "gone" ? null : { scrollIntoView: (options) => scrolled.push([id, options.behavior]) }) },
  });
  t.after(() => { for (const name of ["window", "matchMedia", "document"]) delete globalThis[name]; });
  let prevented = false;
  const link = { origin: to.origin, pathname: to.pathname, search: to.search, hash: to.hash, target: event.target ?? "" };
  followLink({ button: 0, defaultPrevented: false, ...event, target: { closest: () => link }, preventDefault: () => { prevented = true; } });
  return { prevented, scrolled, at: history.location.href };
}

test("a link to a page goes there, with its search and hash", (t) => {
  assert.deepEqual(click(t, "/inbox?view=unrouted#dropped"), { prevented: true, scrolled: [], at: "/inbox?view=unrouted#dropped" });
});

test("a link to a section of the page scrolls to it, and keeps the address", (t) => {
  go("/tasks/1");
  assert.deepEqual(click(t, "#say"), { prevented: true, scrolled: [["say", "auto"]], at: "/tasks/1" });
});

test("a link to a hash this page does not draw goes to the address, as a view's hash does", (t) => {
  go("/tasks/1");
  assert.deepEqual(click(t, "#gone"), { prevented: true, scrolled: [], at: "/tasks/1#gone" });
});

test("a modified click, another button, another target or another site is the browser's", (t) => {
  go("/tasks/1");
  for (const event of [{ metaKey: true }, { ctrlKey: true }, { shiftKey: true }, { altKey: true }, { button: 1 }, { target: "_blank" }, { defaultPrevented: true }]) {
    assert.deepEqual(click(t, "/runs", event), { prevented: false, scrolled: [], at: "/tasks/1" }, JSON.stringify(event));
  }
  assert.equal(click(t, "https://example.com/runs").prevented, false);
});

test("a hash that does not decode scrolls nowhere and throws nothing", (t) => {
  go("/tasks/1");
  assert.deepEqual(click(t, "#100%"), { prevented: true, scrolled: [["100%", "auto"]], at: "/tasks/1" });
});

test("an address that does not decode becomes one that decodes to its own text", () => {
  for (const href of ["/asks/desk-1%3A42?view=100%", "/tasks/1#100%", "/"]) assert.equal(wellFormed(href), href);
  assert.equal(wellFormed("/asks/%E0%A4%A?x=%#y"), "/asks/%25E0%25A4%25A?x=%#y");
  go("/asks/100%");
  assert.equal(history.location.href, "/asks/100%25");
  replace("/asks/%E0%A4%A");
  assert.equal(history.location.href, "/asks/%25E0%25A4%25A");
});

test("a click that ends a text selection counts as selecting, so a list row opens nothing", (t) => {
  const selection = globalThis.getSelection;
  t.after(() => { globalThis.getSelection = selection; });
  globalThis.getSelection = () => ({ isCollapsed: false });
  assert.equal(selecting(), true);
  globalThis.getSelection = () => ({ isCollapsed: true });
  assert.equal(selecting(), false, "a plain click opens the row");
  globalThis.getSelection = () => null;
  assert.equal(selecting(), false, "a document with no selection opens the row");
});
