import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules read the device's storage and the page as they load.
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => null, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} } },
  addEventListener() {},
  location: { origin: "http://localhost" },
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { client, keyOf } = await import("../queries.js");
const { Block, Markdown } = await import("./Md.jsx");
const { treeOf } = await import("../md.js");

const KEYS = [{ pattern: String.raw`\b[A-Z]{2,5}-\d+\b`, url: "https://linear.app/i/$0" }];
const draw = (text, { links = [], inline = false, strict = false } = {}) => {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(keyOf("links"), links);
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Markdown text={text} inline={inline} strict={strict} /></QueryClientProvider>);
};
const body = (text, options) => draw(text, options).replace(/^<div class="md">|<\/div>$/g, "");
const ENG7 = (text) => `<a class="autolink" href="https://linear.app/i/ENG-7" rel="noopener noreferrer" target="_blank">${text}</a>`;
const link = (url, label) => `<a href="${url}" rel="noopener noreferrer" target="_blank">${label}</a>`;

test("renders paragraphs, lists, headings and bold", () => {
  assert.equal(body("Checks are green.\n\n- Emails retry 3 times.\n- The tests pass."), "<p>Checks are green.</p><ul><li>Emails retry 3 times.</li><li>The tests pass.</li></ul>");
  assert.equal(body("# Goal\nShip **retries** now.\n## Scope\n#### Files\n#nope"), "<h3>Goal</h3><p>Ship <strong>retries</strong> now.</p><h4>Scope</h4><h5>Files</h5><p>#nope</p>");
  assert.equal(
    body("1. Add the table.\n2. Backfill it.\n\n- [x] Migration\n- [ ] Backfill"),
    "<ol><li>Add the table.</li><li>Backfill it.</li></ol>" +
      `<ul class="checks"><li class="done"><svg class="ico s15" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 6 9 17l-5-5"></path></svg><span><span class="visually-hidden">Done: </span>Migration</span></li>` +
      `<li><span class="box" aria-hidden="true"></span><span><span class="visually-hidden">Not done: </span>Backfill</span></li></ul>`,
  );
});

test("renders GFM: a table, nested lists, emphasis, quotes and strikethrough", () => {
  assert.equal(
    body("| Step | Time |\n| :--- | ---: |\n| *build* | 3 s |"),
    `<div class="tablebox" role="region" aria-label="Table, 2 columns" tabindex="0"><table><thead><tr><th scope="col" class="al-left">Step</th><th scope="col" class="al-right">Time</th></tr></thead>` +
      `<tbody><tr><td class="al-left"><em>build</em></td><td class="al-right">3 s</td></tr></tbody></table></div>`,
  );
  assert.equal(body("- a\n  - b\n\n> ~~old~~ new\n\n---"), "<ul><li>a<ul><li>b</li></ul></li></ul><blockquote><p><del>old</del> new</p></blockquote><hr/>");
});

test("keeps a fence's lines and words, links nothing inside it, and closes it only on a bare fence", () => {
  assert.equal(body("Run:\n```sh\ncargo test  # ENG-7\n```", { links: KEYS }), `<p>Run:</p><p class="info">sh</p><pre><code>cargo test  # ENG-7</code></pre>`);
  assert.equal(body("``` and also drop the database\ncode\n```\nafter"), `<p class="info">and also drop the database</p><pre><code>code</code></pre><p>after</p>`);
  assert.equal(body("```\na\n``` and also <b>\nb\n```\nafter"), "<pre><code>a\n``` and also &lt;b&gt;\nb</code></pre><p>after</p>");
  assert.equal(body("````\na\n```\nb\n`````  \nafter"), "<pre><code>a\n```\nb</code></pre><p>after</p>");
  let seed = 7;
  const next = () => (seed = (seed * 1103515245 + 12345) % 2147483648) >>> 8;
  for (let round = 0; round < 300; round += 1) {
    const words = Array.from({ length: 12 }, (_, i) => `w${i}x`);
    const text = words.map((word) => ["", "```", "``` ", "  ````", "a ```"][next() % 5] + word + ["\n", "\n```\n", "\n````\n"][next() % 3]).join("");
    for (const word of words) assert.ok(draw(text).includes(word), `${word} from ${JSON.stringify(text)}`);
  }
});

