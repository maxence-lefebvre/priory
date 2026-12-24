// Bundles frame.jsx, with React and the web view's components it imports, into dist/frame.js, the
// file frame.html and command.html load. It is committed, so the folder loads unpacked with no build.
// It also writes the license texts of its packages and of the fonts in vendor/ into dist/LICENSES.txt.
// With --check, builds into memory and fails when either file differs, the bundle is too big or a
// package or a font has no license file.
import { build } from "esbuild";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { fontsOf, licensesOf } from "../../crates/priory-core/web/licenses.mjs";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
// The bundle once the port ended, 273,809 bytes, plus 10%.
const BUDGET = 295 * 1024;

const result = await build({
  entryPoints: [here("./frame.jsx")],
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
  metafile: true,
});
const bundle = result.outputFiles[0].contents;

if (bundle.length > BUDGET) {
  console.error(`dist/frame.js is ${bundle.length} bytes, over the ${BUDGET} byte budget.`);
  process.exit(1);
}

let licenses;
try {
  licenses = new TextEncoder().encode([licensesOf([result.metafile], process.cwd()), fontsOf(here("./vendor"))].join("\n"));
} catch (error) {
  console.error(`adapters/github/dist/LICENSES.txt: ${error.message}`);
  process.exit(1);
}

for (const [name, bytes] of [["frame.js", bundle], ["LICENSES.txt", licenses]]) {
  const out = here(`./dist/${name}`);
  if (process.argv.includes("--check")) {
    let kept = null;
    try {
      kept = readFileSync(out);
    } catch {}
    if (!kept || !Buffer.from(bytes).equals(kept)) {
      console.error(`adapters/github/dist/${name} is stale: run corepack pnpm github:build and commit it.`);
      process.exit(1);
    }
    console.log(`dist/${name} is up to date, ${bytes.length} bytes.`);
  } else {
    mkdirSync(here("./dist"), { recursive: true });
    writeFileSync(out, bytes);
    console.log(`wrote dist/${name}, ${bytes.length} bytes.`);
  }
}
