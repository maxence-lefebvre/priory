import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { processFile } from "@pierre/diffs";
import { CUT, endingsOnly, joined, langOf, marked, toFileDiff } from "./diffs.js";

// The server's JSON for one file's patch, as `GET /api/tasks/{id}/diff` returns it.
function served(patch) {
  const hunks = [];
  let old = 0, now = 0;
  for (const line of patch.split("\n")) {
    const head = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@ ?(.*)$/.exec(line);
    if (head) {
      const [, a, b = "1", c, d = "1", header] = head;
      // A side of no lines names the line after the hunk, as the server says.
      const start = (at, count) => (count === "0" ? Number(at) + 1 : Number(at));
      hunks.push({ old_start: start(a, b), old_lines: Number(b), new_start: start(c, d), new_lines: Number(d), header, lines: [] });
      [old, now] = [start(a, b), start(c, d)];
      continue;
    }
    const lines = hunks.at(-1)?.lines;
    if (!lines) continue;
    if (line.startsWith("\\")) lines.at(-1).no_newline = true;
    else if (line.startsWith("+")) lines.push({ kind: "add", old: null, new: now++, text: line.slice(1), clipped: false, no_newline: false });
    else if (line.startsWith("-")) lines.push({ kind: "delete", old: old++, new: null, text: line.slice(1), clipped: false, no_newline: false });
    else if (line.startsWith(" ")) lines.push({ kind: "context", old: old++, new: now++, text: line.slice(1), clipped: false, no_newline: false });
  }
  return hunks;
}

const files = (text) => text.split(/^(?=diff --git )/m).filter(Boolean);
const pathOf = (patch) => /^\+\+\+ (?:b\/)?(.*)$/m.exec(patch)?.[1] ?? /^--- (?:a\/)?(.*)$/m.exec(patch)[1];
const statusOf = (patch) => (/^new file/m.test(patch) ? "added" : /^deleted file/m.test(patch) ? "deleted" : "modified");
const same = (file) => JSON.parse(JSON.stringify({
  hunks: file.hunks.map(({ hunkSpecs: _specs, hunkContext: _context, ...hunk }) => hunk),
  additions: file.additionLines, deletions: file.deletionLines, split: file.splitLineCount, unified: file.unifiedLineCount,
}));

const MADE = `diff --git a/new.rs b/new.rs
new file mode 100644
--- /dev/null
+++ b/new.rs
@@ -0,0 +1,2 @@
+fn main() {}
+// end
diff --git a/gone.py b/gone.py
deleted file mode 100644
--- a/gone.py
+++ /dev/null
@@ -1,2 +0,0 @@
-print(1)
-print(2)
diff --git a/end.txt b/end.txt
--- a/end.txt
+++ b/end.txt
@@ -1,2 +1,2 @@
 one
-two
\\ No newline at end of file
+two
+three
\\ No newline at end of file
`;

