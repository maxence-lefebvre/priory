// "Rebase and resolve conflicts": it puts the line in Say after any draft and moves the focus there,
// and sends nothing (DESIGN.md, Task detail).
import { memo } from "react";
import { acts, draft } from "../acts.js";
import { appendLine, pullName, rebaseLine } from "../rebase.js";

/** For the say field of task `id`; `named` puts the pull request in the label when the task has several. */
export const Rebase = memo(function Rebase({ id, pull, repo, named }) {
  const press = () => {
    const text = appendLine(acts.get().drafts.get(id) ?? "", rebaseLine(pull, repo));
    draft(id, text);
    const say = document.getElementById("say");
    say?.focus();
    requestAnimationFrame(() => say?.setSelectionRange(text.length, text.length));
  };
  return <button type="button" className="btn secondary act rebase" onClick={press}>{named ? `Rebase ${pullName(pull, repo)} and resolve conflicts` : "Rebase and resolve conflicts"}</button>;
});
