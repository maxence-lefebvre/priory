// A standalone runbook's count, as GET /api/runbooks gives it (docs/design/migration-progress.md):
// the answer, the bar's parts and their key, when it was counted, and a failed newest run in words.
import { ago, clock } from "./times.js";

const PARTS = [
  ["merged", "merged"],
  ["in_pull_request", "in a pull request"],
  ["left", "left"],
  ["set_aside", "set aside"],
];

/** `count` as the runbook's header draws it, or null when no count ran. */
export function countView(count) {
  if (!count) return null;
  const failed = count.failed ? failure(count) : null;
  if (count.total == null) return { answer: null, parts: [], counted: null, failed };
  // A unit set aside on purpose is out of the answer, so it never looks forgotten.
  const shown = count.total - count.set_aside;
  const unit = shown === 1 ? count.unit : count.units;
  const parts = PARTS.map(([part, words]) => ({ part, n: count[part], words: `${count[part]} ${words}` }))
    .filter(({ part, n }) => n > 0 || part !== "set_aside");
  return {
    answer: { merged: count.merged, rest: `of ${shown} ${unit} merged` },
    parts,
    counted: failed ? null : `Counted at ${clock(count.started)} on ${count.branch} `,
    commit: String(count.commit ?? "").slice(0, 7),
    ago: ago(count.started),
    failed,
  };
}

/** The box over a count whose newest run failed: when, why, and how old the numbers under it are. */
function failure(count) {
  const { started, reason } = count.failed;
  const from = count.started ? `These numbers are from ${clock(count.started)}, ${ago(count.started)}.` : "No count has worked yet.";
  return { head: `The count at ${clock(started)} failed.`, why: `${reason} ${from}` };
}

const WORDS = { stopped: "Stopped", yours: "Your turn", running: "Running", next: "Next", done: "Done", unknown: "" };

/** `owner/name#7` as the page names it, `name#7`. */
const short = (subject) => String(subject).replace(/^github:/, "").split("/").pop();
const url = (subject) => {
  const [repo, number] = String(subject).replace(/^github:/, "").split("#");
  return `https://github.com/${repo}/pull/${number}`;
};
const pr = (subject, href = url(subject)) => ({ text: short(subject), href });

/**
 * What blocks group `group` or what runs in it, as parts of one sentence: text, and pull requests
 * with their link. A stack links to its top, never to GitHub's page of the stack.
 */
function line(group, units) {
  const stacks = group.stacks ?? [];
  const tasks = group.tasks ?? [];
  const stopper = tasks.find((task) => task.stops);
  const stack = (pick) => stacks.find((one) => pick(one.status ?? ""));
  const size = (one) => one.pull_requests.length;
  const topOf = (one) => pr(one.top, one.url);
  switch (group.state) {
    case "unknown":
      return [{ text: `${units[0].toUpperCase()}${units.slice(1)} the map gives no group show here, so a gap is seen.` }];
    case "done":
      return [{ text: `All ${group.merged} merged.` }];
    case "stopped": {
      const red = stack((status) => status.endsWith("failing"));
      if (red) {
        const head = [pr(red.pull_requests[0]), { text: ` ${red.status}.` }];
        return size(red) > 1 ? [...head, { text: ` Its stack of ${size(red)} waits, top ` }, topOf(red), { text: "." }] : head;
      }
      if (!stopper) return [];
      const what = stopper.state === "blocked" ? "is blocked" : "failed";
      const head = [{ text: `${stopper.key} ${what}${stopper.step ? ` at ${stopper.step}` : ""} ${ago(stopper.since)}.` }];
      const waiting = stacks.find((one) => one.status !== "merged" && one.status !== "closed");
      if (!waiting) return head;
      return size(waiting) > 1 ? [...head, { text: ` Its stack of ${size(waiting)} waits, top ` }, topOf(waiting), { text: "." }]
        : [...head, { text: " " }, topOf(waiting), { text: " waits." }];
    }
    case "yours": {
      const ready = stack((status) => status.startsWith("ready to"));
      if (!ready) {
        const asking = tasks.find((task) => task.role === "yours");
        return asking ? [{ text: `${asking.key} waits on you.` }] : [];
      }
      const words = [topOf(ready), { text: ` is ${ready.status}` }];
      return [...words, { text: size(ready) > 1 ? `, top of a stack of ${size(ready)}.` : "." }];
    }
    case "running": {
      const ci = stack((status) => status === "CI running");
      if (ci) return [pr(ci.pull_requests[0]), { text: " CI running." }];
      const draft = stack((status) => status === "draft");
      return draft ? [topOf(draft), { text: " is a draft." }] : [];
    }
    default: {
      const draft = stack((status) => status === "draft");
      if (draft) return [topOf(draft), { text: " is a draft." }];
      return [{ text: tasks.length ? "No task now." : "No task yet." }];
    }
  }
}

const DOING = { running: (task) => `at ${task.step ?? "its step"}`, yours: () => "waits on you", held: () => "is held", waiting: (task) => `is ${task.state}` };

/** Who works on group `group`: its first task that works, what it does, and where it runs. */
function who(group) {
  const tasks = group.tasks ?? [];
  const working = tasks.find((task) => DOING[task.role]);
  if (working) return `${working.key} ${DOING[working.role](working)}${working.runner ? `, on ${working.runner}` : ""}`;
  return group.state === "stopped" ? "No other task works on it" : null;
}

/**
 * The count's groups as the page draws them, in the server's order, stuck ones first and No group
 * last, with the banner for the first stopped one. On a failed count the numbers are old and the
 * states live, so the head says so and the bars turn grey.
 */
export function groupsView(count) {
  const groups = count?.groups ?? [];
  if (!groups.length) return null;
  const units = count.units ?? "units";
  const rows = groups.map((group, index) => {
    const shown = group.total - (group.set_aside?.length ?? 0);
    const aside = group.set_aside?.length ?? 0;
    return {
      key: group.key,
      title: group.title,
      state: group.state === "unknown" ? "unknown" : group.state,
      word: WORDS[group.state] ?? group.state,
      number: group.state === "unknown" ? "?" : index + 1,
      numbers: group.state === "unknown" ? String(group.total) : `${group.merged} of ${shown}`,
      merged: group.merged,
      in_pull_request: group.in_pull_request,
      left: group.left,
      aside: aside ? `${aside} set aside` : null,
      parts: PARTS.map(([part]) => ({ part, n: part === "set_aside" ? aside : group[part] })).filter(({ n }) => n > 0),
      line: line(group, units),
      who: who(group),
    };
  });
  const stopped = rows.filter((row) => row.state === "stopped");
  const named = rows.filter((row) => row.state !== "unknown").length;
  const failed = Boolean(count.failed);
  return {
    head: failed ? `Counts from ${clock(count.started)}, states live` : `${named}, stuck and your turn first`,
    failed,
    rows,
    banner: stopped.length ? { key: stopped[0].key, head: `${stopped[0].title} is stopped.`, line: stopped[0].line, more: stopped.length > 1 ? `and ${stopped.length - 1} more stuck` : null } : null,
  };
}
