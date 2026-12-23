// Bundles main.jsx, with the React pages, the view models and the packages, into dist/app.js, the file serve.rs embeds.
// With --check, builds into memory and fails when dist/app.js differs or the bundle is too big.
import { build } from "esbuild";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const OUT = here("./dist/app.js");
// The bundle once the port ended, 590,978 bytes, plus 10%, then 5 KB for the task page's story sections,
// then 1 KB for motion, then 1 KB for rows that stay folded until a read drops them, then 8 KB for the
// abbot page, its rail items and their avatars, then 6 KB for reordering the abbots, then 4 KB for the
// abbot's message box and live exchange, then 4 KB for the abbot's spend meter, workers and wakes,
// then 4 KB for other runners' reports, then 3 KB for link cards, then 117 KB for the abbot rail's drag
// on @dnd-kit/react (docs/design/shadcn-web-view.md, slice 0), then 2 KB for the Desk's planned holds,
// then 110 KB for the markdown parser (docs/design/agent-markdown.md, slice 1).
const BUDGET = 900 * 1024;

const result = await build({
  entryPoints: [here("./main.jsx")],
  jsx: "automatic",
  define: { "process.env.NODE_ENV": '"production"' },
  bundle: true,
  format: "esm",
  minify: true,
  legalComments: "eof",
  charset: "utf8",
  target: "es2022",
  write: false,
  logLevel: "warning",
});
const bundle = result.outputFiles[0].contents;

if (bundle.length > BUDGET) {
  console.error(`dist/app.js is ${bundle.length} bytes, over the ${BUDGET} byte budget.`);
  process.exit(1);
}

if (process.argv.includes("--check")) {
  let kept = null;
  try {
    kept = readFileSync(OUT);
  } catch {}
  if (!kept || !Buffer.from(bundle).equals(kept)) {
    console.error("dist/app.js is stale: run corepack pnpm web:build and commit it.");
    process.exit(1);
  }
  console.log(`dist/app.js is up to date, ${bundle.length} bytes.`);
} else {
  mkdirSync(here("./dist"), { recursive: true });
  writeFileSync(OUT, bundle);
  console.log(`wrote dist/app.js, ${bundle.length} bytes.`);
}
