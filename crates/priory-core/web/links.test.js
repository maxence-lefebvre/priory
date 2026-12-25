import { test } from "node:test";
import assert from "node:assert/strict";
import { autolink } from "./links.js";
import { cpu } from "./fixtures/cpu.js";

const escaped = (value) => value.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const linked = (text, links, repo) => autolink(text, links, repo)
  .map((span) => (span.url ? `<a class="autolink" href="${escaped(span.url)}" rel="noopener noreferrer" target="_blank">${escaped(span.text)}</a>` : escaped(span.text)))
  .join("");

const LINKS = [
  { pattern: String.raw`\b([A-Z]{2,5}-\d+)\b`, url: "https://linear.app/acme/issue/$1" },
  { pattern: String.raw`\B#(\d+)\b`, url: "https://github.com/{repo}/issues/$1" },
];

test("links keys inside markup the text spells, which stays text", () => {
  const spans = autolink(`<a href="#12" title="ENG-7">it's #4</a>`, LINKS, "acme/app");

  assert.deepEqual(spans, [
    { text: `<a href="` },
    { text: "#12", url: "https://github.com/acme/app/issues/12" },
    { text: `" title="` },
    { text: "ENG-7", url: "https://linear.app/acme/issue/ENG-7" },
    { text: `">it's ` },
    { text: "#4", url: "https://github.com/acme/app/issues/4" },
    { text: "</a>" },
  ]);
});

test("drops a template that is not https, and a {repo} template when the task has no repository", () => {
  const links = [{ pattern: String.raw`\bdoc-(\d+)\b`, url: "javascript:alert($1)" }, ...LINKS];

  assert.deepEqual(autolink("doc-1 and #2", links, null), [{ text: "doc-1 and #2" }]);
});

test("percent-encodes what a group captured", () => {
  const links = [{ pattern: String.raw`\bsee:(\S+)`, url: "https://example.com/q?x=$1" }];

  assert.equal(
    linked(`see:a"b&c`, links, null),
    `<a class="autolink" href="https://example.com/q?x=a%22b%26c" rel="noopener noreferrer" target="_blank">see:a&#34;b&#38;c</a>`,
  );
});

test("an empty match does not hide a later match", () => {
  const links = [{ pattern: String.raw`\d*`, url: "https://example.com/$0" }];

  assert.equal(
    linked("abc123", links, null),
    `abc<a class="autolink" href="https://example.com/123" rel="noopener noreferrer" target="_blank">123</a>`,
  );
});

test("an empty match before an astral character moves past the whole character", () => {
  const links = [{ pattern: String.raw`\d*`, url: "https://example.com/$0" }];

  assert.equal(
    linked("😀123", links, null),
    `😀<a class="autolink" href="https://example.com/123" rel="noopener noreferrer" target="_blank">123</a>`,
  );
});

test("links a Desk card's bare URL and its owner/repo#N, and leaves the prose around them", () => {
  const rule = [{ pattern: String.raw`\b([\w.-]+)/([\w.-]+)#(\d+)\b`, url: "https://github.com/$1/$2/issues/$3" }];
  const text = "priory: landed wrong: acme/shop#212 of task 7 is red on dev: deploy cancelled https://github.com/acme/shop/actions/runs/1001.";

  assert.equal(
    linked(text, rule, null),
    `priory: landed wrong: <a class="autolink" href="https://github.com/acme/shop/issues/212" rel="noopener noreferrer" target="_blank">acme/shop#212</a>` +
      ` of task 7 is red on dev: deploy cancelled ` +
      `<a class="autolink" href="https://github.com/acme/shop/actions/runs/1001" rel="noopener noreferrer" target="_blank">https://github.com/acme/shop/actions/runs/1001</a>.`,
  );
});

test("a bare URL never takes an http target or markup around it", () => {
  assert.deepEqual(autolink("http://x.dev", [], null), [{ text: "http://x.dev" }]);
  assert.deepEqual(autolink(`<https://x.dev/a?b=1&c="2">`, [], null), [
    { text: "<" },
    { text: "https://x.dev/a?b=1&c=", url: "https://x.dev/a?b=1&c=" },
    { text: `"2">` },
  ]);
});

test("a bare URL ends at a backtick or ]", () => {
  assert.deepEqual(autolink("see `https://ci.example.com/x`", [], null), [
    { text: "see `" },
    { text: "https://ci.example.com/x", url: "https://ci.example.com/x" },
    { text: "`" },
  ]);
});

test("a long run of prose after a URL is left out in linear time", async () => {
  for (const tail of [")", ".)", "."]) {
    let spans = [];
    const took = await cpu(() => (spans = autolink(`https://a.dev/x${tail.repeat(65_536 / tail.length)}`, [], null)));
    const [span, rest] = spans;
    assert.equal(span.url, "https://a.dev/x");
    assert.equal(rest.text.length, 65_536);
    assert.ok(took < 1000, `${tail}: ${took.toFixed(0)} ms of CPU`);
  }
  const dotted = `https://a.dev/${".".repeat(65_536)}x`;
  const took = await cpu(() => assert.equal(autolink(dotted, [], null).at(-1)?.text, dotted));
  assert.ok(took < 1000, `dots: ${took.toFixed(0)} ms of CPU`);
  assert.deepEqual(autolink("(https://a.dev/b_(c)).", [], null).map((span) => span.text), ["(", "https://a.dev/b_(c)", ")."]);
});
