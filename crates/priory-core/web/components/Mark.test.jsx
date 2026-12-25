import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { Mark, PARTY_MARK } from "./Mark.jsx";

const KINDS = ["you", "agent", "room", "world", "done", "stopped", "auto"];

test("each mark is an image with its own name and its own shape, so it reads without colour", () => {
  const drawn = KINDS.map((kind) => renderToStaticMarkup(<Mark kind={kind} />));
  const names = drawn.map((html) => html.match(/role="img" aria-label="([^"]+)"/)[1]);
  assert.deepEqual(names, ["Yours", "An agent works", "Waits for room", "Waits on the world", "Done", "Stopped", "Answered for you"]);
  const shapes = drawn.map((html) => html.replace(/^<svg[^>]*>|<\/svg>$/g, ""));
  assert.equal(new Set(shapes).size, KINDS.length);
});

test("a label renames the mark, and every party has one", () => {
  assert.match(renderToStaticMarkup(<Mark kind="auto" label="Autopilot answered" />), /aria-label="Autopilot answered"/);
  assert.deepEqual(Object.values(PARTY_MARK).filter((kind) => !KINDS.includes(kind)), []);
});
