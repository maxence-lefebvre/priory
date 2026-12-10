import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";

// The setting reads this device's storage as the sheet loads.
globalThis.localStorage ??= { getItem: () => null, setItem() {}, removeItem() {} };
const { KeysMap } = await import("./KeysSheet.jsx");

test("the sheet's Go to group lists every panel chord, then G N to the next ask", () => {
  const html = renderToStaticMarkup(<KeysMap />);
  const go = html.match(/<h3>Go to<\/h3><dl>(.*?)<\/dl>/)[1];
  const rows = [...go.matchAll(/<dt>([^<]+)<\/dt><dd><span><kbd>g<\/kbd><kbd>(\w)<\/kbd><\/span><\/dd>/g)].map(([, name, letter]) => `${letter} ${name}`);
  assert.deepEqual(rows, ["d Desk", "a Asks", "t Tasks", "r Runs", "i Inbox", "q Queue", "n Next ask"]);
});
