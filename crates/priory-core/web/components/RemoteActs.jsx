// Say, and another runner's task page's actions: those its hold allows, Say while it is kept and its runner
// takes a say, and a note once an act is on its way, or while its runner is away (DESIGN.md, Task detail).
import { memo, useEffect, useLayoutEffect, useRef } from "react";
import { acts, disarmTask, draft, writeTask } from "../acts.js";
import { namedPull } from "../rebase.js";
import { remoteActs, remoteId, remoteNote, sayId } from "../tasks.js";
import { age } from "../times.js";
import { useStore } from "../hooks/useData.js";
import { useMinute } from "../hooks/useScreen.js";
import { Icon } from "./Icon.jsx";
import { TaskActs } from "./TaskActs.jsx";
import { SEND_KEY, SendKbd, sendKey } from "./SendKey.jsx";

/**
 * Say to the agent of task `id`, here or on another runner, whose `generation` the write carries. A done
 * task's say reopens it on the one of its open `pulls` the text names. React keeps the textarea across refreshes.
 */
export const Say = memo(function Say({ id, generation, pulls, repo, label }) {
  const { busy, drafts } = useStore(acts);
  const text = drafts.get(id) ?? "";
  const field = useRef(null);
  // Without field-sizing, one row per line of text, measured at the 22 px line under 20 px of padding.
  useLayoutEffect(() => {
    const box = field.current;
    if (!box || CSS.supports("field-sizing", "content")) return;
    box.rows = 1;
    box.rows = Math.max(1, Math.round((box.scrollHeight - 20) / 22));
  }, [text]);
  const submit = (event) => {
    event.preventDefault();
    if (text.trim() && busy === null) writeTask(id, "say", { text: text.trim(), generation, pull_request: pulls && namedPull(text, pulls, repo) });
  };
  return (
    <form className="writeform say" onSubmit={submit}>
      <label className={label ? "saylabel" : "sr"} htmlFor="say">{label ?? "Say to the agent"}</label>
      <textarea id="say" ref={field} name="text" rows="1" placeholder="Say to the agent" value={text} onKeyDown={sendKey} onChange={(event) => draft(id, event.target.value)} />
      <button type="submit" className="btn primary" {...SEND_KEY} aria-disabled={busy === id ? "true" : undefined}>Say<SendKbd /></button>
    </form>
  );
});

const TONE = { action: "t-action", warn: "t-warn", quiet: "" };

/** `say` false leaves Say to the page, which draws it elsewhere. `only` names the acts it draws, by default all of the task's. */
export const RemoteActs = memo(function RemoteActs({ task, say = true, only }) {
  const id = remoteId(task);
  const armed = useStore(acts).armed;
  useMinute();
  const note = remoteNote(task, age);
  // A Cancel armed on another runner's task holds for the generation the page shows.
  useEffect(() => {
    if (armed?.task === id && armed.generation !== task.generation) disarmTask();
  }, [armed, id, task.generation]);
  return (
    <>
      <TaskActs task={id} only={only ?? remoteActs(task)} generation={task.generation} />
      {say && sayId(task) != null ? <Say id={id} generation={task.generation} /> : null}
      {note ? <p className="note acts-note" role="status"><Icon name="corner-down-right" size="s15" /><span className={TONE[note.tone]}>{`${note.text}.`}</span></p> : null}
    </>
  );
});