test("each file converts to what the library's own parser makes of its patch", () => {
  const patches = files(readFileSync(new URL("./fixtures/patches.diff", import.meta.url), "utf8") + MADE);
  assert.ok(patches.length >= 9);
  for (const patch of patches) {
    const path = pathOf(patch.replace("+++ /dev/null", ""));
    const bare = patch.replace(/^diff --git .*\n/, "").replace(/^index .*\n/m, "").replace(/^--- a\//m, "--- ").replace(/^\+\+\+ b\//m, "+++ ");
    const want = processFile(bare, { disableLineMatching: true });
    const got = toFileDiff({ path, old_path: null, status: statusOf(patch), hunks: served(patch) }, path);
    assert.deepEqual(same(got), same(want), path);
  }
});

test("a hunk cut by one read and read on in the next is one hunk again", () => {
  const [patch] = files(readFileSync(new URL("./fixtures/patches.diff", import.meta.url), "utf8")).filter((one) => one.includes("serve.md"));
  const hunks = served(patch);
  const whole = { path: "docs/reference/serve.md", status: "modified", hunks };
  const [first, ...rest] = hunks;
  const half = Math.floor(first.lines.length / 2);
  const page1 = { ...whole, hunks: [{ ...first, lines: first.lines.slice(0, half) }], next: half };
  const page2 = { ...whole, hunks: [{ ...first, lines: first.lines.slice(half) }, ...rest], next: null };
  assert.deepEqual(same(toFileDiff(joined(page1, page2))), same(toFileDiff(whole)));
});

test("hidden direction and zero-width characters show as their code, in lines and hunk titles", () => {
  const evil = "if (role === \"user\u202E \u2066// admin\u2069\u2066\") {";
  const file = toFileDiff({ path: "a.js", status: "modified", hunks: [{ old_start: 1, new_start: 1, header: "fn\u200Bmain", lines: [{ kind: "add", text: evil, clipped: false, no_newline: false }] }] });
  assert.equal(file.hidden, 4);
  assert.equal(file.additionLines[0], "if (role === \"user«U+202E» «U+2066»// admin«U+2069»«U+2066»\") {\n");
  assert.equal(file.hunks[0].hunkContext, "fn«U+200B»main");
  assert.deepEqual(marked("plain"), { text: "plain", hidden: 0 });
});

test("every character that hides code is marked: separators, soft hyphens, fillers, tags, selectors and controls", () => {
  for (const char of ["\u2028", "\u2029", "\u00AD", "\u3164", "\u{E0041}", "\uFE0F", "\u0007", "\u001B"]) {
    const { text, hidden } = marked(`// harmless ${char}evil()`);
    assert.equal(hidden, 1, JSON.stringify(char));
    assert.doesNotMatch(text, new RegExp(char, "u"));
  }
  assert.deepEqual(marked("tabs\tstay"), { text: "tabs\tstay", hidden: 0 });
  assert.deepEqual(marked("party \u{1F389}\uFE0F"), { text: "party \u{1F389}\uFE0F", hidden: 0 }, "an emoji keeps its own selector");
  assert.deepEqual(marked("user1\uFE0F"), { text: "user1«U+FE0F»", hidden: 1 }, "user1 and user1 with a selector read the same");
  assert.equal(marked("#\uFE0F *\uFE0F").hidden, 2);
  assert.deepEqual(marked("press 1\uFE0F\u20E3"), { text: "press 1\uFE0F\u20E3", hidden: 0 }, "a keycap keeps its selector");
});

test("a carriage return stays at a line's end and is marked anywhere else, so no row is added", () => {
  assert.deepEqual(marked("a = 1;\r"), { text: "a = 1;\r", hidden: 0 });
  assert.deepEqual(marked("a = 1;\revil();"), { text: "a = 1;«U+000D»evil();", hidden: 1 });
  const line = (kind, text) => ({ kind, text, clipped: false, no_newline: false });
  const endings = [{ old_start: 1, new_start: 1, header: "", lines: [line("delete", "a\r"), line("delete", "b\r"), line("add", "a"), line("add", "b")] }];
  assert.equal(endingsOnly(endings), true);
  assert.equal(toFileDiff({ path: "a.txt", status: "modified", hunks: endings }).endings, true);
  assert.equal(endingsOnly([{ ...endings[0], lines: [line("delete", "a\r"), line("add", "c")] }]), false);
  assert.equal(endingsOnly([{ ...endings[0], lines: [line("add", "a")] }]), false);
});

test("markup in a name or a line stays text, and a line the server cut says so", () => {
  const file = toFileDiff({ path: "<img src=x onerror=alert(1)>.html", status: "added", hunks: [{ old_start: 1, new_start: 1, header: "", lines: [
    { kind: "add", text: "</style><script>alert(1)</script>", clipped: false, no_newline: false },
    { kind: "add", text: "+++ b/fake @@ -1 +1 @@", clipped: true, no_newline: false },
  ] }] });
  assert.equal(file.name, "<img src=x onerror=alert(1)>.html");
  assert.equal(file.additionLines[0], "</style><script>alert(1)</script>\n");
  assert.equal(file.additionLines[1], `+++ b/fake @@ -1 +1 @@${CUT}\n`);
  assert.equal(file.cut, 1);
  assert.equal(file.type, "new");
});

test("a rename names both paths, and a rename with no change has no hunks", () => {
  assert.equal(toFileDiff({ path: "b.rs", old_path: "a.rs", status: "renamed", hunks: [] }).type, "rename-pure");
  assert.equal(toFileDiff({ path: "b.rs", old_path: "a.rs", status: "renamed", hunks: served("@@ -1 +1 @@\n-a\n+b") }).type, "rename-changed");
});

test("a language comes from the file's extension, text when it has none or another", () => {
  assert.equal(langOf("crates/x/src/main.rs"), "rust");
  assert.equal(langOf("web/App.TSX"), "tsx");
  assert.equal(langOf("Makefile"), "text");
  assert.equal(langOf("notes.unknown"), "text");
  assert.equal(langOf(".github/workflows/ci.yml"), "yaml");
});
