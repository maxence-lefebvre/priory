// Writes the license text of every package that esbuild bundled, from the builds' metafiles, so each
// committed bundle ships the copyright and license notices its packages ask copies to keep.
import { readFileSync, readdirSync } from "node:fs";
import { join, resolve, sep } from "node:path";

const LICENSE = /^(licen[cs]e|copying)([.-]|$)/i;
const NOTICE = /^(notice|third_party_notices)([.-]|$)/i;
const RULE = "=".repeat(80);

/** The folder of the package that holds `file`: the one named after the last node_modules. */
function packageRoot(file) {
  const parts = file.split(sep);
  const at = parts.lastIndexOf("node_modules");
  if (at < 0 || at + 1 >= parts.length) return null;
  const name = parts[at + 1].startsWith("@") ? 2 : 1;
  return parts.slice(0, at + 1 + name).join(sep);
}

const licenseOf = ({ license, licenses }) =>
  typeof license === "string" ? license : license?.type ?? licenses?.map((entry) => entry.type ?? entry).join(" OR ") ?? "no license field";

/**
 * One text with each bundled package's name, version, license and license files, sorted by name.
 * `metafiles` are esbuild metafiles whose input paths are relative to `workingDir`. Throws naming
 * each package with no license file.
 */
export function licensesOf(metafiles, workingDir) {
  const roots = new Set();
  for (const metafile of metafiles) {
    for (const input of Object.keys(metafile.inputs)) {
      const root = packageRoot(resolve(workingDir, input));
      if (root) roots.add(root);
    }
  }
  const packages = new Map();
  const missing = [];
  for (const root of roots) {
    const manifest = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
    const files = readdirSync(root).sort();
    const licenses = files.filter((file) => LICENSE.test(file));
    if (licenses.length === 0) missing.push(`${manifest.name}@${manifest.version}`);
    const texts = [...licenses, ...files.filter((file) => NOTICE.test(file))].map((file) => readFileSync(join(root, file), "utf8").trim());
    packages.set(`${manifest.name}@${manifest.version}`, { manifest, texts });
  }
  if (missing.length > 0) throw new Error(`no license file found for ${missing.sort().join(", ")}.`);
  const sections = [...packages.entries()]
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([, { manifest, texts }]) => [RULE, `${manifest.name} ${manifest.version} (${licenseOf(manifest)})`, RULE, "", texts.join("\n\n"), ""].join("\n"));
  return ["The packages bundled in this folder, each with its license text. build.mjs writes this file.", "", ...sections].join("\n");
}
