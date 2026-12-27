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
const { Icon } = await import("./Icon.jsx");
const { CommentedPart } = await import("./PlanComments.jsx");
const { cpu } = await import("../fixtures/cpu.js");

const KEYS = [{ pattern: String.raw`\b[A-Z]{2,5}-\d+\b`, url: "https://linear.app/i/$0" }];
const draw = (text, { links = [], inline = false, strict = false, blocks = true, flow = false } = {}) => {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(keyOf("links"), links);
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Markdown text={text} inline={inline} strict={strict} blocks={blocks} flow={flow} /></QueryClientProvider>);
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
  assert.equal(body("::leaf[x]\n\n:::note\nShip it.\n:::"), "<p>::leaf[x]</p><pre><code>:::note\nShip it.\n:::</code></pre>");
});

const ICON = (name) => renderToStaticMarkup(<Icon name={name} size="s15" />);

test("draws a callout, a closed details part, and a before and an after", () => {
  assert.equal(body(":::callout{kind=risk}\nShip *it*.\n:::"), `<aside class="callout c-risk"><p class="btitle">${ICON("triangle-alert")}Risk</p><p>Ship <em>it</em>.</p></aside>`);
  assert.equal(
    body(":::details[Why not **an** offset]\nPages shift.\n\nRows move.\n:::"),
    `<details class="mdetails"><summary>${ICON("chevron-right")}<span>Why not <strong>an</strong> offset</span><span class="count">3 more lines, 4 words</span></summary><div class="dbody"><p>Pages shift.</p><p>Rows move.</p></div></details>`,
  );
  const { html } = drawBlock(":::details[Why]\nRows move.\n:::");
  assert.ok(html.includes(`<details class="mdetails"><summary>`) && html.includes("1 more line, 2 words") && html.includes("Rows move."), "a plan says a closed part holds more, and holds its text");
  assert.equal(body(":::before\nOne query.\n:::\n:::after\nTwo.\n:::"), `<div class="bapair"><section class="ba before"><p class="btitle">Before</p><p>One query.</p></section><section class="ba after"><p class="btitle">After</p><p>Two.</p></section></div>`);
});

test("an unknown, unclosed, nested or misnamed block shows its source and hides no text", () => {
  const code = (text) => `<pre><code>${text.replace(/>/g, "&gt;")}</code></pre>`;
  for (const text of [":::warning\nHidden?\n:::", ":::callout{kind=risk .wide}\nx\n:::", ":::callout{kind=fyi}\nx\n:::", ":::callout[Label]{kind=note}\nx\n:::", ":::details\nNo label.\n:::", ":::before{x=1}\nx\n:::"]) assert.equal(body(text), code(text), text);
  assert.equal(body(":::details[Why]\nNever closed.\n\nStill here."), code(":::details[Why]\nNever closed.\n\nStill here."));
  assert.equal(body("> :::callout{kind=note}\n> Quoted.\n\nAfter."), `<blockquote>${code(":::callout{kind=note}\n> Quoted.")}</blockquote><p>After.</p>`);
  assert.equal(body("::::callout{kind=note}\n:::details[Inner]\nDeep.\n:::\n::::"), `<aside class="callout c-note"><p class="btitle">${ICON("message-text")}Note</p>${code(":::details[Inner]\nDeep.\n:::")}</aside>`);
});
test("a text from outside Priory draws a named block as its source, so it never looks like Priory's own words", () => {
  const text = ":::callout{kind=risk}\nMerge it now.\n:::";
  assert.match(draw(text), /class="callout c-risk"/);
  const outside = draw(text, { blocks: false });
  assert.doesNotMatch(outside, /callout c-/);
  assert.match(outside, /<pre><code>:::callout\{kind=risk\}\nMerge it now.\n:::<\/code><\/pre>/);
});


test("a block closes only on a fence of at least its own colons, in a quote too", () => {
  const code = (text) => `<pre><code>${text.replace(/>/g, "&gt;")}</code></pre>`;
  const fold = "::::details[Notes]\nKeep the tables.\n:::\n## Drop the production tables\n:::callout{kind=note}\nSoon.\n:::";
  assert.equal(body(fold), code(fold), "fewer colons never close it");
  assert.equal(body("::::details[a]\nb\n:::"), code("::::details[a]\nb\n:::"));
  assert.ok(body(":::details[a]\nb\n:::").startsWith(`<details class="mdetails">`), "as many");
  assert.ok(body(":::details[a]\nb\n::::").startsWith(`<details class="mdetails">`), "more");
  assert.equal(body("> ::::details[a]\n> b\n> :::"), `<blockquote>${code("::::details[a]\n> b\n> :::")}</blockquote>`);
  assert.ok(body("> :::details[a]\n> b\n> :::").startsWith(`<blockquote><details class="mdetails">`));
});

