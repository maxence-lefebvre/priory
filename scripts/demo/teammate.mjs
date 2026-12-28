// Writes a teammate's branch in the demo's clone: a small change from main that no task holds,
// which the review page reads as pull request #215. It prints the branch's head. With `drafts` and
// that head, it prints the SQL of the person's two drafts on it instead, so the end shows at once.
// Usage: node scripts/demo/teammate.mjs DIR [drafts HEAD], where DIR is the clone review.mjs wrote.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const dir = process.argv[2];
if (!dir) throw new Error("usage: teammate.mjs DIR");
const env = { ...process.env, GIT_AUTHOR_NAME: "dana", GIT_AUTHOR_EMAIL: "dana@example.com", GIT_COMMITTER_NAME: "dana", GIT_COMMITTER_EMAIL: "dana@example.com", GIT_AUTHOR_DATE: "2026-01-03T09:00:00Z", GIT_COMMITTER_DATE: "2026-01-03T09:00:00Z", GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_SYSTEM: "/dev/null" };
const git = (...args) => execFileSync("git", ["-C", dir, ...args], { env, encoding: "utf8" }).trim();

if (process.argv[3] === "drafts") {
  const head = process.argv[4];
  const path = "web/src/invoices/due-date.ts";
  const lines = git("show", `${head}:${path}`).split("\n");
  const quote = (text) => `'${text.replaceAll("'", "''")}'`;
  const line = (first, last, body) => `(${quote("example/shop")}, 215, ${quote(head)}, NULL, 'me', 'line', ${quote(path)}, 'RIGHT', ${first}, ${last}, ${quote(lines.slice(first - 1, last).join("\n"))}, ${quote(body)})`;
  process.stdout.write(`INSERT INTO review_drafts (repo, pull, head, task, by, kind, path, side, first, last, quote, body) VALUES
${line(3, 3, "A day is not always 86,400,000 ms: a clock change makes it 23 or 25 hours.")},
${line(7, 7, "Name the zone in the line too, so a customer abroad reads which day it is.")};
`);
  process.exit(0);
}
const branch = git("rev-parse", "--abbrev-ref", "HEAD");
git("checkout", "-q", "-b", "dana/invoice-due-date", "main");
writeFileSync(join(dir, "web/src/invoices/due-date.ts"), [
  "// The due date an invoice reminder names, in the customer's own time zone.",
  "export function dueDate(issued: Date, days: number, zone: string): string {",
  "  const due = new Date(issued.getTime() + days * 86_400_000);",
  "  return due.toLocaleDateString(\"en-GB\", { timeZone: zone, day: \"numeric\", month: \"long\" });",
  "}",
  "",
  "export const reminderLine = (issued: Date, days: number, zone: string) => `Due on ${dueDate(issued, days, zone)}.`;",
  "",
].join("\n"));
const docs = join(dir, "docs/retries.md");
writeFileSync(docs, `${readFileSync(docs, "utf8")}\nA reminder names the invoice's due date in the customer's time zone.\n`);
git("add", "-A");
git("commit", "-q", "-m", "Name the due date in invoice reminders");
process.stdout.write(`${git("rev-parse", "HEAD")}\n`);
git("checkout", "-q", branch);
