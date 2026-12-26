import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { treeOf } from "../filetree.js";
import { FileTree } from "./FileTree.jsx";
import { DiffHead } from "./DiffFile.jsx";

const file = (path, more = {}) => ({ path, old_path: null, status: "modified", added: 1, deleted: 0, binary: false, readable: true, ...more });
const draw = (files, current = null) => renderToStaticMarkup(
  <FileTree tree={treeOf(files)} current={current} folded={[]} isViewed={() => false} onOpen={() => {}} onFold={() => {}} onViewed={() => {}} filterRef={{ current: null }} />,
);

test("a name that holds markup stays text in the tree and in the file's head", () => {
  const files = [file("docs/<img src=x onerror=alert(1)>.md", { status: "added" })];
  for (const html of [draw(files), renderToStaticMarkup(<DiffHead file={files[0]} kind={{ tag: "new" }} viewed={false} onViewed={() => {}} />)]) {
    assert.match(html, /&lt;img src=x onerror=alert\(1\)&gt;\.md/);
    assert.doesNotMatch(html, /<img|onerror=(?!alert)/);
  }
});

test("a hidden character in a name shows as its code, and the row says so", () => {
  const html = draw([file("web/admin\u202Etxt.ts"), file("web/plain.ts")]);
  assert.match(html, /admin«U\+202E»txt\.ts/);
  // Only the row's own keys hold the name as it is: no text and no label a person meets does.
  assert.doesNotMatch(html.replace(/ (id|data-path)="[^"]*"/g, ""), /\u202E/);
  assert.equal(html.match(/hidden-chars/g)?.length, 1);
  const head = renderToStaticMarkup(<DiffHead file={file("web/admin\u202Etxt.ts")} kind={{}} viewed={false} onViewed={() => {}} />);
  assert.match(head, /A hidden character shows as its code in «»/);
});

test("the tree is a tree to a screen reader: folders first, joined when they hold one folder, each file a level deeper", () => {
  const html = draw([file("crates/billing/src/lib.rs"), file("crates/billing/src/retry/step.rs"), file("Cargo.lock", { added: 4, deleted: 2 })], "crates/billing/src/lib.rs");
  assert.match(html, /<ul[^>]*role="tree"[^>]*aria-label="Files"/);
  const rows = [...html.matchAll(/data-path="([^"]+)"/g)].map(([, path]) => path);
  assert.deepEqual(rows, ["crates/billing/src", "crates/billing/src/retry", "crates/billing/src/retry/step.rs", "crates/billing/src/lib.rs", "Cargo.lock"]);
  assert.match(html, /aria-level="1"[^>]*aria-expanded="true"[^>]*data-path="crates\/billing\/src"|data-path="crates\/billing\/src"[^>]*aria-level="1"/);
  assert.match(html, /aria-current="true"[^>]*data-path="crates\/billing\/src\/lib.rs"/);
  assert.equal(html.match(/tabindex="0"/g)?.length, 1);
});
