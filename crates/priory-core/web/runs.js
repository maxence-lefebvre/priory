// Where a run opens, and its tokens. No drawing, no IO.
import { taskHref } from "./tasks.js";

/**
 * A run's place: its task's thread, at the run's entry. Another runner's run has no
 * task page here, so it opens Work searched for its key. @param {any} run
 */
export const runHref = (run) => (run.task == null ? taskHref(null, run.key, run.runner) : `/tasks/${run.task}#run-${run.run}`);

/** The run id `/runs/<id>` names, else null. @param {string} href */
export function linkedRun(href) {
  const id = /^\/runs\/(\d+)(?:[?#]|$)/.exec(href)?.[1];
  return id === undefined ? null : Number(id);
}

export { tokenText } from "./costs.js";
