import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("../statusline.mjs", import.meta.url));

/** Runs the status line with a stub `priory` whose shell body is `body`, first on PATH. */
function statusline(body) {
  const dir = mkdtempSync(join(tmpdir(), "priory-statusline-"));
  writeFileSync(join(dir, "priory"), `#!/bin/sh\necho "$@" > "${dir}/argv"\n${body}\n`);
  chmodSync(join(dir, "priory"), 0o755);
  const started = Date.now();
  const run = spawnSync(process.execPath, [script], { env: { PATH: `${dir}:/usr/bin:/bin` }, encoding: "utf8", timeout: 10_000 });
  return { ...run, elapsed: Date.now() - started, dir };
}

/** A stub body that prints a desk whose items have these kinds. */
const desk = (...kinds) => `cat <<'EOF'\n${JSON.stringify({ counts: {}, items: kinds.map((kind, id) => ({ kind, id })) })}\nEOF`;

test("the status line counts the open asks and blocked tasks and calls priory desk --json", () => {
  const run = statusline(desk("ask", "report", "blocked", "ask", "queue", "worktree", "held"));
  assert.equal(run.stdout, "priory: 2 asks, 1 blocked\n");
  assert.equal(run.stderr, "");
  assert.equal(run.status, 0);
  assert.equal(readFileSync(join(run.dir, "argv"), "utf8"), "desk --json\n");
});

test("the status line drops a count that is zero", () => {
  assert.equal(statusline(desk("ask", "queue")).stdout, "priory: 1 ask\n");
  assert.equal(statusline(desk("blocked", "failed")).stdout, "priory: 1 blocked\n");
});

test("the status line prints nothing when no ask and no blocked task wait", () => {
  const run = statusline(desk("report", "queue", "failed"));
  assert.equal(run.stdout, "");
  assert.equal(run.status, 0);
  assert.equal(statusline(desk()).stdout, "");
});

test("the status line prints nothing when priory fails or prints bad JSON", () => {
  for (const body of ["echo 'priory desk: no daemon' >&2; exit 1", "echo '{not json'", "echo '[1, 2]'"]) {
    const run = statusline(body);
    assert.equal(run.stdout, "", body);
    assert.equal(run.stderr, "", body);
    assert.equal(run.status, 0, body);
  }
});

test("the status line prints nothing when priory is not on PATH", () => {
  const run = spawnSync(process.execPath, [script], { env: { PATH: "/nonexistent" }, encoding: "utf8" });
  assert.equal(run.stdout, "");
  assert.equal(run.stderr, "");
  assert.equal(run.status, 0);
});

test("the status line gives up on a slow priory within its timeout and prints nothing", () => {
  // `sleep` without exec leaves a grandchild that holds the pipe after the stub is killed. The stub
  // sleeps past the 10 s that `statusline` waits, so a status line that waited for it is killed.
  const run = statusline(`sleep 30; ${desk("ask")}`);
  assert.equal(run.signal, null, "the status line ended by itself");
  assert.equal(run.stdout, "");
  assert.equal(run.status, 0);
  // Load only makes a run slower, so this bound holds on any machine: it waited its 2 s timeout.
  assert.ok(run.elapsed >= 2000, `took ${run.elapsed} ms`);
});
