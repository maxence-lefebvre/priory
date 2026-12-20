import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";
import { client } from "../queries.js";
import { RailAbbots, placeOf, slotAt } from "./RailAbbots.jsx";

const ABBOTS = [{ id: "bonjour", name: "Bonjour", avatar: null }, { id: "scribe", name: "Scribe", avatar: null }];

test("a drag drops in the gap under the pointer, and the row keeps its place over its own gaps", () => {
  const mids = [27, 85, 143];
  assert.equal(slotAt(mids, 10), 0);
  assert.equal(slotAt(mids, 100), 2);
  assert.equal(slotAt(mids, 200), 3);
  assert.equal(placeOf(0, 0), 0);
  assert.equal(placeOf(0, 1), 0);
  assert.equal(placeOf(0, 3), 2);
  assert.equal(placeOf(2, 0), 0);
});

test("each abbot on the rail is a link in the given order that names its Alt+arrow keys and drags natively never", () => {
  const html = renderToStaticMarkup(<QueryClientProvider client={client({ api: async () => ({}) })}><RailAbbots abbots={ABBOTS} current="abbots" here="scribe" /></QueryClientProvider>);
  assert.deepEqual([...html.matchAll(/href="\/abbots\/(\w+)" aria-current="(\w+)" aria-keyshortcuts="Alt\+ArrowUp Alt\+ArrowDown" draggable="false"/g)].map(([, id, current]) => `${id} ${current}`), ["bonjour false", "scribe page"]);
});
