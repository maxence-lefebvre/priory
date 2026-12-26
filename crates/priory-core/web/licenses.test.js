import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fontsOf, licensesOf } from "./licenses.mjs";

/** A working folder with a pnpm-like node_modules: each package's files, by its path. */
function folder(packages) {
  const root = mkdtempSync(join(tmpdir(), "priory-licenses-"));
  for (const [path, files] of Object.entries(packages)) {
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(join(root, path, name, ".."), { recursive: true });
      writeFileSync(join(root, path, name), text);
    }
  }
  return root;
}

const manifest = (name, version, license) => JSON.stringify({ name, version, license });

test("lists each bundled package once, sorted, with its license and notice texts", () => {
  const root = folder({
    "node_modules/.pnpm/zed@1.0.0/node_modules/zed": { "package.json": manifest("zed", "1.0.0", "ISC"), "license": "ISC zed\n", "dist/package.json": '{"type":"module"}' },
    "node_modules/.pnpm/@a+core@2.0.0/node_modules/@a/core": { "package.json": manifest("@a/core", "2.0.0", "MIT"), "LICENSE": "MIT a\n", "THIRD_PARTY_NOTICES": "ported from b\n" },
  });
  try {
    const metafile = (...inputs) => ({ inputs: Object.fromEntries(inputs.map((input) => [input, {}])) });
    const text = licensesOf(
      [
        metafile("main.jsx", "node_modules/.pnpm/zed@1.0.0/node_modules/zed/dist/index.js", "node_modules/.pnpm/@a+core@2.0.0/node_modules/@a/core/index.js"),
        metafile("node_modules/.pnpm/zed@1.0.0/node_modules/zed/dist/other.js"),
      ],
      root,
    );
    const rule = "=".repeat(80);
    assert.equal(
      text,
      [
        "The packages bundled in this folder, the work copied into its bundles, then the fonts shipped with them, each with its license text. build.mjs writes this file.",
        "",
        rule, "@a/core 2.0.0 (MIT)", rule, "", "MIT a\n\nported from b", "",
        rule, "zed 1.0.0 (ISC)", rule, "", "ISC zed", "",
      ].join("\n"),
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("fails naming each bundled package that has no license file", () => {
  const root = folder({
    "node_modules/bare": { "package.json": manifest("bare", "0.1.0", "MIT"), "README.md": "no license here" },
    "node_modules/kept": { "package.json": manifest("kept", "1.0.0", "MIT"), "LICENSE.md": "MIT kept" },
  });
  try {
    const inputs = { "node_modules/bare/index.js": {}, "node_modules/kept/index.js": {} };
    assert.throws(() => licensesOf([{ inputs }], root), { message: "no license file found for bare@0.1.0." });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("takes the license section of a README when a package has no license file", () => {
  const readme = "# lru\n\nUse it.\n\n# MIT license\n\nCopyright (c) 2010 A. Person\n\nPermission is hereby granted.\n\n# Later\n\nmore";
  const root = folder({ "node_modules/lru": { "package.json": manifest("lru", "0.4.1", "MIT"), "README.md": readme } });
  try {
    const text = licensesOf([{ inputs: { "node_modules/lru/index.js": {} } }], root);
    assert.match(text, /lru 0\.4\.1 \(MIT\)\n={80}\n\n# MIT license\n\nCopyright \(c\) 2010 A\. Person\n\nPermission is hereby granted\.\n/);
    assert.doesNotMatch(text, /Later/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("adds each copied work that the bundles hold, after the packages, with its license text", () => {
  const root = folder({
    "node_modules/kept": { "package.json": manifest("kept", "1.0.0", "MIT"), "LICENSE": "MIT kept" },
    web: { "icons.js": "", "Md.jsx": "", "LICENSE-icons.txt": "ISC icons\r\n", "other.js": "" },
  });
  const copied = [
    { name: "unused", license: "MIT", text: "web/LICENSE-unused.txt", files: ["web/other.js"] },
    { name: "icons", license: "ISC", text: "web/LICENSE-icons.txt", files: ["web/icons.js", "web/Md.jsx", "web/gone.js"] },
  ];
  try {
    const inputs = { "node_modules/kept/index.js": {}, "web/icons.js": {}, "./web/Md.jsx": {} };
    const rule = "=".repeat(80);
    assert.equal(
      licensesOf([{ inputs }], root, copied, root),
      [
        "The packages bundled in this folder, the work copied into its bundles, then the fonts shipped with them, each with its license text. build.mjs writes this file.",
        "",
        rule, "kept 1.0.0 (MIT)", rule, "", "MIT kept", "",
        rule, "icons (ISC): web/icons.js, web/Md.jsx", rule, "", "ISC icons", "",
      ].join("\n"),
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("fails naming each copied work in the bundles that has no license file", () => {
  const root = folder({ web: { "icons.js": "" } });
  const copied = [{ name: "icons", license: "ISC", text: "web/LICENSE-icons.txt", files: ["web/icons.js"] }];
  try {
    assert.throws(() => licensesOf([{ inputs: { "icons.js": {} } }], join(root, "web"), copied, root), { message: "no license file found for icons (web/LICENSE-icons.txt)." });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("lists each font family once, sorted, with its files and its license text", () => {
  const root = folder({
    fonts: {
      "zed-sans-400.woff2": "",
      "zed-sans-700.woff2": "",
      "OFL-zedsans.txt": "Copyright Zed\r\nOFL text\r\n",
      "alpha-200-900.woff2": "",
      "OFL-alpha.txt": "Copyright Alpha\n",
      "README.md": "not a font",
    },
  });
  try {
    const rule = "=".repeat(80);
    assert.equal(
      fontsOf(join(root, "fonts")),
      [
        rule, "alpha (OFL): alpha-200-900.woff2", rule, "", "Copyright Alpha", "",
        rule, "zed-sans (OFL): zed-sans-400.woff2, zed-sans-700.woff2", rule, "", "Copyright Zed\nOFL text", "",
      ].join("\n"),
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("fails naming each font that has no license file", () => {
  const root = folder({
    fonts: { "bare-mono-400.woff2": "", "bare-mono-500.woff2": "", "kept-400.woff2": "", "OFL-kept.txt": "OFL" },
  });
  try {
    assert.throws(() => fontsOf(join(root, "fonts")), { message: "no license file found for bare-mono-400.woff2, bare-mono-500.woff2." });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
