// "Rebase and resolve conflicts": it puts the line in Say after any draft and moves the focus there,
// and sends nothing (DESIGN.md, Task detail). On a blocked task it sends the line and resumes the
// task instead, since a say alone would wait there. The review's end gives it `onPrefill`, which
// takes the line instead, for the answer the person still sends.
import { memo } from "react";
import { acts, draft, writeTask } from "../acts.js";
import { appendLine, pullName, rebaseLine } from "../rebase.js";

/** For the say field of task `id`; `named` puts the pull request in the label when the task has several. */
export const Rebase = memo(function Rebase({ id, pull, repo, named, blocked, onPrefill }) {
  const press = () => {
    if (onPrefill) return onPrefill(rebaseLine(pull, repo));
    // The server queues the line once, so a second tap while the run has not taken it adds nothing.
    if (blocked) return acts.get().busy === id ? undefined : writeTask(id, "say", { text: rebaseLine(pull, repo), resume: true });
    const text = appendLine(acts.get().drafts.get(id) ?? "", rebaseLine(pull, repo));
    draft(id, text);
    const say = document.getElementById("say");
    say?.focus();
    requestAnimationFrame(() => say?.setSelectionRange(text.length, text.length));
  };
  return <button type="button" className="btn secondary act rebase" onClick={press}>{named ? `Rebase ${pullName(pull, repo)} and resolve conflicts` : "Rebase and resolve conflicts"}</button>;
});
