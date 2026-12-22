import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { LinkCards } from "./LinkCards.jsx";

const draw = (props) => renderToStaticMarkup(<LinkCards {...props} />);
const review = { title: "Review and screenshots", url: "https://claude.ai/artifact/abc", kind: "artifact" };

test("a card is a new-tab https link whose title and host render as text", () => {
  const html = draw({ links: [{ title: "<img src=x onerror=alert(1)>", url: "https://github.com/o/r/pull/1", kind: "page" }] });
  assert.match(html, /<a class="lcard" href="https:\/\/github.com\/o\/r\/pull\/1" target="_blank" rel="noopener noreferrer">/);
  assert.match(html, /<span class="ltitle">&lt;img src=x onerror=alert\(1\)&gt;<\/span>/);
  assert.match(html, /<span class="lcap">Page, github.com<\/span>/);
  assert.doesNotMatch(html, /<img|<iframe/);
});

test("only a claude.ai artifact path is labelled a Claude artifact", () => {
  assert.match(draw({ links: [review] }), /Claude artifact, claude\.ai/);
  assert.match(draw({ links: [{ ...review, url: "https://files.example.net/artifact/abc" }] }), /<span class="lcap">Artifact, files\.example\.net<\/span>/);
});

test("a link that is not https: draws no anchor and says why", () => {
  for (const url of ["javascript:alert(1)", "data:text/html,x", "http://example.com/"]) {
    const html = draw({ links: [{ title: "Open the dashboard", url }] });
    assert.doesNotMatch(html, /<a |href=/, url);
    assert.match(html, /Open the dashboard.*Not a safe link: only https: opens\./, url);
  }
});

test("no links draw nothing, one link takes no heading, and a dropped count names the runner", () => {
  assert.equal(draw({ links: [] }), "");
  assert.equal(draw({}), "");
  assert.doesNotMatch(draw({ links: [review], heading: "Open these before you answer" }), /Open these/);
  assert.match(draw({ links: [review, review], heading: "Open these before you answer" }), /<h3 class="lhead3">Open these before you answer<\/h3>/);
  assert.match(draw({ links: [review], more: 2, runner: "laptop" }), /2 more links are only on laptop\./);
});

test("links that are not a list draw nothing, or only the dropped count", () => {
  for (const links of ["https://a.com", { 0: review, length: 1 }, null, 7]) {
    assert.equal(draw({ links }), "", JSON.stringify(links));
    assert.match(draw({ links, more: 1, runner: "laptop" }), /<ul aria-label="Links"><\/ul><p class="note">1 more link is only on laptop\.<\/p>/, JSON.stringify(links));
  }
});
