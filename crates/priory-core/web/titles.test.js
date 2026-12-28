import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const APP = readFileSync(new URL("./app.css", import.meta.url), "utf8");
const STRUCTURE = readFileSync(new URL("../../../design/tokens/structure.css", import.meta.url), "utf8");

// Every rule that styles a page title: an h1 outside Markdown, with a font set.
// Screen-reader titles (`h1.sr`) and detail headings (`.question`) are not page titles.
// The review page's title bar sets its title smaller, as the floor's prototype does, so the code
// keeps the window: `.rvtitleline` is its one exception.
function titleRules() {
  return [...APP.matchAll(/([^{}]+)\{([^}]*)\}/g)]
    .map(([, selector, body]) => ({ selector: selector.trim(), body }))
    .filter(({ selector, body }) => /\bh1\b/.test(selector) && !/^\.md\b/.test(selector) && !/\.rvtitleline\b/.test(selector) && /\bfont(-size)?:/.test(body));
}

test("every page title takes its size from --type-page", () => {
  const rules = titleRules();
  assert.ok(rules.length >= 5, `found only ${rules.map((r) => r.selector).join(", ")}`);
  for (const { selector, body } of rules) {
    assert.match(body, /\bfont:[^;]*var\(--type-page\)/, `${selector} sets its own title size`);
  }
});

test("--type-page is 26 / 32, 21 / 26 on a phone, and --type-screen is retired", () => {
  assert.match(STRUCTURE, /--type-page:\s*26px\/32px;/);
  assert.match(STRUCTURE, /@media \(max-width: 599px\) \{[^}]*--type-page:\s*21px\/26px;/);
  assert.doesNotMatch(STRUCTURE, /--type-screen/);
  assert.doesNotMatch(APP, /--type-screen/);
});
