import { test } from "node:test";
import assert from "node:assert/strict";
import { droppedLinks, linkCard, resultLinks } from "./cards.js";

test("only a claude.ai artifact path takes the Claude artifact label, and the host always shows", () => {
  assert.deepEqual(linkCard({ title: "Review", url: "https://claude.ai/artifact/abc", kind: "artifact" }), { title: "Review", url: "https://claude.ai/artifact/abc", icon: "panels-top-left", caption: "Claude artifact, claude.ai" });
  assert.equal(linkCard({ title: "x", url: "https://claude.ai/code/artifact/abc" }).caption, "Claude artifact, claude.ai");
  assert.equal(linkCard({ title: "Claude artifact", url: "https://files.example.net/artifact/abc", kind: "artifact" }).caption, "Artifact, files.example.net");
  assert.equal(linkCard({ title: "x", url: "https://claude.ai.example.com/artifact/a" }).caption, "Page, claude.ai.example.com");
  assert.equal(linkCard({ title: "x", url: "https://claude.ai/chat/a" }).caption, "Page, claude.ai");
  assert.equal(linkCard({ title: "x", url: "https://docs.example.com/a", kind: "doc" }).icon, "file-text");
});

test("a link that is not a plain https: URL is unsafe and keeps only its title", () => {
  for (const url of ["javascript:alert(1)", "data:text/html,x", "http://example.com", "https://me:pw@example.com/", "not a url", undefined]) {
    assert.deepEqual(linkCard({ title: "Open", url }), { title: "Open", unsafe: true }, String(url));
  }
});

test("a dropped count says where the rest are", () => {
  assert.equal(droppedLinks(2, "laptop"), "2 more links are only on laptop.");
  assert.equal(droppedLinks(1, "laptop"), "1 more link is only on laptop.");
  assert.equal(droppedLinks(0, "laptop"), "");
});

test("a task's links group by result, newest first, and an older build's result has none", () => {
  const link = { title: "a", url: "https://a.com" };
  const groups = resultLinks([{ run: 1, step: "build", links: [link] }, { run: 2, step: "plan" }, { run: 3, step: "review", links: [link, link], created: "t" }]);
  assert.deepEqual(groups.map((group) => [group.step, group.links.length]), [["review", 2], ["build", 1]]);
  assert.deepEqual(resultLinks(undefined), []);
});

test("a kind named like an Object.prototype key takes the default kind and never throws", () => {
  for (const kind of ["constructor", "__proto__", "toString", "hasOwnProperty", "valueOf"]) {
    assert.equal(linkCard({ title: "x", url: "https://a.com/", kind }).caption, "Page, a.com", kind);
    assert.equal(linkCard({ title: "x", url: "https://claude.ai/artifact/a", kind }).icon, "panels-top-left", kind);
  }
});
