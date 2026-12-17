// Another runner's task page's actions: those its hold allows, Say while it is kept, and a note
// that its runner applies them when it reads the log (DESIGN.md, Task detail).
import { memo, useEffect } from "react";
import { acts, disarmTask, draft, writeTask } from "../acts.js";
import { remoteActs, remoteId, remoteSent } from "../tasks.js";
import { useStore } from "../hooks/useData.js";
import { Icon } from "./Icon.jsx";
import { TaskActs } from "./TaskActs.jsx";

const RemoteSay = memo(function RemoteSay({ id, generation }) {
  const { busy, drafts } = useStore(acts);
  const text = drafts.get(id) ?? "";
  const submit = (event) => {
    event.preventDefault();
    if (text.trim() && busy === null) writeTask(id, "say", { text: text.trim(), generation });
  };
  return (
    <form className="writeform" onSubmit={submit}>
      <label className="sr" htmlFor="say">Say to the agent</label>
      <textarea id="say" name="text" rows="2" placeholder="Say to the agent" value={text} onChange={(event) => draft(id, event.target.value)} />
      <button type="submit" className="btn primary" aria-disabled={busy === id ? "true" : undefined}>Say</button>
    </form>
  );
});

const TONE = { action: "t-action", warn: "t-warn", quiet: "" };

export const RemoteActs = memo(function RemoteActs({ task }) {
  const id = remoteId(task);
  const armed = useStore(acts).armed;
  const sent = remoteSent(task);
  // A Cancel armed on another runner's task holds for the generation the page shows.
  useEffect(() => {
    if (armed?.task === id && armed.generation !== task.generation) disarmTask();
  }, [armed, id, task.generation]);
  return (
    <>
      <TaskActs task={id} only={remoteActs(task)} generation={task.generation} />
      {task.hold === "kept" ? <RemoteSay id={id} generation={task.generation} /> : null}
      <p className="note acts-note"><Icon name="corner-down-right" size="s15" /><span>{`This task runs on ${task.runner}. An action goes there through the log, and ${task.runner} applies it when it reads it.`}{sent ? <> <span className={TONE[sent.tone]}>{`${sent.text}.`}</span></> : null}</span></p>
    </>
  );
});
