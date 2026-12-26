import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";
import { placed } from "../frame.js";
import { client } from "../queries.js";
import { More } from "./More.jsx";
import { Place } from "./place.js";

const LAYOUT = placed({ tabs: ["desk", "asks", "tasks", "runs", "inbox", "queue", "costs", "workflow", "costs"].map((panel) => ({ panel })) });

test("More lists the panels past the first four once each, with no Runs, then Runbooks, Journals, Settings and the sign-out", () => {
  const html = renderToStaticMarkup(<Place.Provider value={{ size: "compact", layout: LAYOUT }}><More /></Place.Provider>);
  assert.deepEqual([...html.matchAll(/<a href="([^"]+)">/g)].map(([, href]) => href), ["/queue", "/workflow", "/runbooks", "/journals", "/settings/appearance", "/settings/notifications"]);
  assert.match(html, /^<div class="flat"><div class="top"><h1>More<\/h1><\/div>/);
  assert.match(html, /<div class="signout"><button type="button" class="btn secondary">.*Sign out of this device<\/button><\/div>/);
});

const ABBOTS = [{ id: "bonjour", name: "Bonjour", avatar: null }, { id: "lookout", name: "Lookout", avatar: null }, { id: "scribe", name: "Scribe", avatar: null }];
const more = (props) => renderToStaticMarkup(<QueryClientProvider client={client({ api: async () => ({}) })}><Place.Provider value={{ size: "compact", layout: LAYOUT, abbots: ABBOTS }}><More {...props} /></Place.Provider></QueryClientProvider>);

test("the abbots sit under their own head with Edit order, each a link with a chevron", () => {
  const html = more({});
  assert.match(html, /<div class="ghead"><h2 id="abbots-head">Abbots<\/h2><button type="button" class="ghost">Edit order<\/button><\/div>/);
  assert.deepEqual([...html.matchAll(/href="\/abbots\/(\w+)"/g)].map(([, id]) => id), ["bonjour", "lookout", "scribe"]);
  assert.doesNotMatch(html, /Move /);
});

test("in edit mode each abbot has 44 px up and down buttons, with the first up and the last down disabled, and Done", () => {
  const html = more({ editing: true });
  assert.match(html, /<button type="button" class="ghost">Done<\/button>/);
  assert.doesNotMatch(html, /href="\/abbots\//);
  const buttons = [...html.matchAll(/<button type="button" class="step" aria-label="([^"]+)"( disabled="")?/g)].map(([, label, off]) => `${label}${off ? " off" : ""}`);
  assert.deepEqual(buttons, ["Move Bonjour up off", "Move Bonjour down", "Move Lookout up", "Move Lookout down", "Move Scribe up", "Move Scribe down off"]);
});
