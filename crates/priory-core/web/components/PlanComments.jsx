// A plan part as numbered lines that take a person's comments, on an open ask that approves it.
import { memo, useState } from "react";
import { lineAnchor, partComments, pickLine, planLines, planName, writeComment } from "../asks.js";
import { post } from "../session.js";
import { ago } from "../times.js";
import { Icon } from "./Icon.jsx";
import { Time } from "./Text.jsx";

const range = (low, high) => (low === high ? `line ${low}` : `lines ${low}-${high}`);

const Remark = memo(function Remark({ comment, onRemove, busy }) {
  const from = comment.carried ? `From revision ${comment.revision}, ${range(comment.first, comment.last)}. ` : "";
  return (
    <div className={comment.carried ? "remark carried" : "remark"}>
      <span className="meta">{`${from}`}<Time iso={comment.at} />{onRemove && !comment.carried ? <button type="button" className="ghost" aria-disabled={busy ? "true" : "false"} onClick={() => !busy && onRemove(comment.id)}>Delete</button> : null}</span>
      <span>{comment.body}</span>
    </div>
  );
});

const WHY = {
  gone: () => "",
  repeated: () => ", whose text now repeats",
  lost: (comment) => ` of ${comment.file ? planName(comment.file) : "the result's summary"}`,
};

/** Earlier comments the plan no longer places, muted, each with its quote struck through. */
export const Resolved = memo(function Resolved({ comments }) {
  if (!comments.length) return null;
  const why = comments.some((comment) => comment.why === "repeated") ? "their lines are gone or now repeat" : "their lines are no longer in the plan";
  return (
    <div className="resolved"><p className="meta">{`Resolved, ${comments.length}: ${why}.`}</p>{comments.map((comment) => (
      <div key={comment.id} className="remark carried"><span className="meta">{`From revision ${comment.revision}, ${range(comment.first, comment.last)}${WHY[comment.why](comment)}:`}</span><s>{comment.quote}</s><span>{comment.body}</span></div>
    ))}</div>
  );
});

/** A plan part as numbered lines that take comments, on an open ask that approves it. */
export const CommentedPart = memo(function CommentedPart({ part, plan, ask }) {
  const [selected, setSelected] = useState(null);
  const [draft, setDraft] = useState("");
  const [note, setNote] = useState(null);
  const [busy, setBusy] = useState(false);
  const { under, resolved } = partComments(plan, part, ask.revision);
  const low = selected && Math.min(selected.from, selected.to);
  const high = selected && Math.max(selected.from, selected.to);
  const send = async (write) => {
    setBusy(true);
    const why = await writeComment(post, ask, write, ago).catch((error) => `Could not send: ${error.message}.`);
    setBusy(false);
    setNote(why);
    if (!why && write.anchor) {
      setSelected(null);
      setDraft("");
    }
  };
  const submit = (event) => {
    event.preventDefault();
    if (draft.trim() && !busy) send({ anchor: lineAnchor(part, low, high), body: draft });
  };
  const composer = (
    <form className="cform" onSubmit={submit}>
      <label htmlFor={`comment-${part.from}`}>{`Comment on ${range(low, high)}`}</label>
      <textarea id={`comment-${part.from}`} rows="2" value={draft} onChange={(event) => setDraft(event.target.value)} />
      <span className="cacts"><button type="button" className="ghost" onClick={() => setSelected(null)}>Cancel</button><button type="submit" className="btn primary" aria-disabled={busy || !draft.trim() ? "true" : "false"}>Comment</button></span>
    </form>
  );
  return (
    <>
      <p className="note">{`Tap a line number to comment on it, and another to take in a range. Comments go with your answer to revision ${ask.revision}.`}</p>
      <ol className="plines" aria-label={`Lines of ${part.from}`}>{planLines(part).map((text, at) => {
        const line = at + 1;
        const on = Boolean(selected) && line >= low && line <= high;
        return (
          <li key={line} className={on ? "on" : ""}>
            <button type="button" className="ln" aria-pressed={on ? "true" : "false"} aria-label={`Line ${line}`} onClick={() => { setSelected(pickLine(selected, line)); setNote(null); }}>{line}</button>
            <span className={text.startsWith("#") ? "lt h" : "lt"}>{text}</span>
            {(under.get(line) || []).map((comment) => <Remark key={comment.id} comment={comment} busy={busy} onRemove={(remove) => send({ remove })} />)}
            {line === high ? composer : null}
          </li>
        );
      })}</ol>
      {note ? <p className="warnline" role="status">{note}</p> : null}
      <Resolved comments={resolved} />
      {part.truncated ? <p className="note"><Icon name="file-text" size="s15" /><span>{`Showing the first 64 KB. Read the rest at ${part.path || part.from}.`}</span></p> : null}
    </>
  );
});

