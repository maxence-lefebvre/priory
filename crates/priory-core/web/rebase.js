// The line "Rebase and resolve conflicts" puts in Say (DESIGN.md, Task detail). It names the pull
// request and its base, and leaves the method to the repository, since some forbid a force-push.

/** The task's open pull requests: every one of its stack, else the one it pins, as another runner posts it. */
export const openPulls = (task) => (task.pull_requests ?? [task.pull_request]).filter((pull) => pull?.state === "open");

/** `#212`, or `other/lib#9` for a pull request outside the task's repository. */
export const pullName = (pull, repo) => `${pull.repo && pull.repo !== repo ? pull.repo : ""}#${pull.number}`;

export const rebaseLine = (pull, repo) => {
  const base = pull.base ?? "the base branch";
  return `Update ${pullName(pull, repo)} to the latest ${pull.base ?? "base branch"} and resolve the conflicts. Rebase, or merge ${base} if this repository forbids force-pushes. Then run the checks again.`;
};

/** The draft with `line` after it on a line of its own, or as it is when it already holds the line. */
export const appendLine = (draft, line) => (draft.includes(line) ? draft : draft.trim() ? `${draft.trimEnd()}\n${line}` : line);

/** The open pull request a say's `text` names, as a resource for a done task to reopen on. */
export const namedPull = (text, pulls, repo) => {
  const pull = pulls.find((each) => new RegExp(`(^|\\s)${pullName(each, repo).replace(/[.\\]/g, "\\$&")}\\b`).test(text));
  return pull ? `github:${pull.repo ?? repo}#${pull.number}` : undefined;
};
