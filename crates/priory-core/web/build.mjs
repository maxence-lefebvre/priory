// Bundles main.jsx, with the React pages, the view models and the packages, into dist/app.js, and
// md-worker.js into dist/md-worker.js and chart.js into dist/chart.js, with the hash of its bytes in
// dist/chart.hash. It bundles the diff library's view, worker and languages into dist/diff/, with
// the hash of their bytes in dist/diff.hash, and writes the license texts of their
// packages and of the fonts in design/fonts into dist/LICENSES.txt, the files serve.rs embeds. With
// --check, builds into memory and fails when a file differs or a package or a font has no license file.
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
  // Each token's colour, lines tinted with the theme's own colours unmixed, the words a screen reader hears before a line, which no eye sees, picked lines in the person's gold, and room for the + left of each line number, so it hides none.
  TOKEN_CSS: JSON.stringify(TOKENS.map((token) => `.t-${token}{color:var(--diffs-token-${token})}`).join("") + ".t-comment{font-style:italic}[data-background] :is([data-line],[data-no-newline],[data-column-number],[data-gutter-buffer]){--mix-light:0%;--mix-dark:0%}.said{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%);white-space:nowrap;user-select:none}:is([data-line],[data-column-number],[data-gutter-buffer],[data-no-newline])[data-selected-line]{--mix-selection-light:0%;--mix-selection-dark:0%}[data-column-number]{padding-left:30px}[data-gutter-utility-slot]{right:unset;left:2px;justify-content:flex-start}"),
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
const PAGE_ONLY = new Set(["pages/Review.jsx", "components/ReviewHead.jsx", "components/FileTree.jsx", "components/DiffFile.jsx", "components/Description.jsx", "filetree.js", "reviewed.js", "diffs.js", "hooks/useReview.js", "reads/review.js", "reading.js", "reviewdrafts.js", "components/ReviewEnd.jsx", "components/ReviewNotes.jsx", "components/ReviewPanel.jsx", "components/Shots.jsx", "components/Guide.jsx", "components/Quiz.jsx", "guide.js", "steps.js", "hooks/useWalk.js", "reads/guide.js"].map((path) => here(`./${path}`)));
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
  { name: "page.js", result: page },
  { name: "view.js", result: await bundleOf("./diff/view.js", "esm", ...diffOptions(false)) },
  { name: "worker.js", result: await bundleOf("./diff/worker.js", "iife", ...diffOptions(true)) },
  ...await Promise.all(LANGUAGES.map(async (lang) => ({ name: `${lang}.js`, result: await bundleOf(shiki.resolve(`@shikijs/langs/${lang}`), "esm") }))),
];
// The page imports /diff.<hash>/view.js, so a page of one release never draws with another's files.
const diffHash = createHash("sha256");
for (const { name, result } of diffBuilds) diffHash.update(name).update(result.outputFiles[0].contents);
const DIFF_HASH = diffHash.digest("hex").slice(0, 12);

const chart = await bundleOf("./chart.js", "esm");
// The page imports /chart.<hash>.js, so a page of one release never draws with another's chart.js.
const chartHash = createHash("sha256").update(chart.outputFiles[0].contents).digest("hex").slice(0, 12);
// app.js: main.jsx, and the modules page.js shares, each under its key.
// The page's imports resolve in parallel, so they come in any order: sorted, app.js stays the same
// from one build to the next.
const sharedList = [...shared].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
const kept = sharedList.map(([, { names, used }]) => (used.has("*") ? null : names.filter((name) => used.has(name))));
const registry = [
  ...sharedList.map(([, { from }], at) => (kept[at] ? `import { ${kept[at].map((name) => `${name} as shared${at}_${name}`).join(", ")} } from ${JSON.stringify(from)};` : `import * as shared${at} from ${JSON.stringify(from)};`)),
  'import "./main.jsx";',
  `globalThis.__prioryShared = { ${sharedList.map(([key], at) => `${JSON.stringify(key)}: ${kept[at] ? `{ ${kept[at].map((name) => `${name}: shared${at}_${name}`).join(", ")} }` : `shared${at}`}`).join(", ")} };`,
].join("\n");
const builds = [
  { name: "app.js", result: await bundleOf("./main.jsx", "esm", [], { CHART_HASH: JSON.stringify(chartHash), DIFF_HASH: JSON.stringify(DIFF_HASH) }, { entryPoints: undefined, stdin: { contents: registry, resolveDir: here("."), sourcefile: "app-entry.js", loader: "js" } }) },
  // A worker has no document, so its packages give their worker build.
  { name: "md-worker.js", result: await bundleOf("./md-worker.js", "iife", ["worker"]) },
  { name: "chart.js", result: chart },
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
  ...builds.map(({ name, result }) => ({ name, bytes: result.outputFiles[0].contents })),
  { name: "chart.hash", bytes: new TextEncoder().encode(chartHash) },
  { name: "diff.hash", bytes: new TextEncoder().encode(DIFF_HASH) },
  { name: "LICENSES.txt", bytes: new TextEncoder().encode(licenses) },
];

// Each bundle's raw size, which the phone parses, and its Brotli size, close to what goes on the wire
// since build.rs of priory-core compresses it so: a jump shows in the build's output.
const size = (name, bytes) => (name.endsWith(".js") ? `, ${sent(bytes)} with Brotli` : "");
const sent = (bytes) =>
  brotliCompressSync(bytes, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: bytes.length } }).length;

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
