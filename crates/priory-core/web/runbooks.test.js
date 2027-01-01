import { test } from "node:test";
import assert from "node:assert/strict";
import { isReady, prWords, statusLook, totals } from "./runbooks.js";

test("a draft is never ready: it reads as a step to come, and the count leaves it out", () => {
  assert.equal(isReady("draft"), false);
  assert.deepEqual(statusLook("draft"), statusLook("to do"));
  const steps = [{ status: "draft" }, { status: "ready to review" }];
  assert.equal(totals([{ steps }]), "1 runbook, 2 steps left, 1 ready");
});

test("a draft pull request's row says draft before its review and checks", () => {
  const checks = [{ name: "test", conclusion: "success" }, { name: "lint", conclusion: null }];
  assert.equal(prWords({ state: "open", draft: true, review: null, checks }), "draft, 1/2, running");
  assert.equal(prWords({ state: "open", draft: true, review: null, checks: [] }), "draft");
  assert.equal(prWords({ state: "merged", draft: false, checks }), "merged");
});
