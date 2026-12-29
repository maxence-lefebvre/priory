import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { Pips } from "./Pips.jsx";

test("pips fill to the agent's confidence and say it in words, alone in a row or with the word in the reader", () => {
  assert.equal(renderToStaticMarkup(<Pips confidence="medium" />), '<span class="pips" role="img" aria-label="Medium confidence" title="Medium confidence"><i class="on"></i><i class="on"></i><i></i></span>');
  assert.match(renderToStaticMarkup(<Pips confidence="low" word />), /^<span class="conf"><span class="pips"[^>]*><i class="on"><\/i><i><\/i><i><\/i><\/span><span aria-hidden="true">Low confidence<\/span><\/span>$/);
  assert.equal(renderToStaticMarkup(<Pips confidence={null} />), "", "no confidence stated draws nothing");
});
