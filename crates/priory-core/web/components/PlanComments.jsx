// A plan part that takes a person's comments, on an open ask that approves it: rendered, where a tap
// on a block selects it, or as its numbered source lines.
import { memo, useEffect, useRef, useState } from "react";
import { lineAnchor, moveSelection, partComments, pickSource, pickSpan, planBlocks, planLines, planName, rowOf, writeComment } from "../asks.js";
import { useStore } from "../hooks/useData.js";
import { NO_DRAFT, discard, draftKey, draftsElsewhere, heldCaret, holdKeys, keepDraft, planDrafts, plansHeldNote, releaseKeys, sent } from "../plandrafts.js";
import { post } from "../session.js";
import { ago } from "../times.js";
import { Icon } from "./Icon.jsx";
import { visible } from "../md.js";
import { Block, useParsed } from "./Md.jsx";
import { Linked, Time } from "./Text.jsx";
import { SEND_KEY, SendKbd, sendKey } from "./SendKey.jsx";

// The focus fell to the body, as it does when the section closes for a new revision.
const away = () => !document.activeElement || document.activeElement === document.body;

const range = (low, high) => (low === high ? `line ${low}` : `lines ${low}-${high}`);
const Range = (low, high) => (low === high ? `Line ${low}` : `Lines ${low}-${high}`);

const Remark = memo(function Remark({ comment, onRemove, busy }) {
  const from = comment.carried ? `From revision ${comment.revision}, ${range(comment.first, comment.last)}. ` : "";
  return (
    <div className={comment.carried ? "remark carried" : "remark"}>
      <span className="meta">{`${from}`}<Time iso={comment.at} />{onRemove && !comment.carried ? <button type="button" className="ghost" aria-disabled={busy ? "true" : "false"} onClick={() => !busy && onRemove(comment.id)}>Delete</button> : null}</span>
      <span className="typed"><Linked text={comment.body} /></span>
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
      <div key={comment.id} className="remark carried"><span className="meta">{`From revision ${comment.revision}, ${range(comment.first, comment.last)}${WHY[comment.why](comment)}:`}</span><s>{comment.quote}</s><span className="typed"><Linked text={comment.body} /></span></div>
    ))}</div>
  );
});

// A button that selects a block's lines for a comment, named by them. It shows only as the block's
// focus ring: a pointer taps the block itself.
const Pick = ({ first, last, on, onPick }) => (
  <button type="button" className="bpick" data-pick={first} aria-pressed={on ? "true" : "false"} aria-label={Range(first, last)} onClick={() => onPick(first, last)} />
);

// A tap lands on the block's own content, not on its comment box or remarks. A tap on a link, a
// control or a text being selected does what it says, and never selects the block.
const tapped = (event) => event.currentTarget.querySelector(":scope > .md")?.contains(event.target) && !event.target.closest("a, button, summary, input, textarea, video") && !getSelection()?.toString();

const RawLines = ({ part, under, low, high, onPick, remarks, composer, list }) => (
  <ol className="plines" ref={list} aria-label={`Lines of ${part.from}`}>{planLines(part).map((text, at) => {
    const line = at + 1;
    const on = low !== null && line >= low && line <= high;
    return (
      <li key={line} className={on ? "on" : ""}>
        <button type="button" className="ln" data-pick={line} aria-pressed={on ? "true" : "false"} aria-label={`Line ${line}`} onClick={() => onPick(line)}>{line}</button>
        <span className={text.startsWith("#") ? "lt h" : "lt"}>{visible(text.replace(/\r$/, ""))}</span>
        {remarks(under.get(line) || [])}
        {line === high ? composer : null}
      </li>
    );
  })}</ol>
);

