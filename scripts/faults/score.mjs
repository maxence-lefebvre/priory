#!/usr/bin/env node
// Scores the shuffled test's random search on a folder of fault patches. Each patch puts back one
// past fault on COMMIT. The search runs on it until it fails or reaches the cap, after a probe
// says whether its cases run the fault's code at all. See docs/design/simulator.md.
//
// Usage: node scripts/faults/score.mjs --patches DIR --commit SHA --out DIR
//   [--cap 100000] [--probe 2000] [--chunk 500] [--parts N] [--seed 1000]
//   [--build-prefix "CMD ..."] [--search-prefix "CMD ..."] [--target DIR] [--only NAME,...]
//
// It writes OUT/verdicts.tsv, one line per patch, and prints only the totals. A prefix wraps each
// build or search batch, such as `priory memory acquire --gb 5 -- timeout 590`. A build that such a
// timeout ends, with exit 124, runs again and resumes, up to 10 times.

import { execFileSync, spawn } from "node:child_process";
import { appendFileSync, copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { availableParallelism } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { changes, insert, plan } from "./probe.mjs";

const { values: o } = parseArgs({
  options: {
    patches: { type: "string" },
    commit: { type: "string" },
    out: { type: "string" },
    cap: { type: "string", default: "100000" },
    probe: { type: "string", default: "2000" },
    chunk: { type: "string", default: "500" },
    parts: { type: "string", default: String(availableParallelism()) },
    seed: { type: "string", default: "1000" },
    "build-prefix": { type: "string", default: "" },
    "search-prefix": { type: "string", default: "" },
    only: { type: "string", default: "" },
    target: { type: "string", default: "" },
  },
});
if (!o.patches || !o.commit || !o.out) {
  console.error("usage: score.mjs --patches DIR --commit SHA --out DIR [options]");
  process.exit(2);
}
const cap = Number(o.cap);
const probeCases = Number(o.probe);
const chunk = Number(o.chunk);
const parts = Number(o.parts);
const base = Number(o.seed);
const out = resolve(o.out);
const tree = join(out, "tree");
const target = o.target === "" ? join(out, "target") : resolve(o.target);
const probes = join(out, "probes");
const repo = execFileSync("git", ["rev-parse", "--show-toplevel"], { encoding: "utf8" }).trim();
// Crates the shuffled test links. A change anywhere else cannot reach it.
const LINKED = ["crates/priory-core/src/", "crates/priory-runtime/src/", "crates/priory-factory/src/", "crates/priory-intake/src/"];
const TEST = "shuffled_events_keep_the_rules";

function words(prefix) {
  return prefix.trim() === "" ? [] : prefix.trim().split(/\s+/);
}

function git(...args) {
  return execFileSync("git", ["-C", tree, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
}

function fresh() {
  git("checkout", "-q", "--detach", o.commit);
  git("reset", "-q", "--hard");
  git("clean", "-qfd");
}

/** Builds the lib test in release and returns its binary, or null when it does not build. */
function build(log) {
  const [cmd, ...args] = [
    ...words(o["build-prefix"]),
    "cargo", "test", "-p", "priory-core", "--release", "--lib", "--no-run", "--message-format=json",
  ];
  let stdout = null;
  for (let attempt = 0; attempt < 10 && stdout === null; attempt++) {
    try {
      stdout = execFileSync(cmd, args, {
        cwd: tree,
        encoding: "utf8",
        maxBuffer: 1 << 30,
        stdio: ["ignore", "pipe", "pipe"],
        env: { ...process.env, CARGO_TARGET_DIR: target, CARGO_INCREMENTAL: "0" },
      });
    } catch (error) {
      appendFileSync(log, String(error.stderr ?? error));
      if (error.status !== 124) return null;
    }
  }
  if (stdout === null) return null;
  for (const line of stdout.split("\n")) {
    if (!line.startsWith("{")) continue;
    const m = JSON.parse(line);
    if (m.reason === "compiler-artifact" && m.target?.name === "priory_core" && m.profile?.test && m.executable) {
      return m.executable;
    }
  }
  return null;
}

/** Runs one part: `cases` cases from `seed`. Resolves to "pass", "fail" or "hang". */
function part(bin, seed, cases, env) {
  return new Promise((done) => {
    const [cmd, ...args] = [...words(o["search-prefix"]), bin, TEST, "--test-threads", "1"];
    // proptest keeps a failure beside the source path it was built from, relative to the working
    // folder, and replays it first in every later run: an empty folder keeps each run blind.
    const blind = join(out, "blind", String(seed));
    rmSync(blind, { recursive: true, force: true });
    mkdirSync(blind, { recursive: true });
    const child = spawn(cmd, args, {
      cwd: blind,
      stdio: ["ignore", "pipe", "pipe"],
      env: { ...process.env, ...env, PRIORY_SHUFFLE_SEED: String(seed), PRIORY_SHUFFLE_CASES: String(cases) },
    });
    let text = "";
    child.stdout.on("data", (d) => (text += d));
    child.stderr.on("data", (d) => (text += d));
    // A case takes under 1 s on a loaded desktop, so 5 s a case means the fault hangs the test.
    // The 30 minutes on top leave room for a prefix that waits for memory.
    const timer = setTimeout(() => child.kill("SIGKILL"), (cases * 5 + 1800) * 1000);
    child.on("close", (code, signal) => {
      clearTimeout(timer);
      rmSync(blind, { recursive: true, force: true });
      if (signal) done({ verdict: "hang", text });
      else done({ verdict: code === 0 && /1 passed/.test(text) ? "pass" : "fail", text });
    });
  });
}

/** Runs parts of `cases` each from seed `from` on; resolves to the first failing seed, or null. */
async function batch(bin, from, cases, count, env) {
  const runs = [];
  for (let i = 0; i < count; i++) runs.push(part(bin, from + i, cases, env).then((r) => ({ ...r, seed: from + i })));
  const results = await Promise.all(runs);
  return results.find((r) => r.verdict !== "pass") ?? null;
}

/** Searches seeds from `from` until a part fails or `total` cases ran. */
async function search(bin, from, total, env) {
  let ran = 0;
  let seed = from;
  while (ran < total) {
    const count = Math.min(parts, Math.ceil((total - ran) / chunk));
    const cases = Math.min(chunk, Math.ceil((total - ran) / count));
    const failed = await batch(bin, seed, cases, count, env);
    if (failed) return { failed, ran: ran + cases * count, seed: failed.seed, cases };
    ran += cases * count;
    seed += count;
  }
  return { failed: null, ran, seed };
}

async function main() {
  mkdirSync(out, { recursive: true });
  if (!existsSync(tree)) execFileSync("git", ["-C", repo, "worktree", "add", "-q", "--detach", tree, o.commit]);
  const verdicts = join(out, "verdicts.tsv");
  const log = join(out, "build.log");
  const names = readdirSync(o.patches)
    .filter((n) => n.endsWith(".patch"))
    .filter((n) => o.only === "" || o.only.split(",").includes(n))
    .sort();

  const done = new Set(
    existsSync(verdicts) ? readFileSync(verdicts, "utf8").trim().split("\n").map((l) => l.split("\t")[0]) : [],
  );

  // The control: the unpatched tree must pass the probe's seeds, or a flag says nothing. Cargo
  // names every build of the test the same, so the clean binary is kept aside.
  fresh();
  const clean = join(out, "clean-test");
  if (!done.has("control") || !existsSync(clean)) {
    const built = build(log);
    if (!built) throw new Error("the unpatched tree does not build: see build.log");
    copyFileSync(built, clean);
  }
  if (!done.has("control")) {
    const started = Date.now();
    const control = await search(clean, base, probeCases, {});
    const controlSeconds = Math.round((Date.now() - started) / 1000);
    if (control.failed) throw new Error(`the unpatched tree fails at seed ${control.seed}`);
    appendFileSync(verdicts, `control\tpass\t${control.ran}\t\t${controlSeconds}\n`);
  }

  for (const name of names) {
    if (done.has(name)) continue;
    const t0 = Date.now();
    const row = (verdict, cases = 0, seed = "") =>
      appendFileSync(verdicts, `${name}\t${verdict}\t${cases}\t${seed}\t${Math.round((Date.now() - t0) / 1000)}\n`);
    fresh();
    const patch = join(resolve(o.patches), name);
    try {
      git("apply", patch);
    } catch {
      row("does not apply");
      continue;
    }
    // Probe each function the patch changes. A change no probe can see makes the fault reached.
    let blind = 0;
    let probed = 0;
    for (const file of changes(readFileSync(patch, "utf8"))) {
      if (file.deleted) continue;
      if (!LINKED.some((p) => file.path.startsWith(p))) continue;
      if (!file.path.endsWith(".rs")) {
        blind += file.edits.length;
        continue;
      }
      const path = join(tree, file.path);
      const source = readFileSync(path, "utf8");
      const p = plan(source, file.edits);
      blind += p.blind;
      probed += p.probes.length;
      writeFileSync(path, insert(source, p.probes, file.path.replaceAll("/", "_")));
    }
    if (blind === 0 && probed === 0) {
      row("not reached: outside the test");
      continue;
    }
    let bin = build(log);
    if (!bin && probed > 0) {
      // A probe can land where a statement may not stand, as in a macro: build without probes.
      fresh();
      git("apply", patch);
      blind += probed;
      probed = 0;
      bin = build(log);
    }
    if (!bin) {
      row("does not build");
      continue;
    }
    rmSync(probes, { recursive: true, force: true });
    mkdirSync(probes);
    const first = await search(bin, base, probeCases, { PRIORY_FAULT_PROBES: probes });
    let result = first;
    if (!first.failed) {
      const hit = readdirSync(probes).length > 0;
      if (!hit && blind === 0) {
        row("not reached: no probe ran", first.ran);
        continue;
      }
      const rest = await search(bin, first.seed, cap - first.ran, {});
      result = { ...rest, ran: first.ran + rest.ran };
    }
    if (!result.failed) {
      row("not flagged", result.ran);
      continue;
    }
    // A flag counts only when the unpatched tree passes the same seed and cases.
    const again = await batch(clean, result.seed, result.cases ?? probeCases, 1, {});
    row(again ? "control failed" : `flagged: ${result.failed.verdict}`, result.ran, result.seed);
  }

  const rows = readFileSync(verdicts, "utf8").trim().split("\n").map((l) => l.split("\t"));
  const totals = {};
  let cases = 0;
  let seconds = 0;
  for (const [name, verdict, ran, , secs] of rows) {
    cases += Number(ran);
    seconds += Number(secs);
    if (name === "control") continue;
    const key = verdict.replace(/:.*/, "");
    totals[key] = (totals[key] ?? 0) + 1;
  }
  console.log(JSON.stringify({ patches: names.length, totals, cases, seconds }));
  rmSync(clean, { force: true });
}

main().catch((error) => {
  console.error(error.message);
  process.exit(1);
});
