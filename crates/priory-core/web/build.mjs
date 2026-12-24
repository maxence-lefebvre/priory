// Bundles main.jsx, with the React pages, the view models and the packages, into dist/app.js, and
// md-worker.js into dist/md-worker.js and chart.js into dist/chart.js, the files serve.rs embeds. With --check, builds into memory
// and fails when a file differs or a bundle is too big.
import { build } from "esbuild";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
// The bundle once the port ended, 590,978 bytes, plus 10%, then 5 KB for the task page's story sections,
// then 1 KB for motion, then 1 KB for rows that stay folded until a read drops them, then 8 KB for the
// abbot page, its rail items and their avatars, then 6 KB for reordering the abbots, then 4 KB for the
// abbot's message box and live exchange, then 4 KB for the abbot's spend meter, workers and wakes,
// then 4 KB for other runners' reports, then 3 KB for link cards, then 117 KB for the abbot rail's drag
// on @dnd-kit/react (docs/design/shadcn-web-view.md, slice 0), then 2 KB for the Desk's planned holds,
// then 110 KB for the markdown parser (docs/design/agent-markdown.md, slice 1), then 40 KB for its
// slices 2 to 6, then 8 KB for the runbook's step panel, step form, notes and Close
// (docs/design/standalone-runbooks.md, slice 5).
const BUDGET = 948 * 1024;

// The worker that parses long agent markdown: the parser, md.js and the table of named entities.
const WORKER_BUDGET = 136 * 1024;

// Mermaid, which the page imports only when it shows a chart (docs/design/agent-markdown.md, slice 5).
const CHART_BUDGET = 800 * 1024;

const bundleOf = async (entry, format, conditions = []) => (await build({
  entryPoints: [here(entry)],
  conditions,
  jsx: "automatic",
  define: { "process.env.NODE_ENV": '"production"' },
  bundle: true,
  format,
  minify: true,
  legalComments: "eof",
  charset: "utf8",
  target: "es2022",
  write: false,
  logLevel: "warning",
})).outputFiles[0].contents;

const outputs = [
  { name: "app.js", bytes: await bundleOf("./main.jsx", "esm"), budget: BUDGET },
  // A worker has no document, so its packages give their worker build.
  { name: "md-worker.js", bytes: await bundleOf("./md-worker.js", "iife", ["worker"]), budget: WORKER_BUDGET },
  { name: "chart.js", bytes: await bundleOf("./chart.js", "esm"), budget: CHART_BUDGET },
];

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
    console.log(`dist/${name} is up to date, ${bytes.length} bytes.`);
  } else {
    mkdirSync(here("./dist"), { recursive: true });
    writeFileSync(out, bytes);
    console.log(`wrote dist/${name}, ${bytes.length} bytes.`);
  }
}