// A list item and a table row are rows of their own, so a person comments on one decision or one row.
const Rendered = ({ part, parsed, repo, under, low, high, onPick, remarks, composer, list }) => {
  const rows = planBlocks(parsed.tree);
  const held = rows.map(() => []);
  for (const [line, comments] of under) held[rowOf(rows, line)].push(...comments);
  const covers = (first, last) => low !== null && first >= low && last <= high;
  const number = (tr) => {
    const { line } = tr.position.start;
    return { on: covers(line, line), button: <Pick first={line} last={line} on={covers(line, line)} onPick={onPick} /> };
  };
  const tap = (event, row) => {
    if (!tapped(event)) return;
    const tr = event.target.closest("tr[data-line]");
    const line = tr ? Number(tr.dataset.line) : null;
    if (line) onPick(line, line);
    else onPick(row.first, row.last);
  };
  return (
    <ol className="pblocks" ref={list} aria-label={`Blocks of ${part.from}`}>{rows.map((row, at) => {
      const table = row.node.type === "table";
      const on = covers(row.first, row.last);
      return (
        // oxlint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-noninteractive-element-interactions -- the row's Pick button is its keyboard path
        <li key={at} className={on ? "on" : ""} onClick={(event) => tap(event, row)}>
          {table ? null : <Pick first={row.first} last={row.last} on={on} onPick={onPick} />}
          <Block node={row.node} list={row.list} at={row.at} source={parsed.source} repo={repo} number={table ? number : null} flow />
          {remarks(held[at])}
          {low !== null && rowOf(rows, high) === at ? composer : null}
        </li>
      );
    })}</ol>
  );
};

/**
 * A plan part that takes comments, on an open ask that approves it: rendered, where a tap on a block,
 * list item or table row selects its source lines, or with "Source lines" as numbered lines. A part that does not parse, or while it parses, shows its lines.
 */
export const CommentedPart = memo(function CommentedPart({ part, plan, ask, repo = null }) {
  const key = draftKey(ask, part);
  const kept = useStore(planDrafts).get(key) ?? NO_DRAFT;
  const { text: draft, raw } = kept;
  // Lines picked on an earlier revision follow their quote, so a comment never lands on other lines.
  const selected = kept.selected && kept.revision !== ask.revision ? moveSelection(part, { ...kept.selected, quote: kept.quote }) : kept.selected;
  const moved = Boolean(kept.selected) && !selected && draft.trim() !== "";
  const [note, setNote] = useState(null);
  const [busy, setBusy] = useState(false);
  const parsed = useParsed(part.text);
  const { under, resolved } = partComments(plan, part, ask.revision);
  const low = selected ? Math.min(selected.from, selected.to) : null;
  const high = selected ? Math.max(selected.from, selected.to) : null;
  // After Cancel or a sent comment, the focus goes back to the block the comment was on.
  const list = useRef(null);
  const back = useRef(null);
  useEffect(() => {
    if (back.current === null) return;
    list.current?.querySelector(`[data-pick="${back.current}"]`)?.focus({ preventScroll: true });
    back.current = null;
  });
  const send = async (write) => {
    setBusy(true);
    const from = low;
    const why = await writeComment(post, ask, write, ago).catch((error) => `Could not send: ${error.message}.`);
    if (!why && write.anchor) back.current = from;
    setBusy(false);
    setNote(why);
    if (!why && write.anchor) sent(key, write.body);
  };
  const pick = (next, view = raw) => {
    const change = { selected: next, quote: next && lineAnchor(part, next.from, next.to).quote, revision: ask.revision, raw: view };
    // A cancelled comment's words come back on its own lines, and give way on any others.
    const back = kept.cancelled;
    if (back && next) Object.assign(change, { cancelled: null, text: Math.min(next.from, next.to) === back.from && Math.max(next.from, next.to) === back.to ? draft : "" });
    keepDraft(key, change);
    setNote(null);
  };
  // Cancel keeps the words as a draft of these lines, which holds no keys.
  const cancel = () => {
    back.current = low;
    keepDraft(key, { cancelled: draft.trim() ? { from: low, to: high } : null });
    pick(null);
    plansHeldNote.set(false);
  };
  // While the field holds words, a tap keeps its lines and its box: only Cancel or sending ends it.
  const holding = Boolean(selected) && draft.trim() !== "";
  const held = (then) => (...args) => {
    if (holding) document.getElementById(`comment-${part.from}`)?.focus();
    else then(...args);
  };
  const submit = (event) => {
    event.preventDefault();
    if (draft.trim() && !busy) send({ anchor: lineAnchor(part, low, high), body: draft });
  };
  // The field and the note hold the keys typed while the section was closed, and take back the focus.
  const track = (event) => holdKeys(key, [event.target.selectionStart, event.target.selectionEnd, event.target.selectionDirection]);
  const leave = (event) => {
    const node = event.target;
    setTimeout(() => node.isConnected && releaseKeys(key));
  };
  const field = (node) => {
    const caret = heldCaret(key);
    if (!node || !caret || !away()) return;
    node.focus({ preventScroll: true });
    node.setSelectionRange(...caret);
    // Its onFocus read the caret before it was set.
    holdKeys(key, caret);
  };
  const focusNote = (node) => node && heldCaret(key) && away() && node.focus();
  const why = useStore(plansHeldNote);
  const composer = (
    <form className="cform" onSubmit={submit}>
      {why ? <p className="warnline" role="status">Keys wait for this comment. Send it, or cancel it to use them.</p> : null}
      <label htmlFor={`comment-${part.from}`}>{`Comment on ${range(low, high)}`}</label>
      <textarea id={`comment-${part.from}`} rows="2" value={draft} ref={field} onFocus={track} onSelect={track} onBlur={leave} onKeyDown={(event) => { if (sendKey(event)) return; if (event.key === "Escape" && !draft.trim()) { event.preventDefault(); cancel(); } }} onChange={(event) => { keepDraft(key, { text: event.target.value }); track(event); }} />
      <span className="cacts"><button type="button" className="ghost" onClick={cancel}>Cancel</button><button type="submit" className="btn primary" {...SEND_KEY} aria-disabled={busy || !draft.trim() ? "true" : "false"}>Comment<SendKbd /></button></span>
    </form>
  );
  const remarks = (comments) => comments.map((comment) => <Remark key={comment.id} comment={comment} busy={busy} onRemove={(remove) => send({ remove })} />);
  const lines = raw || !parsed;
  const shared = { part, under, low, high, remarks, composer, list };
  return (
    <>
      <p className="note pnote">{`Tap a ${lines ? "line number" : "block"} to comment, another for a range.`}</p>
      {lines
        // A selection made while the plan parses keeps the source lines, so the tree landing never takes the comment box away.
        ? <RawLines {...shared} onPick={held((line) => { const next = pickSource({ selected, raw }, line, !parsed); pick(next.selected, next.raw); })} />
        : <Rendered {...shared} parsed={parsed} repo={repo} onPick={held((first, last) => pick(pickSpan(selected, first, last)))} />}
      {/* oxlint-disable-next-line jsx-a11y/no-noninteractive-element-interactions -- the note holds the focus for its comment's keys, and lets them go once the focus leaves */}
      {moved ? <p className="warnline" role="status" tabIndex="-1" data-plan-keys="" ref={focusNote} onBlur={leave}>{`The lines you chose changed in revision ${ask.revision}. Pick them again to send your comment.`}</p> : null}
      {note ? <p className="warnline" role="status">{note}</p> : null}
      <Resolved comments={resolved} />
      {part.truncated ? <p className="note"><Icon name="file-text" size="s15" /><span>{`Showing the first 64 KB. Read the rest at ${part.path || part.from}.`}</span></p> : null}
    </>
  );
});

