import { plural } from "./desk.js";

/** The word each check state reads as, on a row and after its count ("2 checks cancelled"). */
export const CHECK_WORDS = { failed: "failed", rerun: "cancelled", running: "running", passed: "passed", skipped: "skipped" };

/**
 * A pull request's checks summed up (DESIGN.md, Pull request summary): the worst state, its count
 * as the head ("1 check failing"), the other counts as the rest ("2 passed, 1 skipped"), the failing,
 * cancelled and running checks to keep open, the passed and skipped ones to fold behind Show, and
 * the note on cancelled checks once all ended with none failed: a rerun when GitHub said why each
 * was cancelled, else a look at their logs, as a job that ran out of time is cancelled too.
 * @param {{ name: string, conclusion: string | null, explained?: boolean }[] | null | undefined} checks
 * @param {boolean | null} [ended] whether no check still runs at the head
 */
export function checkSum(checks, ended = true) {
  if (!checks?.length) return null;
  const of = (/** @type {string} */ state) => checks.filter((check) => checkState(check.conclusion) === state);
  const by = { failed: of("failed"), rerun: of("rerun"), running: of("running"), passed: of("passed"), skipped: of("skipped") };
  const words = { ...CHECK_WORDS, failed: "failing" };
  const order = /** @type {(keyof typeof by)[]} */ (["failed", "rerun", "running", "passed", "skipped"]);
  const state = order.find((name) => by[name].length) ?? "skipped";
  const others = order.filter((name) => name !== state && by[name].length).map((name) => `${by[name].length} ${words[name]}`);
  const folded = /** @type {(keyof typeof by)[]} */ (["passed", "skipped"]).filter((name) => by[name].length);
  const one = by.rerun.length === 1;
  const it = one ? "it" : "them";
  return {
    state,
    head: `${plural(by[state].length, "check")} ${words[state]}`,
    rest: others.join(", "),
    open: [...by.failed, ...by.rerun, ...by.running],
    folded: [...by.passed, ...by.skipped],
    show: folded.map((name) => `${by[name].length} ${words[name]}`).join(" and "),
    note: !by.rerun.length || by.failed.length || ended !== true ? null
      : by.rerun.every((check) => check.explained)
        ? `Cancelled, and no run replaced ${it}: rerun ${it} on this head. No code failed.`
        : `Cancelled, and GitHub did not say why: read ${one ? "its log" : "their logs"} first, as a job that runs out of time is cancelled too.`,
  };
}

/**
 * The tile a check draws by its conclusion: one with none has not finished, and a cancelled one
 * needs a rerun, not a fix (DESIGN.md, Pull request summary).
 * @param {string | null} conclusion
 */
export function checkState(conclusion) {
  if (!conclusion) return "running";
  if (conclusion === "success") return "passed";
  if (conclusion === "cancelled") return "rerun";
  return ["skipped", "neutral"].includes(conclusion) ? "skipped" : "failed";
}

/** The word a check's row reads: its state's, and "timed out" for one that ran out of time. @param {{ conclusion: string | null }} check */
export const checkWord = (check) => (check.conclusion === "timed_out" ? "timed out" : CHECK_WORDS[checkState(check.conclusion)]);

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
  const count = (/** @type {string} */ state) => checks.filter((/** @type {any} */ check) => checkState(check.conclusion) === state).length;
  const [failing, cancelled, running] = [count("failed"), count("rerun"), count("running")];
  const known = !checks.length ? null
    : failing ? `${failing} of ${plural(checks.length, "check")} failing`
    : cancelled ? `${cancelled} of ${plural(checks.length, "check")} cancelled`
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
