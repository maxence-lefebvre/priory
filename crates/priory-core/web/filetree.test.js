import { test } from "node:test";
import assert from "node:assert/strict";
import { countOf, filesOf, foldersOf, keyed, orderOf, rowsOf, treeOf } from "./filetree.js";

const file = (path, added = 1, deleted = 0) => ({ path, added, deleted, new_blob: `b-${path}` });
const FILES = [
  file("Cargo.lock", 41, 38),
  file("crates/mailer/src/retry/queue.rs", 74),
  file("crates/mailer/src/lib.rs", 2),
  file("crates/mailer/src/retry/bounce.rs", 34),
  file("worker/src/run.rs", 37, 88),
  file("apps/web/orders/OrderPage.tsx", 6, 2),
  file("apps/web/orders/EmailStatus.tsx", 39, 22),
  file("crates/mailer/tests/retry.rs", 96),
  { path: "assets/logo.png", added: null, deleted: null, binary: true },
];
const shown = (rows) => rows.map((row) => `${"  ".repeat(row.depth)}${row.name}`);

test("folders come first, each by name, and a folder of one folder joins it in one row", () => {
  const tree = treeOf(FILES);
  assert.deepEqual(shown(rowsOf(tree)), [
    "apps/web/orders",
    "  EmailStatus.tsx",
    "  OrderPage.tsx",
    "assets",
    "  logo.png",
    "crates/mailer",
    "  src",
    "    retry",
    "      bounce.rs",
    "      queue.rs",
    "    lib.rs",
    "  tests",
    "    retry.rs",
    "worker/src",
    "  run.rs",
    "Cargo.lock",
  ]);
  assert.deepEqual(orderOf(tree), [
    "apps/web/orders/EmailStatus.tsx", "apps/web/orders/OrderPage.tsx", "assets/logo.png",
    "crates/mailer/src/retry/bounce.rs", "crates/mailer/src/retry/queue.rs", "crates/mailer/src/lib.rs",
    "crates/mailer/tests/retry.rs", "worker/src/run.rs", "Cargo.lock",
  ]);
});

test("a folder counts its files, their lines and those viewed, a binary file adding no line", () => {
  const tree = treeOf(FILES);
  const crates = tree.folders.find((folder) => folder.path === "crates/mailer");
  const viewed = (one) => one.path.endsWith("lib.rs");
  assert.deepEqual(countOf(crates, viewed), { files: 4, added: 206, deleted: 0, viewed: 1, drafts: 0 });
  assert.deepEqual(countOf(tree.folders.find((folder) => folder.name === "assets"), viewed), { files: 1, added: 0, deleted: 0, viewed: 0, drafts: 0 });
});

test("a folder counts the drafts on its files, also folded, and a path's drafts once", () => {
  const tree = treeOf(FILES);
  const crates = tree.folders.find((folder) => folder.path === "crates/mailer");
  const drafts = new Map([["crates/mailer/src/lib.rs", 2], ["crates/mailer/tests/retry.rs", 1], ["worker/src/run.rs", 5]]);
  assert.equal(countOf(crates, () => false, drafts).drafts, 3);
});

test("a folded folder hides its rows, and a filter shows only the files it names, their folders open", () => {
  const tree = treeOf(FILES);
  assert.deepEqual(shown(rowsOf(tree, { folded: new Set(["crates/mailer/src", "apps/web/orders"]) })).slice(0, 7), [
    "apps/web/orders", "assets", "  logo.png", "crates/mailer", "  src", "  tests", "    retry.rs",
  ]);
  assert.deepEqual(shown(rowsOf(tree, { folded: new Set(foldersOf(tree)), filter: "RETRY" })), [
    "crates/mailer", "  src", "    retry", "      bounce.rs", "      queue.rs", "  tests", "    retry.rs",
  ]);
  assert.deepEqual(rowsOf(tree, { filter: "nothing" }), []);
});

test("the keys move as in a tree: right opens then enters a folder, left folds then climbs, Enter opens a file", () => {
  const tree = treeOf(FILES);
  const folded = new Set(["apps/web/orders"]);
  const rows = rowsOf(tree, { folded });
  const at = (path) => rows.findIndex((row) => row.path === path);
  assert.deepEqual(keyed(rows, 0, { key: "ArrowRight" }, folded), { unfold: "apps/web/orders" });
  assert.deepEqual(keyed(rows, at("crates/mailer"), { key: "ArrowRight" }, folded), { at: at("crates/mailer/src") });
  assert.deepEqual(keyed(rows, at("crates/mailer/src"), { key: "ArrowLeft" }, folded), { fold: "crates/mailer/src" });
  assert.deepEqual(keyed(rows, at("crates/mailer/src/lib.rs"), { key: "ArrowLeft" }, folded), { at: at("crates/mailer/src") });
  assert.deepEqual(keyed(rows, at("Cargo.lock"), { key: "ArrowLeft" }, folded), { at: at("Cargo.lock") });
  assert.deepEqual(keyed(rows, at("Cargo.lock"), { key: "ArrowLeft", shiftKey: true }, folded), { foldAll: true });
  assert.deepEqual(keyed(rows, at("Cargo.lock"), { key: "Enter" }, folded), { open: rows[at("Cargo.lock")].node });
  assert.deepEqual(keyed(rows, rows.length - 1, { key: "ArrowDown" }, folded), { at: rows.length - 1 });
  assert.deepEqual(keyed(rows, 3, { key: "Home" }, folded), { at: 0 });
  assert.equal(keyed(rows, 0, { key: "x" }, folded), null);
});

test("markup in a file's name stays its name", () => {
  const rows = rowsOf(treeOf([file("<img src=x onerror=alert(1)>/a.js"), file("b/\u202Egnp.js")]));
  assert.deepEqual(rows.map((row) => row.name), ["<img src=x onerror=alert(1)>", "a.js", "b", "\u202Egnp.js"]);
});

test("numbers in names sort by value, so step_2 comes before step_10", () => {
  const tree = treeOf(["step_10.rs", "step_2.rs", "step_1.rs", "Step_3.rs"].map((path) => file(path)));
  assert.deepEqual(shown(rowsOf(tree)), ["step_1.rs", "step_2.rs", "Step_3.rs", "step_10.rs"]);
  assert.deepEqual(orderOf(tree), ["step_1.rs", "step_2.rs", "Step_3.rs", "step_10.rs"], "Next file walks the same order");
});

test("each row has a key of its own, when two names read as one path and a folder has a deleted file's path", () => {
  const files = [
    { path: "tool", status: "deleted", added: 0, deleted: 3 },
    { path: "tool/run.sh", status: "added", added: 3, deleted: 0 },
    { path: "bad\uFFFD.txt", readable: false, old_blob: "a", new_blob: "b" },
    { path: "bad\uFFFD.txt", readable: false, old_blob: "c", new_blob: "d" },
  ];
  const tree = treeOf(files);
  for (const options of [{}, { folded: new Set(["tool"]) }, { filter: "t" }]) {
    const rows = rowsOf(tree, options);
    assert.equal(new Set(rows.map((row) => row.key)).size, rows.length, JSON.stringify(options));
  }
  assert.deepEqual(rowsOf(tree).map((row) => row.key), ["folder:tool", "file:1", "file:2", "file:3", "file:0"]);
  assert.deepEqual(filesOf(tree).map((file) => files.indexOf(file)), [1, 2, 3, 0], "both files of one path, each once");
});
