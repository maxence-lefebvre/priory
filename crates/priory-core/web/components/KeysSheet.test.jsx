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
  assert.deepEqual(rows, ["d Desk", "a Asks", "w Work", "h History", "b Runbooks", "n Next ask"]);
});

test("the sheet's Runbook group lists each key of the Runbooks page", () => {
  const html = renderToStaticMarkup(<KeysMap />);
  const group = html.match(/<h3>A runbook<\/h3><dl>(.*?)<\/dl>/)[1];
  const rows = [...group.matchAll(/<dd><span>(.*?)<\/span><\/dd>/g)].map(([, keys]) => [...keys.matchAll(/<kbd>([^<]+)<\/kbd>/g)].map(([, key]) => key).join(" "));
  assert.deepEqual(rows, ["j k", "] [", "Enter", "a", "e", "Shift J K", "m", "x", "Shift D", "/"]);
});

test("the sheet's Work group lists Work's own keys", () => {
  const group = renderToStaticMarkup(<KeysMap />).match(/<h3>Work<\/h3><dl>(.*?)<\/dl>/)?.[1] ?? "";
  const rows = [...group.matchAll(/<dd><span>(.*?)<\/span><\/dd>/g)].map(([, keys]) => [...keys.matchAll(/<kbd>([^<]+)<\/kbd>/g)].map(([, key]) => key).join(" "));
  assert.deepEqual(rows, ["Alt ↑ ↓", "m", "s"]);
});
