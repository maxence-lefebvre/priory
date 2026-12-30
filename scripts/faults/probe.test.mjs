import { test } from "node:test";
import assert from "node:assert/strict";
import { changes, functions, insert, plan, statement } from "./probe.mjs";

const SOURCE = `use std::fmt;

const LIMIT: u32 = 3;

pub(crate) fn tick(db: &Db) -> Result<(), Error> {
    let due = db.due()?;
    if due > LIMIT {
        return Ok(());
    }
    Ok(())
}

impl Pass {
    pub async fn run(
        &self,
        now: u64,
    ) -> u64
    where
        Self: Sized,
    {
        let f = |x: u64| { x + 1 };
        f(now)
    }

    const fn zero() -> u32 { 0 }
}
`;

test("a patch's edits name the patched file's lines, removed ones at the line now in their place", () => {
  const patch = `diff --git a/crates/priory-core/src/a.rs b/crates/priory-core/src/a.rs
--- a/crates/priory-core/src/a.rs
+++ b/crates/priory-core/src/a.rs
@@ -6,4 +6,4 @@ pub(crate) fn tick(db: &Db) -> Result<(), Error> {
     let due = db.due()?;
-    if due >= LIMIT {
+    if due > LIMIT {
         return Ok(());
     }
@@ -20,3 +20,2 @@ impl Pass {
         let f = |x: u64| { x + 1 };
-        log(now);
         f(now)
diff --git a/crates/priory-core/src/b.rs b/crates/priory-core/src/b.rs
deleted file mode 100644
--- a/crates/priory-core/src/b.rs
+++ /dev/null
@@ -1 +0,0 @@
-fn gone() {}
`;
  const files = changes(patch);
  assert.deepEqual(
    files.map((f) => [f.path, f.deleted, f.edits.map((e) => [e.line, e.removed])]),
    [
      ["crates/priory-core/src/a.rs", false, [[7, true], [7, false], [21, true]]],
      ["/dev/null", true, [[0, true]]],
    ],
  );
});

test("each function's body is found across a multi-line signature and a closure's braces, and a one-line function is left out", () => {
  assert.deepEqual(
    functions(SOURCE).map(({ signature, open, close, konst }) => [signature, open, close, konst]),
    [
      [5, 5, 11, false],
      [14, 20, 23, false],
    ],
  );
});

test("a changed line in a function gets one probe; a const, a const fn and an item outside one are blind", () => {
  const edit = (line, text) => ({ line, text, removed: false });
  assert.deepEqual(
    plan(SOURCE, [edit(7, "    if due > LIMIT {"), edit(8, "        return Ok(());"), edit(22, "        f(now)")]),
    { probes: [5, 20], blind: 0 },
  );
  assert.deepEqual(plan(SOURCE, [edit(3, "const LIMIT: u32 = 3;"), edit(25, "    const fn zero() -> u32 { 0 }")]), {
    probes: [],
    blind: 2,
  });
});

test("blank lines, comments and use lines change nothing, so they need no probe", () => {
  const edits = [
    { line: 1, text: "use std::fmt;", removed: false },
    { line: 6, text: "    // the due tasks", removed: true },
    { line: 9, text: "", removed: false },
  ];
  assert.deepEqual(plan(SOURCE, edits), { probes: [], blind: 0 });
});

test("a probe goes right after its function's opening line and names its file and line", () => {
  const probed = insert(SOURCE, [5, 20], "a_rs").split("\n");
  assert.equal(probed[5], statement("a_rs-5"));
  assert.equal(probed[21], statement("a_rs-20"));
  assert.equal(probed[6], "    let due = db.due()?;");
  assert.match(statement("x-1"), /PRIORY_FAULT_PROBES/);
  assert.match(statement("x-1"), /"x-1"/);
});
