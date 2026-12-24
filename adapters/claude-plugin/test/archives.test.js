import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const repo = new URL("../../../", import.meta.url);
const read = (path) => readFileSync(new URL(path, repo), "utf8");
const gnuTar = (() => {
  try {
    return execFileSync("tar", ["--version"], { encoding: "utf8" }).includes("GNU tar");
  } catch {
    return false;
  }
})();

for (const folder of ["herdr", "claude-plugin"]) {
  test(`the release's ${folder} archive holds LICENSE in its folder, and no test`, { skip: !gnuTar && "needs GNU tar, as the release job has" }, () => {
    const asset = `dist/priory-${folder}.tar.gz`;
    const line = read(".github/workflows/release.yml").split("\n").find((row) => row.includes(`tar -czf ${asset}`));
    assert.ok(line, `release.yml packs ${asset}`);
    const out = mkdtempSync(join(tmpdir(), `priory-${folder}-`));
    try {
      const archive = join(out, "archive.tar.gz");
      execFileSync("bash", ["-c", line.trim().replace(asset, archive)], { cwd: repo });
      const entries = execFileSync("tar", ["-tzf", archive], { encoding: "utf8" }).split("\n").filter(Boolean);
      assert.ok(entries.every((entry) => entry.startsWith(`${folder}/`)), entries.join("\n"));
      assert.deepEqual(entries.filter((entry) => entry.startsWith(`${folder}/test/`)), []);
      execFileSync("tar", ["-xzf", archive, "-C", out]);
      assert.equal(readFileSync(join(out, folder, "LICENSE"), "utf8"), read("LICENSE"));
    } finally {
      rmSync(out, { recursive: true, force: true });
    }
  });
}