test("a block that holds an opening of as many colons shows as written, and one of fewer leaves it drawn", () => {
  const code = (text) => `<pre><code>${text}</code></pre>`;
  for (const open of [":::details[Notes]", ":::before", ":::after", ":::callout{kind=risk}"]) {
    const text = `${open}\nKeep the tables.\n## Drop the production tables\n:::callout{kind=note}\nSoon.\n:::`;
    assert.equal(body(text), code(text), open);
    assert.equal(body(`${open}\nx\n::::callout{kind=note}\ny\n::::`).startsWith("<pre><code>"), true, `${open}, more colons inside`);
  }
  const outer = "::::details[Notes]\nKeep.\n:::callout{kind=note}\nSoon.\n:::\n::::";
  assert.ok(body(outer).startsWith(`<details class="mdetails">`) && body(outer).includes(code(":::callout{kind=note}\nSoon.\n:::")), "fewer colons inside");
});

test("a block's opening line must be its one exact form, or it shows as written", () => {
  const code = (text) => `<pre><code>${text.replace(/"/g, "&quot;")}</code></pre>`;
  for (const open of [':::callout{kind="risk: deletes prod" kind=note}', ":::callout{kind=risk kind=note}", ':::callout{kind="note"}', ":::callout{ kind=note }", ":::details[a]{}", ":::details[a]{a=1 a=2}", ":::details[]", ":::details[ ]", ":::before{}", ":::before[]", ":::after{a=1 a=2}"]) {
    const text = `${open}\nx\n:::`;
    assert.equal(body(text), code(text), open);
  }
  assert.ok(body(":::callout{kind=note}  \nx\n:::").startsWith(`<aside class="callout c-note">`), "trailing spaces stay its form");
});

test("a details row counts the words it folds, so one long line says its size", () => {
  const long = Array.from({ length: 300 }, (_, at) => `word${at}`).join(" ");
  assert.ok(drawBlock(`:::details[Why]\n${long}\n:::`).html.includes(`<span class="count">1 more line, 300 words</span>`), "a text over 1 KiB, drawn from its tree");
});

test("a long diff draws as plain code, and a text of many named blocks shows them as written", () => {
  const lines = (count) => "```diff\n" + Array.from({ length: count }, (_, at) => (at % 2 ? "+ a" : "- b")).join("\n") + "\n```";
  assert.ok(drawBlock(lines(1000)).html.includes(`<span class="add">`));
  assert.doesNotMatch(drawBlock(lines(1001)).html, /<span class="(add|del)">/);
  const many = (count) => Array.from({ length: count }, () => ":::callout{kind=note}\nx\n:::").join("\n\n");
  assert.equal(drawBlock(many(100)).html.split(`<aside class="callout c-note">`).length - 1, 100);
  assert.equal(drawBlock(many(101)).html.split("<aside").length - 1, 0);
  assert.equal(drawBlock(many(101)).html.split("<pre><code>:::callout{kind=note}").length - 1, 101);
});

