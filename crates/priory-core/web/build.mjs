// Bundles main.jsx, with the React pages, the view models and the packages, into dist/app.js, and
// md-worker.js into dist/md-worker.js and chart.js into dist/chart.js, with the hash of its bytes in
// dist/chart.hash. It bundles the diff library's view, worker and languages into dist/diff/, with
// the hash of their bytes in dist/diff.hash, and writes the license texts of their
// packages and of the fonts in design/fonts into dist/LICENSES.txt, the files serve.rs embeds. With
// --check, builds into memory and fails when a file differs, a bundle is too big or a package or a
// font has no license file.
import { build } from "esbuild";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { brotliCompressSync, constants } from "node:zlib";
import { createRequire } from "node:module";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { LANGUAGES } from "./diffs.js";
import { fontsOf, licensesOf } from "./licenses.mjs";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
// The bundle once the port ended, 590,978 bytes, plus 10%, then 5 KB for the task page's story sections,
// then 1 KB for motion, then 1 KB for rows that stay folded until a read drops them, then 8 KB for the
// abbot page, its rail items and their avatars, then 6 KB for reordering the abbots, then 4 KB for the
// abbot's message box and live exchange, then 4 KB for the abbot's spend meter, workers and wakes,
// then 4 KB for other runners' reports, then 3 KB for link cards, then 117 KB for the abbot rail's drag
// on @dnd-kit/react (docs/design/shadcn-web-view.md, slice 0), then 2 KB for the Desk's planned holds,
// then 110 KB for the markdown parser (docs/design/agent-markdown.md, slice 1), then 40 KB for its
// slices 2 to 6, then 12 KB for the runbook's step panel, step form, notes and Close
// (docs/design/standalone-runbooks.md, slice 5), then 2 KB for its returned forms that wait and the
// note kept over a reload, then 4 KB for its keys and key hint bar (slice 6), then 1 KB for the
// Tasks table's whole keys and steps, then 1 KB for the copied step the runbook edits keep and an
// Add that waits for a cold Desk read, then 3 KB for the task thread's review fixes
// (docs/design/whose-turn.md, slice 6): the dock's named ask, links that open at their entry,
// Undo's focus and server clock, withdrawn asks and the open ask's facts, then 1 KB for the second
// review's: focus that stays with a person who types, a deadline taken as the read arrives and no
// held answer in the saved copy, new options that ignore a late tap, and folds that keep drawn rows,
// then 11 KB for History (slice 10): its page and feed, and the Mark and Turn parts it is the first
// page to draw, then 1 KB for the Desk's person-behind-the-look, the hidden failures line and the
// Unrouted window's foot line, less 8 KB for the one task row and run row of every list (slice 7),
// then 18 KB for the factory menu and the search over every page (slice 11): the search's model and
// dialog, the menu's sheet and rows past what More held, its Autopilot row, the old page names the
// search finds, and its view: an Enter that waits for the newest reply and a selection that keeps
// its row, then 11 KB for Abbots as a place (slice 12): its list of whose turn it is, the page's
// conversation, drawn as the task's thread with its dock, beside its work, journal and watches,
// the order the list and the rail share, and the dock that folds above a phone's keyboard, then
// 3 KB for the task page's Rebase and resolve conflicts: its line, its button beside a
// conflicting pull request and in the dock, Say kept for a done task with an open pull request, and
// Say's rows where the browser has no field-sizing, and the thread's end kept above a growing dock,
// then 2 KB for Work (slice 9), which replaces Tasks, Queue, Runs and Terminal: a drag across bands
// that React draws, the queue's held head, Give for this machine, the Move menu's fresh revision,
// the moves it announces, and the width that picks the board, then 6 KB for the Desk as a deck
// (slice 8): a stopped task's last lines and what its act does, a comment's own acts, the command an
// answer runs, the deck's keys, one count of the turns, a written answer kept in view, one strip
// per held answer, the line for an answer that did not go, More as a popover, and Snoozed's work
// put off with Bring back, then 1 KB between the guard that counts new options' first 600 ms from
// the frame that draws them and from the finger, not the handler, and the faults the docs' pictures
// showed: a deck in the order its list shows, and a tab strip that keeps its picked tab whole in
// view, then 3 KB for the whole ask on the Desk's card: the ask page's sections and every option in
// its dock, the plan's place while it loads with Retry, Source lines on the plan's heading, and Page
// Down and Space in the card, then 4 KB for the review page (docs/design/review-page.md): its route,
// the load of its own code and its links; the page and the diff library load on their own. 1016
// KiB is the merged bundle's size, rounded up.
const BUDGET = 1016 * 1024;

// The worker that parses long agent markdown: the parser, md.js and the table of named entities.
const WORKER_BUDGET = 136 * 1024;

// Mermaid, which the page imports only when it shows a chart (docs/design/agent-markdown.md, slice 5).
const CHART_BUDGET = 800 * 1024;

