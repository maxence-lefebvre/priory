import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const repo = new URL("../../../", import.meta.url);
const read = (path) => readFileSync(new URL(path, repo), "utf8");
const has = (tool) => {
  try {
    execFileSync("sh", ["-c", `command -v ${tool}`], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
};

test("CI checks the extension's committed bundle", () => {
  assert.match(read(".github/workflows/ci.yml"), /corepack pnpm github:check/);
});

test("the release zip holds the files the extension loads and LICENSE, and no source, build file or test", { skip: !(has("zip") && has("unzip")) && "needs zip and unzip" }, () => {
  const line = read(".github/workflows/release.yml").split("\n").find((row) => row.includes("cd adapters/github && zip"));
  assert.ok(line, "release.yml packs adapters/github with zip");
  const out = mkdtempSync(join(tmpdir(), "priory-extension-"));
  try {
    const zip = join(out, "extension.zip");
    execFileSync("bash", ["-c", line.trim().replaceAll("../../dist/priory-github-extension.zip", zip)], { cwd: repo });
    const entries = execFileSync("unzip", ["-Z1", zip], { encoding: "utf8" }).split("\n").filter((entry) => entry && !entry.endsWith("/"));
    const extra = entries.filter((entry) => /^(test|node_modules)\/|\.jsx$|^(build\.mjs|package\.json|\.oxlintrc\.json)$/.test(entry));
    assert.deepEqual(extra, []);
    const manifest = JSON.parse(read("adapters/github/manifest.json"));
    const pages = ["frame.html", "command.html"].flatMap((page) => [...read(`adapters/github/${page}`).matchAll(/(?:src|href)="([^"]+)"/g)].map((match) => match[1]));
    const loaded = ["manifest.json", ...Object.values(manifest.icons), manifest.side_panel.default_path, ...manifest.content_scripts.flatMap((script) => script.js), ...manifest.web_accessible_resources.flatMap((entry) => entry.resources), ...pages];
    assert.deepEqual(loaded.filter((path) => !entries.includes(path)), []);
    execFileSync("unzip", ["-o", zip, "LICENSE", "-d", out]);
    assert.equal(readFileSync(join(out, "LICENSE"), "utf8"), read("LICENSE"));
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
});
