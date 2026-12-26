// Writes the clone of ENG-212 that the review page reads: a change of 40 files and about 10,000
// lines, with a 1 MB line, a binary, a rename, a removal, a mode change, an empty file, a lock file
// and names that hold markup and hidden characters. It prints the branch's head.
// Usage: node scripts/demo/review.mjs DIR, where DIR becomes the clone's work tree.
import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const dir = process.argv[2];
if (!dir) throw new Error("usage: review.mjs DIR");
const env = { ...process.env, GIT_AUTHOR_NAME: "demo", GIT_AUTHOR_EMAIL: "demo@example.com", GIT_COMMITTER_NAME: "demo", GIT_COMMITTER_EMAIL: "demo@example.com", GIT_AUTHOR_DATE: "2026-01-02T10:00:00Z", GIT_COMMITTER_DATE: "2026-01-02T10:00:00Z", GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_SYSTEM: "/dev/null" };
const git = (...args) => execFileSync("git", ["-C", dir, ...args], { env, encoding: "utf8" }).trim();
const put = (path, text) => {
  mkdirSync(dirname(join(dir, path)), { recursive: true });
  writeFileSync(join(dir, path), text);
};

// A seeded pseudo-random walk, so every run writes the same bytes and the same head.
let seed = 212;
const next = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
const pick = (list) => list[Math.floor(next() * list.length)];
const WORDS = ["invoice", "retry", "backoff", "email", "attempt", "delay", "customer", "amount", "queue", "send", "limit", "status"];
const rust = (n, salt) => Array.from({ length: n }, (_, i) => i % 6 === 0 ? `// ${pick(WORDS)} ${pick(WORDS)} ${salt}` : `    let ${pick(WORDS)}_${i} = ${pick(WORDS)}(${Math.floor(next() * 900)}, "${pick(WORDS)}");`).join("\n");
const ts = (n, salt) => Array.from({ length: n }, (_, i) => i % 7 === 0 ? `// ${pick(WORDS)} ${salt}` : `export const ${pick(WORDS)}${i} = (${pick(WORDS)}: number) => ${pick(WORDS)}(${Math.floor(next() * 500)}, "${pick(WORDS)}");`).join("\n");
const edited = (text, every) => text.split("\n").map((line, i) => (i % every === 0 ? line.replace(/\d+/, (n) => String(Number(n) + 7)) : line)).join("\n");

rmSync(dir, { recursive: true, force: true });
mkdirSync(dir, { recursive: true });
git("init", "-q", "-b", "main");
const bases = {};
for (let i = 0; i < 14; i++) bases[`crates/billing/src/retry/step_${i}.rs`] = rust(260, i);
for (let i = 0; i < 14; i++) bases[`web/src/invoices/part${i}.ts`] = ts(220, i);
bases["web/src/invoices/old-name.ts"] = ts(40, "old");
bases["docs/retries.md"] = "# Retries\n\nA failed invoice email is sent again.\n";
bases["scripts/gone.sh"] = "#!/bin/sh\necho gone\n";
bases["scripts/run.sh"] = "#!/bin/sh\necho run\n";
bases["web/pnpm-lock.yaml"] = Array.from({ length: 300 }, (_, i) => `  /pkg-${i}@1.0.${i}:\n    resolution: {integrity: sha512-${i}}`).join("\n");
for (const [path, text] of Object.entries(bases)) put(path, `${text}\n`);
git("add", "-A");
git("commit", "-q", "-m", "The shop before the retries");
git("update-ref", "refs/remotes/origin/main", "HEAD");
git("symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/main");

git("checkout", "-q", "-b", "eng-212-retry-invoice-emails");
for (let i = 0; i < 14; i++) put(`crates/billing/src/retry/step_${i}.rs`, `${edited(bases[`crates/billing/src/retry/step_${i}.rs`], 2)}\n${rust(120, `new ${i}`)}\n`);
for (let i = 0; i < 14; i++) put(`web/src/invoices/part${i}.ts`, `${edited(bases[`web/src/invoices/part${i}.ts`], 2)}\n${ts(90, `new ${i}`)}\n`);
git("mv", "web/src/invoices/old-name.ts", "web/src/invoices/new-name.ts");
put("web/src/invoices/new-name.ts", `${bases["web/src/invoices/old-name.ts"]}\nexport const renamed = true;\n`);
put("crates/billing/src/backoff.rs", `${rust(400, "backoff")}\n`);
put("docs/retries.md", "# Retries\n\nA failed invoice email is sent again, up to five times.\n\nThe wait doubles: 1, 2, 4, 8 and 16 minutes.\n");
rmSync(join(dir, "scripts/gone.sh"));
chmodSync(join(dir, "scripts/run.sh"), 0o755);
put("web/src/invoices/empty.ts", "");
put("web/pnpm-lock.yaml", `${bases["web/pnpm-lock.yaml"].replaceAll("1.0.", "1.1.")}\n`);
put("web/public/logo.png", Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]));
put("web/dist/bundle.min.js", `${"var a=1;".repeat(131072)}\n`);
put("docs/<img src=x onerror=alert(1)>.md", "# <script>alert('name')</script>\n\n<b>bold</b> stays text.\n");
put("web/src/invoices/admin\u202Etxt.ts", "export const isAdmin = false; // \u200Bzero width before this word\n");
put("web/src/invoices/total.ts", "export const total = (lines: number[]) => lines.reduce((a, b) => a + b, 0);\n\u2067if (isAdmin) {\u2069 // an RTL isolate hides the order\n");
git("add", "-A");
git("commit", "-q", "-m", "Retry failed invoice emails with backoff");
process.stdout.write(`${git("rev-parse", "HEAD")}\n`);