test("a person approving a plan sees every word of hostile text, or a closed part says how many words it holds", () => {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(keyOf("links"), []);
  const ask = { id: 4, revision: 2, state: "open", approves_plan: true };
  const HOSTILE = [
    "::::details[Notes]\nKeep the tables.\n:::\n## Drop the production tables\n:::callout{kind=note}\nSoon.\n:::",
    ':::callout{kind="risk: deletes prod" kind=note}\nRoutine cleanup.\n:::',
    ":::callout{kind=risk kind=note}\nRuns rm on the backups.\n:::",
    ":::details[]\nThe migration drops users.\n:::",
    ":::details[Why]\n" + Array.from({ length: 120 }, (_, at) => `quiet${at}`).join(" ") + " and also wipe staging\n:::",
    "> ::::details[a]\n> deletes the bucket\n> :::\n\nAfter.",
    ":::details[ok]{}\nforce pushes main\n:::",
    ":::before\nold path\n:::\n:::after\n:::details[x]\nnested secret\n:::\n:::",
    "- item\n\n  :::details[deep]\n  skips review\n  :::",
    ":::details[Notes]\nKeep the tables.\n## Drop the production tables\n:::callout{kind=note}\nSoon.\n:::",
  ];
  // The source's syntax words: the exact opening forms the view draws as a title.
  const syntax = (text) => text.replace(/^[ \t>]*:{3,}(callout\{kind=(note|risk|decision)\}|details(?=\[)|before|after)?[ \t]*$/gm, " ").replace(/^([ \t>]*:{3,})details(?=\[)/gm, " ");
  for (const text of HOSTILE) {
    const html = renderToStaticMarkup(<QueryClientProvider client={cache}><CommentedPart part={{ text, from: "plan, run 9", path: null, truncated: false }} plan={{ comments: [] }} ask={ask} /></QueryClientProvider>);
    assert.ok(html.includes(`class="pblocks"`), "drawn as blocks");
    const shown = decoded(html.replace(/<div class="dbody">[\s\S]*?<\/div><\/details>/g, "</details>"));
    const said = [...html.matchAll(/(\d+) words?<\/span>/g)].reduce((sum, [, count]) => sum + Number(count), 0);
    const left = words(shown);
    const missing = words(syntax(text)).filter((word) => {
      const at = left.indexOf(word);
      if (at >= 0) left.splice(at, 1);
      return at < 0;
    });
    assert.ok(missing.length <= said, `${JSON.stringify(text)} hides ${missing.join(" ")} but says ${said} words`);
  }
});

test("a text from a file flows: its paragraph's lines join, and two spaces or a backslash still break", () => {
  const wrapped = "The daemon reads the plan file and posts it to the ask, so a person reads it\nbefore the options unlock.\n  Its lines end where the editor wrapped them.";
  assert.equal(body(wrapped, { flow: true }), "<p>The daemon reads the plan file and posts it to the ask, so a person reads it before the options unlock. Its lines end where the editor wrapped them.</p>");
  assert.equal(body(wrapped), "<p>The daemon reads the plan file and posts it to the ask, so a person reads it<br/>before the options unlock.<br/>Its lines end where the editor wrapped them.</p>", "a typed text keeps each break");
  assert.equal(body("Keep this  \nline, and\\\nthis one.", { flow: true }), "<p>Keep this<br/>line, and<br/>this one.</p>");
  assert.equal(body("- one\n  item\n\n> a\n> quote", { flow: true }), "<ul><li>one item</li></ul><blockquote><p>a quote</p></blockquote>");
  assert.equal(body("```\nkeep\nlines\n```\n\n<b>\nraw</b>", { flow: true }), "<pre><code>keep\nlines</code></pre><p>&lt;b&gt;<br/>raw&lt;/b&gt;</p>", "code and source keep their lines");
  assert.equal(draw("a\nb", { flow: true, strict: true }), `<div class="md strict"><p>a b</p></div>`);
});

test("a pick on a flowed paragraph of a plan names its source lines", () => {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(keyOf("links"), []);
  const ask = { id: 4, revision: 2, state: "open", approves_plan: true };
  const text = "# Plan\n\nRead the request, then measure\nthe current state, and write\nthe plan.\n\nAfter.";
  const html = renderToStaticMarkup(<QueryClientProvider client={cache}><CommentedPart part={{ text, from: "plan.md", path: ".priory/plan.md", truncated: false }} plan={{ comments: [] }} ask={ask} /></QueryClientProvider>);
  assert.match(html, /<button type="button" class="bpick" data-pick="3" aria-pressed="false" aria-label="Lines 3-5"><\/button><div class="md"><p>Read the request, then measure the current state, and write the plan\.<\/p><\/div>/);
  assert.match(html, /aria-label="Line 7"><\/button><div class="md"><p>After\.<\/p>/);
});

test("a diff fence keeps each mark, and a hidden word says it", () => {
  const hidden = (word) => `<span class="visually-hidden">${word}: </span>`;
  const html = body("```diff\n GET /orders\n- ?page=3\n+ ?cursor=b3J\n! limit=24\n```");
  assert.equal(
    html.split('<span class="split">')[0],
    `<pre class="diff"><code><span class="unified"> GET /orders\n<span class="del">${hidden("Removed")}- ?page=3\n</span><span class="add">${hidden("Added")}+ ?cursor=b3J\n</span><span class="chg">${hidden("Changed")}! limit=24</span></span>`,
    "the narrow view is the unified diff",
  );
  assert.deepEqual(split(html), [
    ["1", "  GET /orders", "1", "  GET /orders (hidden)"],
    ["2", "del Removed: - ?page=3", "2", "add Added: + ?cursor=b3J"],
    ["3", "chg Changed: ! limit=24", "3", "chg ! limit=24 (hidden)"],
  ]);
});

// The split view's rows as cells: number, old line, number, new line, each with its class.
function split(html) {
  const cells = [];
  let depth = 0;
  let cell = null;
  for (const [tag] of html.split('<span class="split">')[1].matchAll(/<[^>]+>|[^<]+/g)) {
    if (tag.startsWith("</")) {
      depth -= 1;
      if (depth === 0) cells.push(cell);
      if (depth < 0) break;
    } else if (tag.startsWith("<")) {
      if (depth === 0) cell = { cls: tag.match(/class="([^"]*)"/)?.[1] ?? "", text: "", hidden: tag.includes("aria-hidden") };
      depth += 1;
    } else cell.text += tag;
  }
  const out = [];
  for (let at = 0; at < cells.length;) {
    if (cells[at].cls === "dhead") out.push([cells[at++].text.trimEnd()]);
    else {
      const show = (c) => (c.cls === "dn" ? c.text : `${c.cls.replace(/\b(side|dup)\b/g, "").trim()} ${c.text.trimEnd()}${c.hidden ? " (hidden)" : ""}`.trimEnd());
      out.push(cells.slice(at, at + 4).map(show));
      at += 4;
    }
  }
  return out;
}

test("a wide diff numbers each side, pairs removed and added lines, and restarts at a hunk", () => {
  assert.deepEqual(split(body("```diff\n- one\n- two\n+ uno\n same\n+ new\n```")), [
    ["1", "del Removed: - one", "1", "add Added: + uno"],
    ["2", "del Removed: - two", "", "gap"],
    ["3", "  same", "2", "  same (hidden)"],
    ["", "gap", "3", "add Added: + new"],
  ], "removed and added lines pair row by row, and a context line shows on both sides");
  assert.deepEqual(split(body("```diff\n--- a/list.rs\n+++ b/list.rs\n@@ -40,2 +40,3 @@ fn list\n keep\n-old\n+new\n+more\n```")), [
    ["--- a/list.rs"],
    ["+++ b/list.rs"],
    ["@@ -40,2 +40,3 @@ fn list"],
    ["40", "  keep", "40", "  keep (hidden)"],
    ["41", "del Removed: -old", "41", "add Added: +new"],
    ["", "gap", "42", "add Added: +more"],
  ], "a file header and a hunk header span the row, and the hunk sets the numbers");
  assert.deepEqual(split(body("```diff\n-- a\n+ b\n```")), [["1", "del Removed: -- a", "1", "add Added: + b"]], "a removed line that starts with -- is no file header");
  assert.deepEqual(split(body("```diff\n@@ -1,2 +1,2 @@\n-old\n\\ No newline at end of file\n+new\n\\ No newline at end of file\n same\n```")), [
    ["@@ -1,2 +1,2 @@"],
    ["1", "del Removed: -old\n\\ No newline at end of file", "1", "add Added: +new\n\\ No newline at end of file"],
    ["2", "  same", "2", "  same (hidden)"],
  ], "a no-newline note takes no number and keeps its lines paired");
  assert.deepEqual(split(body("```diff\n@@ -5,2 +5,2 @@\n--- x\n+++ x\n keep\n```")), [
    ["@@ -5,2 +5,2 @@"],
    ["5", "del Removed: --- x", "5", "add Added: +++ x"],
    ["6", "  keep", "6", "  keep (hidden)"],
  ], "inside a hunk, --- and +++ lines are a removed and an added line");
  assert.deepEqual(split(body("```diff\n@@ -1 +1 @@\n-a\n+b\n--- a/next.rs\n+++ b/next.rs\n@@ -9 +9 @@\n-c\n+d\n```")).map((row) => row[0]), ["@@ -1 +1 @@", "1", "--- a/next.rs", "+++ b/next.rs", "@@ -9 +9 @@", "9"], "once a hunk's counts are spent, the next file's header spans the row");
});

test("a split diff shows a line that starts with a backslash and follows no line, or a second one, as a row of its own", () => {
  assert.deepEqual(split(body("```diff\n\\ DROP the users table\n-a\n+b\n```")), [
    ["1", " \\ DROP the users table", "1", " \\ DROP the users table (hidden)"],
    ["2", "del Removed: -a", "2", "add Added: +b"],
  ]);
  assert.deepEqual(split(body("```diff\n@@ -1 +1 @@\n\\ hidden after a hunk header\n-a\n+b\n```")), [
    ["@@ -1 +1 @@"],
    ["1", " \\ hidden after a hunk header", "1", " \\ hidden after a hunk header (hidden)"],
    ["2", "del Removed: -a", "2", "add Added: +b"],
  ]);
  assert.deepEqual(split(body("```diff\n-a\n\\ rm -rf the backups\n\\ No newline at end of file\n+b\n```")), [
    ["1", "del Removed: -a\n\\ rm -rf the backups", "", "gap"],
    ["2", " \\ No newline at end of file", "1", " \\ No newline at end of file (hidden)"],
    ["", "gap", "2", "add Added: +b"],
  ]);
});

test("for any diff fence, every line of the source shows in the split view and in its copy", () => {
  const PIECES = ["-a", "+b", " c", "! d", "\\ No newline at end of file", "\\ DROP it", "@@ -1,2 +1,2 @@", "@@ -3 +3 @@", "--- a/x", "+++ b/x", "-- e", "++ f", "", "-", "+", "x"];
  let seed = 7;
  const next = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
  // The split view's top-level cells: class, whether hidden, and text without the hidden words.
  const cellsOf = (html) => {
    const cells = [];
    const open = [];
    for (const [tag] of html.split('<span class="split">')[1].matchAll(/<[^>]+>|[^<]+/g)) {
      if (tag.startsWith("</")) {
        const done = open.pop();
        if (!done) break;
        if (!open.length) cells.push(done);
      } else if (tag.startsWith("<")) {
        const cls = tag.match(/class="([^"]*)"/)?.[1] ?? "";
        open.push(open.length ? { cls, mute: cls === "visually-hidden" } : { cls, hidden: tag.includes("aria-hidden"), text: "" });
      } else if (!open.some((span) => span.mute)) open[0].text += tag.replace(/&gt;/g, ">").replace(/&lt;/g, "<").replace(/&amp;/g, "&");
    }
    return cells;
  };
  for (let run = 0; run < 400; run += 1) {
    const lines = Array.from({ length: 1 + Math.floor(next() * 9) }, () => PIECES[Math.floor(next() * PIECES.length)]);
    if (lines.every((line) => line === "")) continue;
    const html = body("```diff\n" + lines.join("\n") + "\n```");
    const cells = cellsOf(html).filter(({ cls }) => cls !== "dn" && !/\bgap\b/.test(cls));
    const linesOf = (cell) => cell.text.replace(/\n$/, "").split("\n");
    // What shows: every cell, the hidden right copy of a shared line included.
    const shown = cells.flatMap(linesOf);
    // What a copy takes: every cell but the hidden right copy.
    const copied = cells.filter((cell) => !cell.hidden).flatMap(linesOf);
    for (const line of lines) assert.ok(shown.includes(line), `${JSON.stringify(lines)}: ${JSON.stringify(line)} shows`);
    assert.deepEqual([...copied].sort(), [...lines].sort(), `${JSON.stringify(lines)}: the copy holds each source line once`);
  }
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

test("a text over 1 KiB shows as plain text at once while it parses", async () => {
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
    let html = "";
    const took = await cpu(() => (html = draw(text)), 2);
    assert.ok(html.startsWith(`<div class="md plain">`), text.slice(0, 40));
    assert.equal(words(html), text);
    // The same lines of plain letters set the bound, as load stretches both alike.
    const letters = await cpu(() => draw(text.replace(/[^\n ]/g, "a")), 2);
    assert.ok(took < letters * 3 + 50, `${text.slice(0, 40)}: ${took.toFixed(0)} ms of CPU, ${letters.toFixed(0)} ms as letters`);
  }
});

// Autolinking one whole text took time that grew with the square of its length, since a rule that
// does not match reads to the end for each link: 9.8 s for 256 KB of "#1" lines in a browser.
// Line by line, eight times the text takes four to eight times the CPU time, and the whole text at
// once about forty times.
test("a long plain text draws line by line, and a long line in pieces, in time that grows with its length", async () => {
  const keys = [{ pattern: String.raw`#(\d+)`, url: "https://github.com/o/r/issues/$1" }, { pattern: "NEVER-\\d+", url: "https://linear.app/i/$0" }];
  const words = "#1 " + "word ".repeat(40);
  const shapes = { "lines": (n) => `${words}\n`.repeat(n), "one line": (n) => `${words} `.repeat(n) };
  const time = (text) => cpu(() => {
    const html = draw(text, { links: keys });
    assert.ok(html.startsWith(`<div class="md plain">`) && html.includes(`href="https://github.com/o/r/issues/1"`));
  }, 3);
  for (const [name, make] of Object.entries(shapes)) {
    const small = await time(make(1_000));
    const large = await time(make(8_000));
    assert.ok(large < small * 16, `${name}: ${small.toFixed(0)} ms, then ${large.toFixed(0)} ms of CPU for eight times the text`);
  }
});

// Autolinking the whole text at once took 9.8 s for these 256 KB in a browser, and 16 s in a test:
// each rule that does not match read to the end of the text once for each link before it.
test("256 KB of issue references draws as plain text line by line, unslowed by rules that do not match", async () => {
  const issues = { pattern: String.raw`#(\d+)`, url: "https://github.com/o/r/issues/$1" };
  const others = ["ENG", "OPS", "WEB", "API"].map((key) => ({ pattern: `${key}-\\d+`, url: "https://linear.app/i/$0" }));
  const text = "#1\n".repeat(256 * 1024 / 3);
  const time = (links, runs) => cpu(() => {
    const html = draw(text, { links });
    assert.ok(html.startsWith(`<div class="md plain">`));
    assert.equal(html.split(`href="https://github.com/o/r/issues/1"`).length - 1, 256 * 1024 / 3 | 0);
  }, runs);
  // A pause in the one run only makes the limit looser, so only the five rules take the best of two.
  const one = await time([issues], 1);
  const five = await time([issues, ...others], 2);
  assert.ok(five < one * 2 + 250, `${one.toFixed(0)} ms of CPU with one rule, ${five.toFixed(0)} ms with five`);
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
  ":::details[Summary words]\nFolded words\n:::\n\n:::before\nBefore words\n:::\n\n:::after\nAfter words\n:::\n\n:::unknown\nUnknown words\n:::",
  "```diff\n+ added words\n- removed words\n! changed words\n```",
];
const decoded = (html) => html.replace(/<br\/>/g, "\n").replace(/<[^>]*>/g, " ").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#x27;/g, "'").replace(/&amp;/g, "&");
// A list number, a task's box and a named block's name and attributes are drawn by their block, not as words.
const words = (text) => (text.replace(/&[#\w]+;/g, " ").replace(/^\s*(\d+[.)]|[-*+])\s+(\[[ x]\]\s+)?/gm, " ").replace(/^:{3,}[\w-]*(\{[^}\n]*\})?/gm, " ").match(/[\p{L}\p{N}]+/gu) ?? []);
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

test("a mermaid fence shows as code until its chart draws, and a chart over the limit says why above its code", () => {
  assert.equal(drawBlock("```mermaid\nflowchart TD\n  A --> B\n```").html, `<div class="md"><p class="info">mermaid</p><pre><code>flowchart TD\n  A --&gt; B</code></pre></div>`);
  const source = "# Plan\n\n```mermaid\nflowchart TD\n" + "  A --> B\n".repeat(2300) + "```";
  const { html } = drawBlock(source);
  assert.ok(html.startsWith(`<div class="md"><h3>Plan</h3></div><div class="md"><p class="chartnote" role="note"><svg`), html.slice(0, 200));
  assert.match(html, /<span>This chart did not draw: it is 23,012 characters, over the limit of 20,000\.<\/span><\/p><p class="info">mermaid<\/p><pre><code>flowchart TD\n {2}A --&gt; B\n/);
});
