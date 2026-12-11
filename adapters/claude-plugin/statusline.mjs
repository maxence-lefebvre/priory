#!/usr/bin/env node
// Claude Code's status line: the count of open asks and blocked tasks on the Priory desk.
// It prints nothing when both are zero and nothing on any error, since Claude Code runs it often.
import { execFile } from "node:child_process";

const TIMEOUT_MS = 2000;

/** The status line for a `priory desk --json` value, or "" when nothing waits. */
function line(desk) {
  const items = Array.isArray(desk?.items) ? desk.items : [];
  const asks = items.filter((item) => item?.kind === "ask").length;
  const blocked = items.filter((item) => item?.kind === "blocked").length;
  const parts = [];
  if (asks > 0) parts.push(`${asks} ${asks === 1 ? "ask" : "asks"}`);
  if (blocked > 0) parts.push(`${blocked} blocked`);
  return parts.length > 0 ? `priory: ${parts.join(", ")}` : "";
}

execFile(
  "priory",
  ["desk", "--json"],
  { timeout: TIMEOUT_MS, killSignal: "SIGKILL", maxBuffer: 16 * 1024 * 1024 },
  (error, stdout) => {
    if (error) return;
    try {
      const text = line(JSON.parse(stdout));
      if (text) process.stdout.write(`${text}\n`);
    } catch {
      // Bad JSON prints nothing.
    }
  },
);
