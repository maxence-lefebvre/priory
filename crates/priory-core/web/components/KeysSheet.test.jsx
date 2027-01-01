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
  assert.deepEqual(rows, ["d Desk", "a Asks", "w Work", "h History", "r Reports", "b Runbooks", "n Next ask"]);
});

test("the sheet's Runbook group lists each key of the Runbooks page", () => {
  const html = renderToStaticMarkup(<KeysMap />);
  const group = html.match(/<h3>A runbook<\/h3><dl>(.*?)<\/dl>/)[1];
  const rows = [...group.matchAll(/<dd><span>(.*?)<\/span><\/dd>/g)].map(([, keys]) => [...keys.matchAll(/<kbd>([^<]+)<\/kbd>/g)].map(([, key]) => key).join(" "));
  assert.deepEqual(rows, ["j k", "] [", "Enter", "a", "e", "Shift J K", "m", "x", "Shift D", "/"]);
});

test("the sheet's Reports group lists each key of the Reports page", () => {
  const rows = rowsOf(renderToStaticMarkup(<KeysMap />)).filter(([group]) => group === "Reports").map(([, name, keys]) => `${keys} ${name}`);
  assert.deepEqual(rows, ["j k Next, previous report", "[ ] Earlier, later week", "/ Search this report", "a Ask the abbot that wrote it", "c Comment mode on or off", "Shift C Compare with the report before"]);
});

test("the sheet's Work group lists Work's own keys", () => {
  const group = renderToStaticMarkup(<KeysMap />).match(/<h3>Work<\/h3><dl>(.*?)<\/dl>/)?.[1] ?? "";
  const rows = [...group.matchAll(/<dd><span>(.*?)<\/span><\/dd>/g)].map(([, keys]) => [...keys.matchAll(/<kbd>([^<]+)<\/kbd>/g)].map(([, key]) => key).join(" "));
  assert.deepEqual(rows, ["Alt ↑ ↓", "m", "s"]);
});

// Every row of the sheet as [group, name, keys].
const rowsOf = (html) => [...html.matchAll(/<h3>([^<]+)<\/h3><dl>(.*?)<\/dl>/g)].flatMap(([, group, list]) =>
  [...list.matchAll(/<dt>([^<]+)<\/dt><dd><span>(.*?)<\/span><\/dd>/g)].map(([, name, keys]) => [group, name, [...keys.matchAll(/<kbd>([^<]+)<\/kbd>/g)].map(([, key]) => key).join(" ")]));

test("the sheet's review group lists each key of the review page", () => {
  const rows = rowsOf(renderToStaticMarkup(<KeysMap />)).filter(([group]) => group === "A review").map(([, , keys]) => keys);
  assert.deepEqual(rows, ["] [", "↓ ↑", "Shift ↓ ↑", "c", "v", "j k", "0", "f", "/", "d", "p", "a", "z", "t", "Esc"]);
});

test("S, L and T mean one thing on every page that has them", () => {
  const rows = rowsOf(renderToStaticMarkup(<KeysMap />));
  const named = (key) => [...new Set(rows.filter(([, , keys]) => keys === key).map(([, name]) => name.replace(/ to the picked task| to the agent/, "")))];
  assert.deepEqual(named("s"), ["Say"]);
  assert.deepEqual(named("l"), ["Later, back in 1 h"]);
  assert.deepEqual(named("t"), ["Open its task"]);
});
