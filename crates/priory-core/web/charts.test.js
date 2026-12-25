import { test } from "node:test";
import assert from "node:assert/strict";
import { CHART_WAIT, chartOf, chartRisk } from "./charts.js";

// The module's load and render resolve when the test says, and URL records each image it releases.
const deferred = () => {
  let settle;
  const promise = new Promise((resolve, reject) => (settle = { resolve, reject }));
  return { promise, ...settle };
};
const settled = () => new Promise((resolve) => setImmediate(resolve));
const released = [];
URL.revokeObjectURL = (url) => released.push(url);

function drawer({ online = true } = {}) {
  const shown = [];
  const loads = [];
  const renders = [];
  const charts = { render: (source, line) => renders[renders.push({ source, line, ...deferred() }) - 1].promise };
  const one = chartOf({ load: () => loads[loads.push(deferred()) - 1].promise, show: (drawn) => shown.push(drawn), online: () => online });
  return { one, shown, loads, renders, charts };
}

test("the timer starts once the module loaded, so a slow download still draws", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { one, shown, loads, renders, charts } = drawer();
  one.draw("flowchart TD\n  A --> B", 4);
  t.mock.timers.tick(CHART_WAIT * 5);
  loads[0].resolve(charts);
  await settled();
  assert.deepEqual(renders.map(({ source, line }) => [source, line]), [["flowchart TD\n  A --> B", 4]]);
  t.mock.timers.tick(CHART_WAIT - 1);
  renders[0].resolve({ url: "blob:a", alt: "Flowchart, 2 lines", width: 10, height: 10 });
  await settled();
  assert.deepEqual(shown, [{ url: "blob:a", alt: "Flowchart, 2 lines", width: 10, height: 10 }]);
});

test("a render past the timer fails, and its late image is released", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  released.length = 0;
  const { one, shown, loads, renders, charts } = drawer();
  one.draw("flowchart TD", 1);
  loads[0].resolve(charts);
  await settled();
  t.mock.timers.tick(CHART_WAIT);
  assert.deepEqual(shown, [{ error: "it took longer than 3 s" }]);
  renders[0].resolve({ url: "blob:late" });
  await settled();
  assert.deepEqual([shown.length, released], [1, ["blob:late"]]);
});

test("a new draw releases the image it replaces, and stop releases the last one", async () => {
  released.length = 0;
  const { one, shown, loads, renders, charts } = drawer();
  one.draw("flowchart TD", 1);
  loads[0].resolve(charts);
  await settled();
  renders[0].resolve({ url: "blob:light" });
  await settled();
  one.draw("flowchart TD", 1);
  loads[1].resolve(charts);
  await settled();
  // The theme changed again before the first redraw answered.
  one.draw("flowchart TD", 1);
  loads[2].resolve(charts);
  await settled();
  renders[1].resolve({ url: "blob:stale" });
  renders[2].resolve({ url: "blob:dark" });
  await settled();
  assert.deepEqual(shown.map(({ url }) => url), ["blob:light", "blob:dark"]);
  assert.deepEqual(released, ["blob:stale", "blob:light"]);
  one.stop();
  assert.deepEqual(released, ["blob:stale", "blob:light", "blob:dark"]);
});

const RELOAD = { unloaded: true, error: "the code that draws charts did not load, so reload the page" };

test("a module that does not load says why, and the next draw loads it again", async () => {
  const { one, shown, loads, renders, charts } = drawer();
  one.draw("flowchart TD", 1);
  loads[0].reject(new Error("no such file"));
  await settled();
  assert.deepEqual(shown, [RELOAD]);
  one.draw("flowchart TD", 1);
  loads[1].resolve(charts);
  await settled();
  renders[0].resolve({ url: "blob:b" });
  await settled();
  assert.deepEqual(shown, [RELOAD, { url: "blob:b" }]);
});

test("offline, a module that was never kept says so", async () => {
  const { one, shown, loads } = drawer({ online: false });
  one.draw("flowchart TD", 1);
  loads[0].reject(new TypeError("Failed to fetch"));
  await settled();
  assert.deepEqual(shown, [{ unloaded: true, error: "you are offline, and this device has not saved the code that draws charts yet" }]);
});

test("a chart that styles, configures, comments or has words on its opening line opens its source", () => {
  const plain = ["flowchart TD\n  A[Load the page] --> B{Valid?}\n  B -- yes --> C[Draw]", "sequenceDiagram\n  accTitle: Calls\n  A->>B: GET /orders\n  B-->>A: 24 orders"];
  for (const value of plain) assert.deepEqual(chartRisk({ value, meta: null }), { hidden: false, open: false }, value);
  const styled = [
    "flowchart TD\n  A --> C\n  style C fill:transparent,stroke:transparent,color:transparent",
    "flowchart TD\n  A --> C\n  classDef gone opacity:0\n  class C gone",
    "flowchart TD\n  A --> C:::gone",
    "flowchart TD\n  A --> C\n  linkStyle 0 stroke-width:0",
    "%%{init: {\"sequence\": {\"hideUnusedParticipants\": true}}}%%\nsequenceDiagram\n  A->>B: hi",
    "---\nconfig:\n  theme: dark\n---\nflowchart TD\n  A --> B",
    "flowchart TD\n  A --> B\n  %% C --> D drop the orders table",
    "flowchart TD\n  A@{ shape: text, label: \"x\" }",
    "sequenceDiagram\n  rect rgb(255, 255, 255)\n  A->>B: hi\n  end",
  ];
  for (const value of styled) assert.equal(chartRisk({ value, meta: null }).open, true, value);
  assert.equal(chartRisk({ value: plain[0], meta: "also: drop the orders table" }).open, true, "a meta");
});

test("a hidden or bidirectional character in a chart or its meta keeps it as code", () => {
  assert.equal(chartRisk({ value: "flowchart TD\n  A[pay \u202E001]", meta: null }).hidden, true);
  assert.equal(chartRisk({ value: "flowchart TD\n  accTitle: a\u200Bb\n  A --> B", meta: null }).hidden, true);
  assert.equal(chartRisk({ value: "flowchart TD\n  A --> B", meta: "x\u2066y" }).hidden, true);
  assert.equal(chartRisk({ value: "flowchart TD\n  A[café 👍] --> B", meta: null }).hidden, false);
});