// The review page's diff library, its worker and one grammar a language, which the page imports
// only when it shows a diff (docs/design/review-page.md).
const DIFF_BUDGET = 640 * 1024;
const DIFF_WORKER_BUDGET = 288 * 1024;
const LANGUAGE_BUDGET = 300 * 1024;
// The review page's own code, which app.js loads from the same folder when a review opens.
const PAGE_BUDGET = 64 * 1024;

const bundleOf = async (entry, format, conditions = [], define = {}, more = {}) => await build({
  entryPoints: [entry.startsWith("/") ? entry : here(entry)],
  conditions,
  jsx: "automatic",
  define: { "process.env.NODE_ENV": '"production"', ...define },
  bundle: true,
  format,
  minify: true,
  legalComments: "eof",
  charset: "utf8",
  target: "es2022",
  write: false,
  logLevel: "warning",
  metafile: true,
  ...more,
});

// The library imports the packages its other highlighter, themes and WebAssembly need; these point
// them at a stub, and shiki/core at one that gives each token a class, which the policy allows.
const shiki = createRequire(createRequire(fileURLToPath(import.meta.resolve("@pierre/diffs"))).resolve("shiki"));
const none = here("./diff/none.js");
const TOKENS = ["keyword", "constant", "string", "string-expression", "comment", "function", "parameter", "punctuation", "link", "inserted", "deleted", "changed"];
const diffOptions = (worker) => [[], {
  // Each token's colour, lines tinted with the theme's own colours unmixed, and the words a screen reader hears before a line, which no eye sees.
  TOKEN_CSS: JSON.stringify(TOKENS.map((token) => `.t-${token}{color:var(--diffs-token-${token})}`).join("") + ".t-comment{font-style:italic}[data-background] :is([data-line],[data-no-newline],[data-column-number],[data-gutter-buffer]){--mix-light:0%;--mix-dark:0%}.said{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%);white-space:nowrap;user-select:none}"),
  __DIFFS_WORKER__: String(worker),
}, {
  alias: {
    "@shikijs/core": shiki.resolve("@shikijs/core"),
    "shiki/core": here("./diff/shiki-classes.js"),
    "shiki/langs": none, "shiki/wasm": none, "shiki/engine/oniguruma": none, "@pierre/theming/themes": none,
    "@pierre/highlights": none, "@pierre/highlights/themes": none, "@pierre/highlights/themes/loader": none, "@pierre/patches": none,
  },
}];
// The review page's own code builds into page.js beside the library, and only a review loads it. An
// import of a module app.js also holds reads app.js's own copy from globalThis.__prioryShared,
// which app.js fills below: React, the router, the query client and the place stay one.
const PAGE_ONLY = new Set(["pages/Review.jsx", "components/FileTree.jsx", "components/DiffFile.jsx", "components/Description.jsx", "filetree.js", "reviewed.js", "diffs.js", "hooks/useReview.js", "reads/review.js", "reading.js"].map((path) => here(`./${path}`)));
const shared = new Map();
// The names the page's files import from each module, so app.js keeps only those. A namespace or
// default import, or the JSX runtime, keeps them all.
const used = new Map();
for (const file of PAGE_ONLY) {
  for (const [, names, specifier] of readFileSync(file, "utf8").matchAll(/^import\s+(.+?)\s+from\s+"([^"]+)";/gms)) {
    const key = specifier.startsWith(".") ? relative(here("."), resolve(dirname(file), specifier)) : specifier;
    if (!used.has(key)) used.set(key, new Set());
    const braces = /^\{([^}]*)\}$/.exec(names.trim());
    if (braces) for (const part of braces[1].split(",")) used.get(key).add(part.trim().split(/\s+as\s+/)[0]);
    else used.get(key).add("*");
  }
}
const exportsOf = async (path, specifier) => {
  if (path.includes("/node_modules/")) return Object.keys(await import(specifier));
  const read = await build({ entryPoints: [path], bundle: false, write: false, metafile: true, format: "esm", jsx: "automatic", logLevel: "silent" });
  return Object.values(read.metafile.outputs)[0].exports;
};
const sharing = {
  name: "shared",
  setup(page) {
    page.onResolve({ filter: /.*/ }, async (args) => {
      if (args.pluginData === "inner" || !PAGE_ONLY.has(args.importer)) return undefined;
      const found = await page.resolve(args.path, { resolveDir: args.resolveDir, kind: args.kind, pluginData: "inner" });
      if (found.errors.length || PAGE_ONLY.has(found.path)) return undefined;
      const outside = found.path.includes("/node_modules/");
      const key = outside ? args.path : relative(here("."), found.path);
      if (!shared.has(key)) shared.set(key, { from: outside ? args.path : found.path, names: await exportsOf(found.path, args.path), used: used.get(key) ?? new Set(["*"]) });
      return { path: key, namespace: "shared" };
    });
    page.onLoad({ filter: /.*/, namespace: "shared" }, ({ path }) => {
      const { names: all, used } = shared.get(path);
      const names = used.has("*") ? all : all.filter((name) => used.has(name));
      const named = names.filter((name) => name !== "default" && /^[A-Za-z_$][\w$]*$/.test(name));
      const fallback = names.includes("default") ? "export default held.default;" : "";
      return { contents: `const held = globalThis.__prioryShared[${JSON.stringify(path)}];\nexport const { ${named.join(", ")} } = held;\n${fallback}`, loader: "js" };
    });
  },
};
const page = await bundleOf("./pages/Review.jsx", "esm", [], {}, { plugins: [sharing] });
const diffBuilds = [
  { name: "page.js", result: page, budget: PAGE_BUDGET },
  { name: "view.js", result: await bundleOf("./diff/view.js", "esm", ...diffOptions(false)), budget: DIFF_BUDGET },
  { name: "worker.js", result: await bundleOf("./diff/worker.js", "iife", ...diffOptions(true)), budget: DIFF_WORKER_BUDGET },
  ...await Promise.all(LANGUAGES.map(async (lang) => ({ name: `${lang}.js`, result: await bundleOf(shiki.resolve(`@shikijs/langs/${lang}`), "esm"), budget: LANGUAGE_BUDGET }))),
];
// The page imports /diff.<hash>/view.js, so a page of one release never draws with another's files.
const diffHash = createHash("sha256");
for (const { name, result } of diffBuilds) diffHash.update(name).update(result.outputFiles[0].contents);
const DIFF_HASH = diffHash.digest("hex").slice(0, 12);