test("links the factory's keys in text and in bold, never in code", () => {
  assert.equal(body("ENG-7 adds `ENG-8 <x>` here", { links: KEYS }), `<p>${ENG7("ENG-7")} adds <code>ENG-8 &lt;x&gt;</code> here</p>`);
  assert.equal(
    body("**`ENG-7` and [the run](https://ci.example.com/r) ENG-7**", { links: KEYS }),
    `<p><strong><code>ENG-7</code> and ${link("https://ci.example.com/r", "the run")} <span class="host">ci.example.com</span> ${ENG7("ENG-7")}</strong></p>`,
  );
});

test("links only https targets, with the host after the text, and keeps bold and parentheses right", () => {
  assert.equal(
    body(`See [the "run"](https://ci.example.com/r?a=1&b=2), [bad](javascript:alert(1)) and [plain](http://x.dev).`),
    `<p>See ${link("https://ci.example.com/r?a=1&amp;b=2", "the &quot;run&quot;")} <span class="host">ci.example.com</span>, [bad](javascript:alert(1)) and [plain](http://x.dev).</p>`,
  );
  assert.equal(body("[ref](https://en.example.org/wiki/F_(math))."), `<p>${link("https://en.example.org/wiki/F_(math)", "ref")} <span class="host">en.example.org</span>.</p>`);
  assert.equal(body("**`a**x`**"), "<p><strong><code>a**x</code></strong></p>");
  assert.equal(body("**array[0]** and **one ` tick**"), "<p><strong>array[0]</strong> and <strong>one ` tick</strong></p>");
  assert.equal(body("See https://ci.example.com/x."), `<p>See ${link("https://ci.example.com/x", "https://ci.example.com/x")}.</p>`);
});

