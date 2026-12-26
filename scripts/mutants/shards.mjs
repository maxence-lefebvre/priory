// Plans and runs the weekly mutation test of the code that decides, from groups.json.
//   node scripts/mutants/shards.mjs plan              prints the CI matrix, one entry per shard
//   node scripts/mutants/shards.mjs run GROUP K N OUT  tests shard K of N of GROUP into OUT
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const config = JSON.parse(readFileSync(new URL("groups.json", import.meta.url), "utf8"));

export function fileArgs(group, root = config.root) {
  return group.files.flatMap((file) => ["-f", `${root}/${file}`]);
}

// The nextest filter: each test binary's modules, or the whole binary, and the unit test modules.
export function filter(group) {
  const parts = Object.entries(group.tests).map(([binary, modules]) =>
    modules.length ? `(binary(${binary}) & test(/^(${modules.join("|")})::/))` : `binary(${binary})`,
  );
  if (group.lib?.length) parts.push(`(binary_id(priory-core) & test(/^(${group.lib.join("|")})::/))`);
  return parts.join(" | ");
}

export function runArgs(group, shard, shards, out) {
  const targets = group.lib?.length ? ["--lib"] : [];
  for (const binary of Object.keys(group.tests)) targets.push("--test", binary);
  return [
    "mutants", "--in-place", "--baseline", "skip",
    "--timeout", String(group.timeout), "--build-timeout", "900",
    "-p", "priory-core", ...fileArgs(group),
    "--shard", `${shard}/${shards}`, "--sharding", "slice",
    "--test-package", group.lib?.length ? "priory-core,priory" : "priory",
    "--test-tool", "nextest", "-o", out,
    // Most runtime tests wait on the daemon rather than the CPU, so 16 at a time end sooner.
    "--", "--test-threads", "16", ...targets, "-E", filter(group),
  ];
}

// One matrix entry per shard, so that each job tests at most per_shard mutants.
export function matrix(groups, counts) {
  return groups.flatMap((group) => {
    const shards = Math.ceil((counts[group.name] ?? 0) / group.per_shard);
    return Array.from({ length: shards }, (_, shard) => ({ group: group.name, shard, shards }));
  });
}

function count(group) {
  const out = execFileSync("cargo", ["mutants", "--list", "-p", "priory-core", ...fileArgs(group)], {
    encoding: "utf8",
  });
  return out.split("\n").filter(Boolean).length;
}

function main([command, ...rest]) {
  const named = (name) => {
    const group = config.groups.find((g) => g.name === name);
    if (!group) throw new Error(`no group ${name} in groups.json`);
    return group;
  };
  if (command === "plan") {
    const only = (process.env.MUTANTS_GROUPS ?? "").split(/[\s,]+/).filter(Boolean);
    const groups = only.length ? only.map(named) : config.groups;
    const counts = Object.fromEntries(groups.map((g) => [g.name, count(g)]));
    for (const g of groups) console.error(`${g.name}: ${counts[g.name]} mutants`);
    console.log(JSON.stringify(matrix(groups, counts)));
    return 0;
  }
  if (command === "run") {
    const [name, shard, shards, out] = rest;
    mkdirSync(out, { recursive: true });
    const result = spawnSync("cargo", runArgs(named(name), shard, shards, out), { stdio: "inherit" });
    // cargo-mutants exits 2 when a mutant survives and 3 on a timeout: the report reads those.
    return [0, 2, 3].includes(result.status) ? 0 : (result.status ?? 1);
  }
  console.error("usage: shards.mjs plan | run GROUP SHARD SHARDS OUT");
  return 64;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) process.exit(main(process.argv.slice(2)));
