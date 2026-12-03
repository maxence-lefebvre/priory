import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { Checks } from "./Checks.jsx";

const checks = [{ name: "e2e", conclusion: "skipped" }, { name: "lint", conclusion: "success" }, { name: "test", conclusion: "success" }];

test("the checks read one sum line, the failing check open under it and the rest behind Show", () => {
  const html = renderToStaticMarkup(<Checks checks={[...checks, { name: "typecheck", conclusion: "failure" }]} />);

  assert.match(html, /<p class="sum"><span class="tile danger sm" role="img" aria-label="failed">.*<\/span><b class="t-danger">1 check failing<\/b><span>2 passed, 1 skipped<\/span><\/p>/);
  assert.match(html, /<li><span class="tile danger sm"[^>]*>.*<\/span><span>typecheck<\/span><span>failure<\/span><\/li>/);
  assert.match(html, /<button type="button" class="ghost" aria-expanded="false">Show 2 passed and 1 skipped<\/button>/);
  assert.doesNotMatch(html, /lint|<span>test<\/span>/);
});

test("checks that all passed fold into the sum line, with Show at its end", () => {
  const html = renderToStaticMarkup(<Checks checks={checks} />);

  assert.match(html, /<b class="t-ok">2 checks passed<\/b><span>1 skipped<\/span><button type="button" class="ghost" aria-expanded="false">Show<\/button><\/p>/);
  assert.doesNotMatch(html, /<li>/);
});

test("no checks draw nothing", () => {
  assert.equal(renderToStaticMarkup(<Checks checks={[]} />), "");
});
