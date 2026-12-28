// The demo's `gh`: it answers the pull requests the review page reads, #212 of a task and #215 of
// a teammate, and keeps each review the page sends in DIR/gh/reviews.jsonl, so nothing reaches the
// real GitHub. Every other call fails, as with no GitHub at all.
// Usage: node scripts/demo/gh.mjs DIR gh-arguments...
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

const [dir, ...args] = process.argv.slice(2);
const LOGIN = "demo-reviewer";
const kept = join(dir, "gh", "reviews.jsonl");
const say = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const refuse = () => {
  process.stderr.write(`the demo has no GitHub: gh ${args.join(" ")}\n`);
  process.exit(1);
};
const posted = () => (existsSync(kept) ? readFileSync(kept, "utf8").split("\n").filter(Boolean).map((line) => JSON.parse(line)) : []);

const [verb, path = ""] = args;
if (verb !== "api") refuse();
const pull = /^repos\/example\/shop\/pulls\/(212|215)$/.exec(path);
const reviews = /^repos\/example\/shop\/pulls\/215\/reviews(\?.*)?$/.exec(path);
if (pull) process.stdout.write(readFileSync(join(dir, "bin", `pull-${pull[1]}.json`)));
else if (path === "user") say({ login: LOGIN });
else if (path === "graphql" && args.some((one) => one.includes("isInMergeQueue"))) {
  say({ data: { repository: { isArchived: false, viewerPermission: "WRITE", pullRequest: { autoMergeRequest: null, isInMergeQueue: false, locked: false } } } });
} else if (reviews && !reviews[1]) {
  // A post: its body comes on stdin, as `gh api --input -` sends it.
  const body = JSON.parse(readFileSync(0, "utf8"));
  const id = 900 + posted().length + 1;
  const review = { id, body: body.body ?? "", event: body.event ?? "COMMENT", comments: body.comments ?? [], user: { login: LOGIN }, html_url: `https://github.com/example/shop/pull/215#pullrequestreview-${id}` };
  appendFileSync(kept, `${JSON.stringify(review)}\n`);
  say(review);
} else if (reviews) say(reviews[1].includes("page=1") ? posted() : []);
else refuse();
