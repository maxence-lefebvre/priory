// Writes the license text of every package that esbuild bundled, from the builds' metafiles, and of
// every font shipped beside the bundles, so each copy keeps the notices its packages and fonts ask for.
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
  return ["The packages bundled in this folder, then the fonts shipped with them, each with its license text. build.mjs writes this file.", "", ...sections].join("\n");
}

/**
 * One section per font family in `folder`, sorted, with its woff2 files and its license text. A
 * family is a file's name without its trailing weights, so `alegreya-sans-700.woff2` is
 * `alegreya-sans`, and its license is the one `<ID>-alegreyasans.txt` beside it. Throws naming each
 * woff2 with no license file.
 */
export function fontsOf(folder) {
  const files = readdirSync(folder).sort();
  const families = new Map();
  for (const font of files.filter((file) => file.endsWith(".woff2"))) {
    const family = font.replace(/(-\d+)*\.woff2$/, "");
    families.set(family, [...(families.get(family) ?? []), font]);
  }
  const missing = [];
  const sections = [];
  for (const [family, fonts] of [...families.entries()].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) {
    const license = files.find((file) => file.endsWith(`-${family.replaceAll("-", "")}.txt`));
    if (!license) {
      missing.push(...fonts);
      continue;
    }
    const text = readFileSync(join(folder, license), "utf8").replaceAll("\r\n", "\n").trim();
    const id = license.slice(0, license.indexOf("-"));
    sections.push([RULE, `${family} (${id}): ${fonts.join(", ")}`, RULE, "", text, ""].join("\n"));
  }
  if (missing.length > 0) throw new Error(`no license file found for ${missing.join(", ")}.`);
  return sections.join("\n");
}
