import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { config, filter, matrix, runArgs } from "./shards.mjs";

const report = fileURLToPath(new URL("report.mjs", import.meta.url));

function shard(root, name, outcomes) {
  const out = join(root, name, "mutants.out");
  mkdirSync(out, { recursive: true });
  for (const outcome of ["caught", "missed", "timeout", "unviable"]) {
    writeFileSync(join(out, `${outcome}.txt`), (outcomes[outcome] ?? []).map((l) => `${l}\n`).join(""));
  }
}

test("the second run lists its new survivor first, keeps the old one apart and counts the gone and untested ones", () => {
  const dir = mkdtempSync(join(tmpdir(), "mutants-"));
  try {
    const first = join(dir, "first");
    shard(first, "answers-0", {
      caught: ["src/a.rs:3:5: replace f -> bool with true"],
      missed: [
        "src/a.rs:9:5: replace g -> bool with false",
        "src/b.rs:2:9: delete ! in h",
        "src/d.rs:7:1: replace n -> bool with true",
      ],
    });
    const kept = join(dir, "first.json");
    execFileSync("node", [report, first, join(dir, "none.json"), kept]);

    const second = join(dir, "second");
    shard(second, "answers-0", {
      caught: ["src/b.rs:2:9: delete ! in h"],
      missed: ["src/a.rs:12:5: replace g -> bool with false"],
      unviable: ["src/a.rs:4:5: replace f -> String with String::new()"],
    });
    shard(second, "gates-1", {
      caught: ["src/c.rs:1:1: replace k -> u8 with 0"],
      missed: ["src/c.rs:20:14: replace || with && in k"],
      timeout: ["src/c.rs:30:1: replace m with ()"],
    });
    const markdown = execFileSync("node", [report, second, kept, join(dir, "second.json")], {
      encoding: "utf8",
    });

    assert.equal(
      markdown,
      [
        "## Mutation testing",
        "",
        "6 mutants: 2 caught, 2 survived, 1 timed out, 1 did not build.",
        "",
        "Gone since the last run: 1. Not tested in this run: 1.",
        "",
        "### New survivors (1)",
        "",
        "| File | Line | Change |",
        "| --- | --- | --- |",
        "| src/c.rs | 20 | `replace \\|\\| with && in k` |",
        "",
        "### Survivors of the last run too (1)",
        "",
        "| File | Line | Change |",
        "| --- | --- | --- |",
        "| src/a.rs | 12 | `replace g -> bool with false` |",
        "",
      ].join("\n"),
    );
    const saved = JSON.parse(readFileSync(join(dir, "second.json"), "utf8"));
    assert.deepEqual(
      saved.map((m) => m.file),
      ["src/a.rs", "src/c.rs", "src/d.rs"],
      "an untested survivor stays on the list",
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a first run with no earlier report counts every survivor as new", () => {
  const dir = mkdtempSync(join(tmpdir(), "mutants-"));
  try {
    shard(dir, "guard-0", { missed: ["src/g.rs:5:5: replace guard -> bool with true"] });
    const markdown = execFileSync("node", [report, dir], { encoding: "utf8" });
    assert.match(markdown, /No earlier report to compare with/);
    assert.match(markdown, /### New survivors \(1\)\n\n.*\n.*\n\| src\/g\.rs \| 5 \|/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("each group splits into shards of at most per_shard mutants", () => {
  const groups = [
    { name: "a", per_shard: 10 },
    { name: "b", per_shard: 4 },
    { name: "c", per_shard: 4 },
  ];
  assert.deepEqual(matrix(groups, { a: 10, b: 5, c: 0 }), [
    { group: "a", shard: 0, shards: 1 },
    { group: "b", shard: 0, shards: 2 },
    { group: "b", shard: 1, shards: 2 },
  ]);
});

test("a shard runs only its group's test modules, whole test binaries and unit test modules", () => {
  const gates = config.groups.find((g) => g.name === "gates");
  const args = runArgs(gates, 3, 38, "out");
  const tests = args.slice(args.indexOf("--") + 1);
  assert.deepEqual(tests.slice(0, 3), ["--lib", "--test", "runtime"]);
  assert.equal(tests.at(-1), filter(gates));
  assert.match(filter(gates), /^\(binary\(runtime\) & test\(\/\^\(checks\|gates\|/);
  assert.match(filter(gates), / \| \(binary_id\(priory-core\) & test\(\/\^\(gates\|tools::checks\)::\/\)\)$/);
  assert.deepEqual(args.slice(args.indexOf("--shard"), args.indexOf("--shard") + 2), ["--shard", "3/38"]);
  assert.equal(args[args.indexOf("--test-package") + 1], "priory-core,priory");

  const answers = config.groups.find((g) => g.name === "answers");
  const answerArgs = runArgs(answers, 0, 17, "out");
  assert.deepEqual(answerArgs.slice(answerArgs.indexOf("--") + 1, -2), [
    "--test", "runtime", "--test", "serve", "--test", "answer",
  ]);
  assert.match(filter(answers), /^\(binary\(runtime\) & test\(\/\^\(answers\|stalls\|/);
  assert.match(filter(answers), / \| \(binary\(serve\) & test\(\/\^\(undo\|answers\)::\/\)\) \| binary\(answer\)$/);
  assert.equal(answerArgs[answerArgs.indexOf("--test-package") + 1], "priory");
});

test("every file a group names exists, in one group only, and every test binary and module exists", () => {
  const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
  const exists = (path) => existsSync(new URL(`../../${path}`, import.meta.url));
  const seen = new Set();
  for (const group of config.groups) {
    for (const file of group.files) {
      const path = `${config.root}/${file}`;
      assert.ok(!seen.has(path), `${path} is in two groups`);
      assert.ok(exists(path), `${path} does not exist`);
      seen.add(path);
    }
    for (const [binary, modules] of Object.entries(group.tests)) {
      const tests = "crates/priory/tests";
      const main = exists(`${tests}/${binary}.rs`) ? `${tests}/${binary}.rs` : `${tests}/${binary}/main.rs`;
      assert.ok(exists(main), `${group.name}: no test binary ${binary}`);
      for (const module of modules) {
        assert.match(read(main), new RegExp(`^mod ${module};`, "m"), `${binary} has no module ${module}`);
      }
    }
  }
});
