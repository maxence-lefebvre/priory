import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { Checks } from "./Checks.jsx";

const checks = [{ name: "e2e", conclusion: "skipped" }, { name: "lint", conclusion: "success" }, { name: "test", conclusion: "success" }];

test("the checks read one sum line, the failing check open under it and the rest behind Show", () => {
  const html = renderToStaticMarkup(<Checks checks={[...checks, { name: "typecheck", conclusion: "failure" }]} />);

  assert.match(html, /^<div class="pr-checks">/);

  assert.match(html, /<p class="sum"><span class="tile danger sm" role="img" aria-label="failed">.*<\/span><b class="t-danger">1 check failing<\/b><span>2 passed, 1 skipped<\/span><\/p>/);
  assert.match(html, /<li><span class="tile danger sm"[^>]*>.*<\/span><span>typecheck<\/span><span>failed<\/span><\/li>/);
  assert.match(html, /<button type="button" class="ghost" aria-expanded="false" aria-label="Show 2 passed and 1 skipped">Show 2 passed and 1 skipped<\/button>/);
  assert.doesNotMatch(html, /lint|<span>test<\/span>/);
});

test("checks that all passed fold into the sum line, with Show at its end", () => {
  const html = renderToStaticMarkup(<Checks checks={checks} />);

  assert.match(html, /<b class="t-ok">2 checks passed<\/b><span>1 skipped<\/span><button type="button" class="ghost" aria-expanded="false" aria-label="Show 2 passed and 1 skipped">Show<\/button><\/p>/);
  assert.doesNotMatch(html, /<li>/);
});

test("no checks draw nothing", () => {
  assert.equal(renderToStaticMarkup(<Checks checks={[]} />), "");
});

test("two failing checks with one name each draw a row, and one that ran out of time reads timed out", () => {
  const html = renderToStaticMarkup(<Checks checks={[{ name: "test", conclusion: "timed_out" }, { name: "test", conclusion: "failure" }]} />);

  assert.equal(html.match(/<span>test<\/span><span>failed<\/span>/g)?.length, 1);
  assert.equal(html.match(/<span>test<\/span><span>timed out<\/span>/g)?.length, 1);
  assert.match(html, /<b class="t-danger">2 checks failing<\/b>/);
});
