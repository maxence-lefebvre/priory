// Bundles main.jsx, with the React pages, the view models and the packages, into dist/app.js, and
// md-worker.js into dist/md-worker.js and chart.js into dist/chart.js, with the hash of its bytes in
// dist/chart.hash, and the license texts of their
// packages and of the fonts in design/fonts into dist/LICENSES.txt, the files serve.rs embeds. With
// --check, builds into memory and fails when a file differs or a package or a font has no license file.
import { build } from "esbuild";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { brotliCompressSync, constants } from "node:zlib";
import { fileURLToPath } from "node:url";
import { fontsOf, licensesOf } from "./licenses.mjs";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));

const bundleOf = async (entry, format, conditions = [], define = {}) => await build({
  entryPoints: [here(entry)],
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
});

const chart = await bundleOf("./chart.js", "esm");
// The page imports /chart.<hash>.js, so a page of one release never draws with another's chart.js.
const chartHash = createHash("sha256").update(chart.outputFiles[0].contents).digest("hex").slice(0, 12);
const builds = [
  { name: "app.js", result: await bundleOf("./main.jsx", "esm", [], { CHART_HASH: JSON.stringify(chartHash) }) },
  // A worker has no document, so its packages give their worker build.
  { name: "md-worker.js", result: await bundleOf("./md-worker.js", "iife", ["worker"]) },
  { name: "chart.js", result: chart },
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
    mkdirSync(here("./dist"), { recursive: true });
    writeFileSync(out, bytes);
    console.log(`wrote dist/${name}, ${bytes.length} bytes${size(name, bytes)}.`);
  }
}
