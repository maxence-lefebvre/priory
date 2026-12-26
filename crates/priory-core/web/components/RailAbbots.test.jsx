import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";
import { client, keyOf } from "../queries.js";
import { RailAbbots } from "./RailAbbots.jsx";

const ABBOTS = [{ id: "bonjour", name: "Bonjour", avatar: null }, { id: "scribe", name: "Scribe", avatar: null }];

test("each abbot on the rail is a link in the given order that names its Alt+arrow keys and drags natively never", () => {
  const html = renderToStaticMarkup(<QueryClientProvider client={client({ api: async () => ({}) })}><RailAbbots abbots={ABBOTS} current="abbots" here="scribe" /></QueryClientProvider>);
  assert.deepEqual([...html.matchAll(/href="\/abbots\/(\w+)" aria-current="(\w+)" aria-keyshortcuts="Alt\+ArrowUp Alt\+ArrowDown" draggable="false"/g)].map(([, id, current]) => `${id} ${current}`), ["bonjour false", "scribe page"]);
});

test("the rail counts each abbot's items from the desk it already reads, and reads no panel", () => {
  const queries = client({ api: async () => ({}) });
  queries.setQueryData(keyOf("desk"), { items: [], abbots: { bonjour: 0, scribe: 2 } });
  const html = renderToStaticMarkup(<QueryClientProvider client={queries}><RailAbbots abbots={ABBOTS} current="abbots" here={null} /></QueryClientProvider>);
  assert.deepEqual([...html.matchAll(/<span class="badge num" aria-hidden="true">(\d+)<\/span><span class="sr">([^<]*)<\/span>/g)].map(([, count, words]) => `${count}${words}`), ["2, 2 yours"]);
  assert.equal(queries.getQueryCache().find({ queryKey: ["abbots"] }), undefined, "the rail made a read of every panel");
});
