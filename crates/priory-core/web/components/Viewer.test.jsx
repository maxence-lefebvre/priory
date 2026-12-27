import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";

const { Large, fitOf, zoomed } = await import("./Viewer.jsx");

const DRAWN = { url: "blob:a", alt: "Before: 12 results", width: 1280, height: 800 };

test("the viewer opens at the zoom that fits its box, never over the drawing's own size, from 25 to 400 %", () => {
  assert.equal(fitOf(DRAWN, 358, 700), 0.28, "a desktop shot on a phone");
  assert.equal(fitOf({ width: 400, height: 300 }, 1100, 700), 1);
  assert.equal(zoomed(0.1), 0.25);
  assert.equal(zoomed(9), 4);
});

test("closed, the viewer is its Open large button after what else opens it, with no dialog", () => {
  const html = renderToStaticMarkup(<Large drawn={DRAWN}>{(open) => <button type="button" className="picbox" onClick={open}>shot</button>}</Large>);
  assert.match(html, /^<button type="button" class="picbox">shot<\/button><button type="button" class="openlarge"><svg[^]*?<\/svg>Open large<\/button>$/);
  assert.equal(renderToStaticMarkup(<Large drawn={DRAWN} />).match(/<button/g).length, 1, "a chart has the button alone");
});
