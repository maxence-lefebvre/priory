// Writes the license text of every package that esbuild bundled, from the builds' metafiles, of the
// work copied into the bundled files and of every font shipped beside the bundles, so each copy keeps
// the notices they ask for.
import { readFileSync, readdirSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const LICENSE = /^(licen[cs]e|copying)([.-]|$)/i;
const NOTICE = /^(notice|third_party_notices)([.-]|$)/i;
const RULE = "=".repeat(80);

/**
 * Files of this repository that hold work others made: the work's name, its license, the license
 * file committed beside it and the files that hold it, all relative to the repository root.
 */
const REPOSITORY = fileURLToPath(new URL("../../..", import.meta.url));

export const COPIED = [
  {
    name: "lucide",
    license: "ISC AND MIT",
    text: "crates/priory-core/web/LICENSE-lucide.txt",
    files: ["crates/priory-core/web/icons.js", "crates/priory-core/web/components/Md.jsx"],
  },
];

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

/** A README's section under a heading that names its license, as a package with no license file keeps it. */
export function licenseSection(readme) {
  const lines = readme.replaceAll("\r\n", "\n").split("\n");
  const start = lines.findIndex((line) => /^#+ .*licen[cs]e/i.test(line));
  if (start < 0) return null;
  const depth = /^#+/.exec(lines[start])[0].length;
  const end = lines.findIndex((line, at) => at > start && /^#+ /.test(line) && /^#+/.exec(line)[0].length <= depth);
  const text = lines.slice(start, end < 0 ? undefined : end).join("\n").trim();
  return /permission|copyright/i.test(text) ? text : null;
}

/**
 * One text with each bundled package's name, version, license and license files, sorted by name,
 * then each entry of `copied` whose files the bundles hold, with its license text. `metafiles` are
 * esbuild metafiles whose input paths are relative to `workingDir`; the paths in `copied` are
 * relative to `repository`. Throws naming each package and each copied work with no license file.
 */
export function licensesOf(metafiles, workingDir, copied = COPIED, repository = REPOSITORY) {
  const roots = new Set();
  const inputs = new Set();
  for (const metafile of metafiles) {
    for (const input of Object.keys(metafile.inputs)) {
      const root = packageRoot(resolve(workingDir, input));
      if (root) roots.add(root);
      inputs.add(relative(repository, resolve(workingDir, input)).split(sep).join("/"));
    }
  }
  const packages = new Map();
  const missing = [];
  for (const root of roots) {
    const manifest = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
    const files = readdirSync(root).sort();
    const licenses = files.filter((file) => LICENSE.test(file));
    const texts = [...licenses, ...files.filter((file) => NOTICE.test(file))].map((file) => readFileSync(join(root, file), "utf8").trim());
    const readme = licenses.length ? null : files.find((file) => /^readme(\.md)?$/i.test(file));
    const section = readme ? licenseSection(readFileSync(join(root, readme), "utf8")) : null;
    if (section) texts.unshift(section);
    else if (licenses.length === 0) missing.push(`${manifest.name}@${manifest.version}`);
    packages.set(`${manifest.name}@${manifest.version}`, { manifest, texts });
  }
  const works = [];
  for (const work of [...copied].sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))) {
    const held = work.files.filter((file) => inputs.has(file));
    if (held.length === 0) continue;
    let text;
    try {
      text = readFileSync(join(repository, work.text), "utf8").replaceAll("\r\n", "\n").trim();
    } catch {
      missing.push(`${work.name} (${work.text})`);
      continue;
    }
    works.push([RULE, `${work.name} (${work.license}): ${held.join(", ")}`, RULE, "", text, ""].join("\n"));
  }
  if (missing.length > 0) throw new Error(`no license file found for ${missing.sort().join(", ")}.`);
  const sections = [...packages.entries()]
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([, { manifest, texts }]) => [RULE, `${manifest.name} ${manifest.version} (${licenseOf(manifest)})`, RULE, "", texts.join("\n\n"), ""].join("\n"));
  return [
    "The packages bundled in this folder, the work copied into its bundles, then the fonts shipped with them, each with its license text. build.mjs writes this file.",
    "",
    ...sections,
    ...works,
  ].join("\n");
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
