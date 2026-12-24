import { plural } from "./desk.js";

/**
 * A pull request's checks summed up (DESIGN.md, Pull request summary): the worst state, its count
 * as the head ("1 check failing"), the other counts as the rest ("2 passed, 1 skipped"), the failing
 * and running checks to keep open, and the passed and skipped ones to fold behind Show.
 * @param {{ name: string, conclusion: string | null }[] | null | undefined} checks
 */
export function checkSum(checks) {
  if (!checks?.length) return null;
  const of = (/** @type {string} */ state) => checks.filter((check) => checkState(check.conclusion) === state);
  const by = { failed: of("failed"), running: of("running"), passed: of("passed"), skipped: of("skipped") };
  const words = { failed: "failing", running: "running", passed: "passed", skipped: "skipped" };
  const order = /** @type {(keyof typeof by)[]} */ (["failed", "running", "passed", "skipped"]);
  const state = order.find((name) => by[name].length) ?? "skipped";
  const others = order.filter((name) => name !== state && by[name].length).map((name) => `${by[name].length} ${words[name]}`);
  const folded = /** @type {(keyof typeof by)[]} */ (["passed", "skipped"]).filter((name) => by[name].length);
  return {
    state,
    head: `${plural(by[state].length, "check")} ${words[state]}`,
    rest: others.join(", "),
    open: [...by.failed, ...by.running],
    folded: [...by.passed, ...by.skipped],
    show: folded.map((name) => `${by[name].length} ${words[name]}`).join(" and "),
  };
}

/** The tile a check draws by its conclusion: one with none has not finished (DESIGN.md, Pull request summary). @param {string | null} conclusion */
export function checkState(conclusion) {
  if (!conclusion) return "running";
  if (conclusion === "success") return "passed";
  return ["skipped", "neutral"].includes(conclusion) ? "skipped" : "failed";
}

/** A review or check state in plain words: `changes_requested` reads "changes requested", `success` "passed". @param {string | null} state */
export const stateWords = (state) => (state === "success" ? "passed" : String(state ?? "").replaceAll("_", " "));

/** A pull request's page on GitHub, in its own repository `owner/name`. @param {string} repo @param {number} number */
export const pullUrl = (repo, number) => `https://github.com/${repo}/pull/${number}`;

/**
 * A task's `stack` for the views; one pull request keeps the single PR look. Only `latest`, the
 * task's `pull_request`, has known checks.
 * @param {any[] | null | undefined} stack
 * @param {any} [latest]
 * @returns {{ label: string | null, entries: { number: number, url: string, branch: string, base: string, state: string, next: boolean, checks: string | null }[] }}
 */
export function prStack(stack, latest = null) {
  if (!stack || stack.length < 2) return { label: null, entries: [] };
  const next = stack.findIndex((pull) => pull.state === "open");
  const checks = latest?.checks ?? [];
  const failing = checks.filter((/** @type {any} */ check) => check.conclusion && !["success", "skipped", "neutral"].includes(check.conclusion)).length;
  const running = checks.filter((/** @type {any} */ check) => !check.conclusion).length;
  const known = !checks.length ? null
    : failing ? `${failing} of ${plural(checks.length, "check")} failing`
    : running ? `${running} of ${plural(checks.length, "check")} running`
    : plural(checks.length, "check passes", "checks pass");
  return {
    label: `${stack.length} PRs`,
    entries: stack.map((pull, at) => ({
      number: pull.number,
      url: pullUrl(String(pull.pull_request).replace(/^github:/, "").replace(/#\d+$/, ""), pull.number),
      branch: pull.branch,
      base: pull.base,
      state: pull.state,
      next: at === next,
      checks: pull.number === latest?.number ? known : null,
    })),
  };
}
