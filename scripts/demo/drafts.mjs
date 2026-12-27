// Prints the SQL that stores ENG-212's review comments at HEAD, so the review page's end shows with
// no run: a screenshot from the task's run, two comments on code and a pin on the screenshot. It
// copies the screenshot's bytes into HOME's evidence, where the server reads them.
// Usage: node scripts/demo/drafts.mjs CLONE HEAD HOME | sqlite3 "$PRIORY_DB"
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const [clone, head, home] = process.argv.slice(2);
if (!clone || !head || !home) throw new Error("usage: drafts.mjs CLONE HEAD HOME");
const shot = new URL("invoice-page.png", import.meta.url);
const bytes = readFileSync(shot);
const sha = createHash("sha256").update(bytes).digest("hex");
mkdirSync(join(home, "evidence", "1"), { recursive: true });
copyFileSync(shot, join(home, "evidence", "1", `${sha}.png`));

const path = "crates/billing/src/backoff.rs";
const lines = execFileSync("git", ["-C", clone, "show", `${head}:${path}`], { encoding: "utf8" }).split("\n");
const quote = (text) => `'${text.replaceAll("'", "''")}'`;
const line = (first, last, body) => `(${quote("example/shop")}, 212, ${quote(head)}, 1, 'me', 'line', ${quote(path)}, 'RIGHT', ${first}, ${last}, ${quote(lines.slice(first - 1, last).join("\n"))}, ${quote(body)})`;
process.stdout.write(`INSERT INTO evidence (task, run, kind, media, caption, commit_sha, bytes, sha256) VALUES (1, 102, 'image', 'image/png', 'invoice page', ${quote(head)}, ${bytes.length}, ${quote(sha)});
INSERT INTO evidence_shots (evidence, width, height, scheme) VALUES ((SELECT max(id) FROM evidence), 390, 600, 'light');
INSERT INTO review_drafts (repo, pull, head, task, by, kind, path, side, first, last, quote, body) VALUES
${line(3, 3, "Name the unit of this delay: seconds or minutes?")},
${line(10, 11, "Cap the retries here, or a stuck invoice retries for ever.")};
INSERT INTO review_drafts (repo, pull, head, task, by, kind, evidence, x, y, body) VALUES (${quote("example/shop")}, 212, ${quote(head)}, 1, 'me', 'shot', (SELECT max(id) FROM evidence), 0.8, 0.31, 'Say which try failed, not only the count.');
`);
