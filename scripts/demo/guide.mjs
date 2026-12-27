// Prints the SQL that stores a ready review guide for ENG-212's pull request at HEAD, so the
// review page shows a guide with no run: five steps over review.mjs's change and a quiz of three.
// Usage: node scripts/demo/guide.mjs CLONE HEAD | sqlite3 "$PRIORY_DB"
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";

const [clone, head] = process.argv.slice(2);
if (!clone || !head) throw new Error("usage: guide.mjs CLONE HEAD");
const REPO = "example/shop";
const PR = 212;
// The server's own hash of a right option: guide/format.rs, answer_hash.
const hash = (id, option) => `sha256:${createHash("sha256").update(`${REPO}#${PR}:${id}:${option}`).digest("hex").slice(0, 16)}`;
const question = (id, text, options, right, cite, why) => ({ id, question: text, options, answer: hash(id, options[right]), cite, why });

const steps = [
  { title: "The wait doubles from one minute", file: "crates/billing/src/backoff.rs", lines: "1-12", text: "The backoff starts at **1 minute** and doubles on each try, up to five tries." },
  { title: "Where the doubling stops", file: "crates/billing/src/backoff.rs", lines: "380-400", text: "The last lines cap the wait at 16 minutes. Check that a sixth try never starts." },
  { title: "Each retry step gets its own file", file: "crates/billing/src/retry/step_0.rs", lines: "261-280", text: "Every `step_N.rs` gains the same block at its end; this is the first. The other 13 repeat it." },
  { title: "The invoice list reads the retry state", file: "web/src/invoices/part0.ts", lines: "221-235", more: [{ file: "web/src/invoices/part1.ts", lines: "221-230" }] },
  { title: "The docs say five tries", file: "docs/retries.md", lines: "1-5", text: "The description and this page agree: 1, 2, 4, 8 and 16 minutes." },
];
const quiz = {
  pass: 2,
  questions: [
    question("1", "How long is the third wait?", ["2 minutes", "4 minutes", "8 minutes", "16 minutes"], 1, "docs/retries.md:5", "The wait doubles from 1 minute: 1, 2, then 4."),
    question("2", "How many times is a failed email sent again?", ["Three", "Four", "Five", "Until it is sent"], 2, "docs/retries.md:3", "The docs and the backoff both stop after five tries."),
    question("3", "Where does each retry step's new code sit?", ["At the top of its file", "At the end of its file", "In backoff.rs"], 1, "crates/billing/src/retry/step_0.rs:261", "Each step file gains its block after its old 260 lines."),
  ],
};
const named = new Set(steps.flatMap((step) => [step.file, ...(step.more ?? []).map((more) => more.file)]));
const files = execFileSync("git", ["-C", clone, "diff", "--name-only", "-z", "main", head], { encoding: "utf8", env: { ...process.env, GIT_CONFIG_GLOBAL: "/dev/null" } }).split("\0").filter(Boolean);
const stored = {
  guide: { version: 1, head, map: ["A failed invoice email is sent again up to five times.", "The wait doubles from 1 minute to 16."], steps, quiz },
  outside: files.filter((file) => !named.has(file)),
  unread: [],
  unlisted: 0,
  dropped: [],
};
const quote = (text) => `'${text.replaceAll("'", "''")}'`;
process.stdout.write(`INSERT INTO guides (repo, pr, head, task, source, state, guide, model, started, ended) VALUES (${quote(REPO)}, ${PR}, ${quote(head)}, 1, 'run', 'ready', ${quote(JSON.stringify(stored))}, 'haiku', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-3 minutes'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 minutes'));\n`);
