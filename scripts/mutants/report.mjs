// Writes the weekly mutation report as Markdown from every shard's mutants.out folder.
//   node scripts/mutants/report.mjs SHARDS_DIR [PREVIOUS_JSON] [OUT_JSON]
// SHARDS_DIR holds one folder per shard. PREVIOUS_JSON is the last run's survivor list, and
// OUT_JSON receives this run's, for the next run to compare with.
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const OUTCOMES = ["caught", "missed", "timeout", "unviable"];

// A line of cargo-mutants' missed.txt: "path/to/file.rs:35:5: replace waiting -> T with Ok(None)".
export function parse(line) {
  const match = /^(.+?\.rs):(\d+):(\d+): (.+)$/.exec(line.trim());
  return match ? { file: match[1], line: Number(match[2]), change: match[4] } : null;
}

// The line moves with every edit above it, so a mutant is the same one when its file and change are.
export const key = (mutant) => `${mutant.file}: ${mutant.change}`;

function outFolders(dir) {
  if (!existsSync(dir)) return [];
  if (existsSync(join(dir, "missed.txt"))) return [dir];
  return readdirSync(dir)
    .map((name) => join(dir, name))
    .filter((path) => statSync(path).isDirectory())
    .flatMap(outFolders);
}

export function collect(dir) {
  const counts = Object.fromEntries(OUTCOMES.map((o) => [o, 0]));
  const survivors = [];
  const tested = new Set();
  for (const folder of outFolders(dir)) {
    for (const outcome of OUTCOMES) {
      const path = join(folder, `${outcome}.txt`);
      if (!existsSync(path)) continue;
      const mutants = readFileSync(path, "utf8").split("\n").map(parse).filter(Boolean);
      counts[outcome] += mutants.length;
      for (const mutant of mutants) tested.add(key(mutant));
      if (outcome === "missed") survivors.push(...mutants);
    }
  }
  survivors.sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line);
  return { counts, survivors, tested };
}

// The last run's survivors that this run did not test, as when a shard timed out: still survivors.
export function untested({ survivors, tested }, previous) {
  const now = new Set(survivors.map(key));
  return (previous ?? []).filter((m) => !now.has(key(m)) && !tested.has(key(m)));
}

const cell = (text) => text.replaceAll("|", "\\|").replaceAll("`", "'");

function table(mutants) {
  const rows = mutants.map((m) => `| ${cell(m.file)} | ${m.line} | \`${cell(m.change)}\` |`);
  return ["| File | Line | Change |", "| --- | --- | --- |", ...rows].join("\n");
}

export function render({ counts, survivors, tested }, previous) {
  const total = OUTCOMES.reduce((sum, o) => sum + counts[o], 0);
  const lines = [
    "## Mutation testing",
    "",
    `${total} mutants: ${counts.caught} caught, ${counts.missed} survived, ` +
      `${counts.timeout} timed out, ${counts.unviable} did not build.`,
  ];
  if (!previous) {
    lines.push("", "No earlier report to compare with, so every survivor counts as new.");
  }
  const before = new Set((previous ?? []).map(key));
  const fresh = survivors.filter((m) => !before.has(key(m)));
  const kept = survivors.filter((m) => before.has(key(m)));
  const now = new Set(survivors.map(key));
  const missing = untested({ survivors, tested }, previous).length;
  const gone = (previous ?? []).filter((m) => !now.has(key(m))).length - missing;
  if (previous) lines.push("", `Gone since the last run: ${gone}. Not tested in this run: ${missing}.`);
  lines.push("", `### New survivors (${fresh.length})`, "");
  lines.push(fresh.length ? table(fresh) : "None.");
  if (kept.length) lines.push("", `### Survivors of the last run too (${kept.length})`, "", table(kept));
  return `${lines.join("\n")}\n`;
}

function main([dir, previousPath, outPath]) {
  if (!dir) {
    console.error("usage: report.mjs SHARDS_DIR [PREVIOUS_JSON] [OUT_JSON]");
    return 64;
  }
  const run = collect(dir);
  const previous =
    previousPath && existsSync(previousPath) ? JSON.parse(readFileSync(previousPath, "utf8")) : null;
  process.stdout.write(render(run, previous));
  const kept = [...run.survivors, ...untested(run, previous)];
  if (outPath) writeFileSync(outPath, `${JSON.stringify(kept, null, 2)}\n`);
  return 0;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) process.exit(main(process.argv.slice(2)));