/** "Source lines" of a part that parses, on its heading row: the numbered lines in place of its blocks, the same way. */
export const SourceToggle = memo(function SourceToggle({ part, ask }) {
  const key = draftKey(ask, part);
  const { raw } = useStore(planDrafts).get(key) ?? NO_DRAFT;
  const parsed = useParsed(part.text);
  if (!parsed) return null;
  return <button type="button" className="ghost" aria-pressed={raw ? "true" : "false"} onClick={() => keepDraft(key, { raw: !raw })}><Icon name="file-text" size="s15" />Source lines</button>;
});

/**
 * The words of each comment on a part that this revision no longer has: they show nowhere else, and
 * they hold the ask's keys until sent or discarded.
 */
export const GoneDrafts = memo(function GoneDrafts({ ask, paths }) {
  const gone = draftsElsewhere(useStore(planDrafts), ask.id, paths);
  return gone.map(([key, draft]) => {
    const path = key.slice(key.indexOf("\n") + 1);
    return (
      <div key={key} className="gonedraft" role="status">
        <p className="warnline">{`Revision ${ask.revision} no longer has ${path ? planName(path) : "this part"}, so your comment on it was not sent:`}</p>
        <span className="typed"><Linked text={draft.text} /></span>
        <button type="button" className="ghost" onClick={() => discard(key)}>Discard</button>
      </div>
    );
  });
});