const chart = await bundleOf("./chart.js", "esm");
// The page imports /chart.<hash>.js, so a page of one release never draws with another's chart.js.
const chartHash = createHash("sha256").update(chart.outputFiles[0].contents).digest("hex").slice(0, 12);
// app.js: main.jsx, and the modules page.js shares, each under its key.
const kept = [...shared.values()].map(({ names, used }) => (used.has("*") ? null : names.filter((name) => used.has(name))));
const registry = [
  ...[...shared.values()].map(({ from }, at) => (kept[at] ? `import { ${kept[at].map((name) => `${name} as shared${at}_${name}`).join(", ")} } from ${JSON.stringify(from)};` : `import * as shared${at} from ${JSON.stringify(from)};`)),
  'import "./main.jsx";',
  `globalThis.__prioryShared = { ${[...shared.keys()].map((key, at) => `${JSON.stringify(key)}: ${kept[at] ? `{ ${kept[at].map((name) => `${name}: shared${at}_${name}`).join(", ")} }` : `shared${at}`}`).join(", ")} };`,
].join("\n");
const builds = [
  { name: "app.js", result: await bundleOf("./main.jsx", "esm", [], { CHART_HASH: JSON.stringify(chartHash), DIFF_HASH: JSON.stringify(DIFF_HASH) }, { entryPoints: undefined, stdin: { contents: registry, resolveDir: here("."), sourcefile: "app-entry.js", loader: "js" } }), budget: BUDGET },
  // A worker has no document, so its packages give their worker build.
  { name: "md-worker.js", result: await bundleOf("./md-worker.js", "iife", ["worker"]), budget: WORKER_BUDGET },
  { name: "chart.js", result: chart, budget: CHART_BUDGET },
  ...diffBuilds.map((built) => ({ ...built, name: `diff/${built.name}` })),
];
let licenses;
try {
  licenses = [licensesOf(builds.map(({ result }) => result.metafile), process.cwd()), fontsOf(here("../../../design/fonts"))].join("\n");
} catch (error) {
  console.error(`dist/LICENSES.txt: ${error.message}`);
  process.exit(1);
}
const outputs = [
  ...builds.map(({ name, result, budget }) => ({ name, bytes: result.outputFiles[0].contents, budget })),
  { name: "chart.hash", bytes: new TextEncoder().encode(chartHash), budget: Infinity },
  { name: "diff.hash", bytes: new TextEncoder().encode(DIFF_HASH), budget: Infinity },
  { name: "LICENSES.txt", bytes: new TextEncoder().encode(licenses), budget: Infinity },
];

// The budgets count raw bytes, which the phone parses. The server sends the bundles Brotli
// compressed, as build.rs of priory-core makes them: this size is close to what goes on the wire.
const size = (name, bytes) => (name.endsWith(".js") ? `, ${sent(bytes)} with Brotli` : "");
const sent = (bytes) =>
  brotliCompressSync(bytes, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: bytes.length } }).length;

for (const { name, bytes, budget } of outputs) {
  if (bytes.length > budget) {
    console.error(`dist/${name} is ${bytes.length} bytes, over the ${budget} byte budget.`);
    process.exit(1);
  }
}

for (const { name, bytes } of outputs) {
  const out = here(`./dist/${name}`);
  if (process.argv.includes("--check")) {
    let kept = null;
    try {
      kept = readFileSync(out);
    } catch {}
    if (!kept || !Buffer.from(bytes).equals(kept)) {
      console.error(`dist/${name} is stale: run corepack pnpm web:build and commit it.`);
      process.exit(1);
    }
    console.log(`dist/${name} is up to date, ${bytes.length} bytes${size(name, bytes)}.`);
  } else {
    mkdirSync(here("./dist/diff"), { recursive: true });
    writeFileSync(out, bytes);
    console.log(`wrote dist/${name}, ${bytes.length} bytes${size(name, bytes)}.`);
  }
}
