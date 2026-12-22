import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";
import { client } from "../queries.js";
import { RailAbbots } from "./RailAbbots.jsx";

const ABBOTS = [{ id: "bonjour", name: "Bonjour", avatar: null }, { id: "scribe", name: "Scribe", avatar: null }];

test("each abbot on the rail is a link in the given order that names its Alt+arrow keys and drags natively never", () => {
  const html = renderToStaticMarkup(<QueryClientProvider client={client({ api: async () => ({}) })}><RailAbbots abbots={ABBOTS} current="abbots" here="scribe" /></QueryClientProvider>);
  assert.deepEqual([...html.matchAll(/href="\/abbots\/(\w+)" aria-current="(\w+)" aria-keyshortcuts="Alt\+ArrowUp Alt\+ArrowDown" draggable="false"/g)].map(([, id, current]) => `${id} ${current}`), ["bonjour false", "scribe page"]);
});