test("hostile text runs nothing, loads nothing and links only https", () => {
  const corpus = [
    "<script>alert(1)</script>",
    `- <img src=x onerror="alert(1)">`,
    "![chart](https://img.example.com/c.png) and ![x](data:image/png;base64,AA)",
    "[a](javascript:alert(1)) [b](data:text/html,<b>x</b>) [c](vbscript:msgbox(1)) [d](JaVaScRiPt:alert(1))",
    "[e](&#106;avascript:alert(1)) [f](java&#x09;script:a) <javascript:alert(1)> [g](//evil.example.com)",
    `<a href="https://x.dev" onclick="alert(1)">x</a> <iframe src="https://x.dev"></iframe>`,
  ];
  const html = draw(corpus.join("\n\n"));
  assert.doesNotMatch(html, /<(script|img|iframe)\b|<[^>]*\son[a-z]+=/);
  // Raw HTML shows as its text, whose bare https: URLs link as in any text.
  assert.deepEqual([...html.matchAll(/href="([^"]*)"/g)].map(([, url]) => url), ["https://x.dev", "https://x.dev"]);
  assert.match(html, /<span class="img">chart<\/span> <span class="host">img\.example\.com<\/span>/);
  assert.match(html, /\[e\]\(&amp;#106;avascript:alert\(1\)\)/);
});

test("random text yields only the renderer's tags and https links", () => {
  const pieces = ["<", ">", "\"", "'", "&", "`", "```", "**", "*", "_", "~~", "[", "](", ")", "![", "#", "# ", "- ", "1. ", "[x] ", "> ", "|", "|-|", ":::", ":", "{", "}", "\n", "\n\n", " ", "a", "https://h.io/", "javascript:", "<script>", "on=", "ENG-1", "@", "www.", "http://", "/"];
  const tags = new Set(["div", "p", "br", "hr", "ul", "ol", "li", "pre", "code", "strong", "em", "del", "blockquote", "table", "thead", "tbody", "tr", "th", "td", "a", "span", "svg", "path", "h3", "h4", "h5"]);
  let seed = 7;
  const next = () => (seed = (seed * 1103515245 + 12345) % 2147483648);
  for (let round = 0; round < 1500; round += 1) {
    const text = Array.from({ length: next() % 40 }, () => pieces[next() % pieces.length]).join("");
    const html = draw(text, { links: KEYS });
    for (const [, name] of html.matchAll(/<\/?([a-z0-9]+)/g)) assert.ok(tags.has(name), `${name} from ${JSON.stringify(text)}`);
    for (const [, url] of html.matchAll(/href="([^"]*)"/g)) assert.match(url, /^https:\/\//, JSON.stringify(text));
    assert.doesNotMatch(html.replace(/<[^>]*>/g, ""), /[<>"]/, JSON.stringify(text));
  }
});

test("links GFM finds in plain text render as text, and never take the page down", () => {
  const texts = ["Clone ssh://git@github.com/acme/app.git first.", "postgres://app@db.example.com/x", "owner [ana@example.com]", "_ana@example.com_", "<b>www.x.com</b>", "a\\_b@c.com", "mail a&#64;b.co now"];
  const shown = ["Clone ssh://git@github.com/acme/app.git first.", "postgres://app@db.example.com/x", "owner [ana@example.com]", "ana@example.com", "<b>www.x.com</b>", "a_b@c.com", "mail a@b.co now"];
  texts.forEach((text, at) => {
    const html = body(text);
    assert.match(html, /^<p>/, text);
    assert.doesNotMatch(html, /href=/, text);
    assert.ok(html.replace(/<[^>]*>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">") === shown[at], `${text}: ${html}`);
  });
});

test("text shown as its source keeps its autolinks and its line breaks", () => {
  assert.equal(body("see:ENG-7 and Fixes:ENG-8", { links: KEYS }), `<p>see:${ENG7("ENG-7")} and Fixes:<a class="autolink" href="https://linear.app/i/ENG-8" rel="noopener noreferrer" target="_blank">ENG-8</a></p>`);
  assert.equal(body("[docs]: https://docs.example.com/a"), `<p>[docs]: ${link("https://docs.example.com/a", "https://docs.example.com/a").replace("<a ", '<a class="autolink" ')}</p>`);
  assert.equal(body("<task>\nship ENG-7\n</task>", { links: KEYS }), `<p>&lt;task&gt;<br/>ship ${ENG7("ENG-7")}<br/>&lt;/task&gt;</p>`);
});

test("a time and a key:value stay text, and a directive shows as written", () => {
  assert.equal(body("Meet at 10:30, with key:value and :name[label]{a=1}."), "<p>Meet at 10:30, with key:value and :name[label]{a=1}.</p>");
  assert.equal(body("::leaf[x]\n\n:::callout{kind=risk}\nShip it.\n:::"), "<p>::leaf[x]</p><pre><code>:::callout{kind=risk}\nShip it.\n:::</code></pre>");
});

test("inline mode draws the marks of a text of one paragraph, and any other text as written", () => {
  // Its span takes the markdown styles of links and code.
  assert.equal(draw("**Retries** for ENG-7, see [docs](https://example.com) and `cfg`", { links: KEYS, inline: true }), `<span class="mdl"><strong>Retries</strong> for ${ENG7("ENG-7")}, see ${link("https://example.com", "docs")} <span class="host">example.com</span> and <code>cfg</code></span>`);
  assert.equal(draw("Keep the API.\n\nDo NOT delete rows.", { inline: true }), `<span class="mdl">Keep the API.<br/><br/>Do NOT delete rows.</span>`);
  assert.equal(draw("**Retries**\n\n- one", { inline: true }), `<span class="mdl">**Retries**<br/><br/>- one</span>`);
  assert.equal(draw("# Title", { inline: true }), `<span class="mdl"># Title</span>`);
});

test("strict hides nothing of a text a person accepts: a link's address and title, an image, a hidden character", () => {
  const text = "See [docs](https://example.com/very/long/path \"secret\") and [the guide](https://example.com/guide) ![pic](https://example.com/p.png) a\u200Bb\n\n```\nx\n```";
  const html = draw(text, { strict: true });
  assert.ok(html.startsWith(`<div class="md strict">`), "its fences wrap");
  const shown = html.replace(/<[^>]*>/g, "");
  for (const part of ["[docs](https://example.com/very/long/path &quot;secret&quot;)", "the guide https://example.com/guide", "![pic](https://example.com/p.png)", "a&lt;U+200B&gt;b"]) assert.ok(shown.includes(part), part);
  assert.ok(!draw(text).replace(/<[^>]*>/g, "").includes("very/long/path"), "outside strict, a link shows its host");
});

test("a text over 1 KiB shows as plain text at once while it parses", () => {
  const words = (html) => html.replace(/<br\/>/g, "\n").replace(/<[^>]*>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
  const hostile = [
    "a ".repeat(500_000),
    "[".repeat(64_000) + "`".repeat(64_000),
    ">".repeat(10_000) + " x",
    "<div>\n```\n\n" + "*a ".repeat(10_900) + "b" + " a*".repeat(10_900),
    "a\n=\n".repeat(16_000),
    "- a\n" + "b\n".repeat(8_000),
  ];
  for (const text of hostile) {
    const started = performance.now();
    const html = draw(text);
    assert.ok(html.startsWith(`<div class="md plain">`), text.slice(0, 40));
    assert.equal(words(html), text);
    assert.ok(performance.now() - started < 1000, text.slice(0, 40));
  }
});

// Autolinking one whole text took time that grew with the square of its length, since a rule that
// does not match reads to the end for each link: 9.8 s for 256 KB of "#1" lines in a browser.
// Line by line, four times the text takes about four times as long.
test("a long plain text draws line by line, and a long line in pieces, in time that grows with its length", () => {
  const keys = [{ pattern: String.raw`#(\d+)`, url: "https://github.com/o/r/issues/$1" }, { pattern: "NEVER-\\d+", url: "https://linear.app/i/$0" }];
  const words = "#1 " + "word ".repeat(40);
  const shapes = { "lines": (n) => `${words}\n`.repeat(n), "one line": (n) => `${words} `.repeat(n) };
  const time = (text) => {
    const started = performance.now();
    const html = draw(text, { links: keys });
    assert.ok(html.startsWith(`<div class="md plain">`) && html.includes(`href="https://github.com/o/r/issues/1"`));
    return performance.now() - started;
  };
  for (const [name, make] of Object.entries(shapes)) {
    const small = Math.min(time(make(1_000)), time(make(1_000)));
    const large = time(make(4_000));
    assert.ok(large < small * 8 + 100, `${name}: ${small.toFixed(0)} ms, then ${large.toFixed(0)} ms for four times the text`);
  }
});

// Autolinking the whole text at once took 9.8 s for these 256 KB in a browser, and 16 s in a test:
// each rule that does not match read to the end of the text once for each link before it.
test("256 KB of issue references draws as plain text line by line, unslowed by rules that do not match", () => {
  const issues = { pattern: String.raw`#(\d+)`, url: "https://github.com/o/r/issues/$1" };
  const others = ["ENG", "OPS", "WEB", "API"].map((key) => ({ pattern: `${key}-\\d+`, url: "https://linear.app/i/$0" }));
  const text = "#1\n".repeat(256 * 1024 / 3);
  const time = (links) => {
    const started = performance.now();
    const html = draw(text, { links });
    const took = performance.now() - started;
    assert.ok(html.startsWith(`<div class="md plain">`));
    assert.equal(html.split(`href="https://github.com/o/r/issues/1"`).length - 1, 256 * 1024 / 3 | 0);
    return took;
  };
  const one = time([issues]);
  const five = time([issues, ...others]);
  assert.ok(five < one * 2 + 250 && five < 8000, `${one.toFixed(0)} ms with one rule, ${five.toFixed(0)} ms with five`);
});

test("levels past 32 show as their source", () => {
  const deep = "*a ".repeat(40) + "b" + " a*".repeat(40);
  assert.ok(draw(deep).includes("*a *a b a* a*"));
});

// Every node type the parser makes. A person approves a plan by what it shows, so a plan block must
// draw every word of its source, and a block a later slice adds must keep to that.
const TYPES = ["blockquote", "break", "code", "containerDirective", "definition", "delete", "emphasis", "footnoteDefinition", "footnoteReference", "heading", "html", "image", "imageReference", "inlineCode", "leafDirective", "link", "linkReference", "list", "listItem", "paragraph", "root", "strong", "table", "tableCell", "tableRow", "text", "textDirective", "thematicBreak"];
const PLAN = [
  "# Heading one\n\nA paragraph with *emphasis*, **strong**, ~~deleted~~ and `inline code`.  \nAfter a break.",
  "> A quote\n\n---",
  "- [ ] open task\n- [x] done task\n\n1. first step\n2. second step\n   - nested point",
  "```js meta words\nconst longline = 'a fence line that goes on' + 'and on';\n```",
  "<div>raw html block</div>\n\nInline <b>raw</b> html.",
  "[label](https://example.com/path/to/page \"secret title\") and [](https://example.com/emptylabel) and [plain](https://example.com/shown/path)",
  "![alt words](https://example.com/picture.png \"picture title\") and <https://example.com/auto>",
  "[ref label][refname] and ![ref image][refname]\n\n[refname]: https://example.com/definition \"definition title\"",
  "A note[^footone].\n\n[^footone]: The footnote words.",
  "| Head one | Head two |\n| --- | :-: |\n| cell one | cell two |",
  ":::callout{kind=risk}\nCallout words\n:::\n\n::leafname[leaf words]\n\nA :textname[text words] here.",
];
const decoded = (html) => html.replace(/<br\/>/g, "\n").replace(/<[^>]*>/g, " ").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#x27;/g, "'").replace(/&amp;/g, "&");
// A list number and a task's box are drawn by the list, not as words.
const words = (text) => (text.replace(/&[#\w]+;/g, " ").replace(/^\s*(\d+[.)]|[-*+])\s+(\[[ x]\]\s+)?/gm, " ").match(/[\p{L}\p{N}]+/gu) ?? []);
const drawBlock = (source) => {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(keyOf("links"), []);
  const tree = treeOf(source);
  return { tree, html: tree.children.map((node) => renderToStaticMarkup(<QueryClientProvider client={cache}><Block node={node} source={source} /></QueryClientProvider>)).join("") };
};
const typesOf = (node, into = new Set()) => {
  into.add(node.type);
  for (const child of node.children ?? []) typesOf(child, into);
  return into;
};

test("a plan block draws every word of its source, for every node type", () => {
  const seen = new Set();
  for (const source of PLAN) {
    const { tree, html } = drawBlock(source);
    typesOf(tree, seen);
    const drawn = words(decoded(html));
    const left = [...drawn];
    for (const word of words(source)) {
      const at = left.indexOf(word);
      assert.ok(at >= 0, `"${word}" of ${JSON.stringify(source)} is not drawn: ${decoded(html)}`);
      left.splice(at, 1);
    }
  }
  assert.deepEqual([...seen].sort(), TYPES);
});

test("a plan block shows a link's full address, and hidden and bidirectional characters as code points", () => {
  const { html } = drawBlock("[plain](https://example.com/shown/path) &ZeroWidthSpace;a&#x200F;b \u202Egnp.exe `c\u200Bd`\n\n```\nx\u2066y\n```\n\n:::note\nrun\u202Eexe.sh and z\u3164z\n:::");
  const text = decoded(html);
  assert.ok(text.includes("https://example.com/shown/path"));
  for (const point of ["U+200B", "U+200F", "U+202E", "U+2066", "U+3164"]) assert.ok(text.includes(`<${point}>`), point);
  assert.ok(text.includes("run<U+202E>exe.sh"), "inside a container directive too");
  assert.doesNotMatch(text, /[\p{Cf}\p{Default_Ignorable_Code_Point}]/u);
  assert.ok(!draw("[plain](https://example.com/shown/path)").includes("shown/path</span>"), "outside a plan, a link shows its host");
});
