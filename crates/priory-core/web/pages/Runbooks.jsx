// Runbooks (DESIGN.md, Runbooks page): what is left to ship each going batch, and each runbook that
// belongs to no batch, with the New runbook form, each row's menu, the step panel, notes, Close, and
// Talk to the task that opened one. Titles come from issues and pull requests, so each is a text
// child, never HTML or Markdown.
import { BackTop } from "../components/PhonePage.jsx";
import { memo, useEffect, useRef, useState } from "react";
import { adding, changeAdd, openAdd } from "../components/AddSheet.jsx";
import { Countdown } from "../components/Countdown.jsx";
import { Icon } from "../components/Icon.jsx";
import { Rung, Segments } from "../components/Ladder.jsx";
import { TitleBar } from "../components/TitleBar.jsx";
import { bookRung, ladderWords } from "../ladder.js";
import { openKeys } from "../components/KeysSheet.jsx";
import { PageState } from "../components/PageState.jsx";
import { RunbookCount } from "../components/RunbookCount.jsx";
import { RunbookGroups } from "../components/RunbookGroups.jsx";
import { Time } from "../components/Text.jsx";
import { clock, date, today } from "../times.js";
import { useStore } from "../hooks/useData.js";
import { useKeptFocus } from "../hooks/useKeptFocus.js";
import { useRunbooks } from "../hooks/useRunbooks.js";
import { useSelectedInView } from "../hooks/useSelectedInView.js";
import { armedFor, closeRunbook, closing, drawnNotes, drawnSteps, edits, gateStep, moveBody, moveStep, noteOf, openNew, opening, pickKey, previewWords, removeNote, removeStep, seen, shellQuote, startable, startRunbook, toggleMenu, typeDraft } from "../runbookedits.js";
import { forms, openForm, openStep, sendNote, typeNote } from "../runbookform.js";
import { cursor, cursorOf, showRunbook } from "../runbookkeys.js";
import { go } from "../router.js";
import { addressed, filtered, isReady, named, picked, prName, prWords, rowId, shownStatus, totals } from "../runbooks.js";
import { session } from "../session.js";
import { listClass, usePlace } from "./place.js";
import { once, refocus, StepSide } from "./RunbookStep.jsx";
import { SEND_KEY, SendKbd, sendKey } from "../components/SendKey.jsx";

/** Each step's rung state and word, as the step's row shows its status; a closed step counts for nothing. */
const rungsOf = (steps) => steps.map((step) => ({ ...bookRung(shownStatus(step)), counted: step.status !== "closed" }));

// A form the person typed in stays open in place of what they pressed: the focus goes to it.
const toForm = (opened) => {
  if (!opened) document.getElementById("rbside-title")?.focus();
};

export const Runbooks = memo(function Runbooks() {
  const { size, href } = usePlace();
  const read = useRunbooks();
  const { newing, side } = useStore(edits);
  const { drafts } = useStore(forms);
  // A runbook the person closed leaves the tabs as they press, before this machine folds it.
  const runbooks = (read.data?.runbooks ?? []).filter((runbook) => !closing(named(runbook).id));
  useEffect(() => {
    if (read.data) seen(read.data);
  }, [read.data]);
  // An address that names a runbook the list lacks shows none of the others: it is opening, a write
  // to it says why it is not here, or there is no such runbook.
  const id = addressed(href);
  const listed = !id || runbooks.some((runbook) => named(runbook).id === id);
  const starting = listed ? null : opening(id);
  const said = listed ? null : noteOf(id);
  const shut = !listed && !said && closing(id);
  const unknown = read.data && !listed && !starting && !said && !shut;
  const shown = listed ? picked(runbooks, href) : null;
  // One place in the tree for the form, so it keeps its element and focus as the first runbook lands.
  const form = read.data && (newing || (!runbooks.length && !starting && !said));
  const page = useRef(null);
  useKeptFocus(page);
  const tabs = runbooks.map((runbook) => named(runbook).id).join(" ");
  const tablist = useRef(null);
  useSelectedInView(tablist, `${tabs} ${!form && shown ? named(shown).id : ""}`);
  useEffect(() => showRunbook({ tabs: tabs.split(" ") }), [tabs]);
  useEffect(() => () => showRunbook(null), []);
  const book = shown && !form ? named(shown) : null;
  const order = book ? drawnSteps(book.id, shown.steps) : [];
  const step = book && side?.runbook === book.id && order.some((each) => each.id === side.step);
  const open = size !== "compact" && book && (drafts[book.id] || step);
  return (
    <div ref={page} className={`${listClass(size, "list page")} rbpage${open ? " rbopen" : ""}`}>
      {size === "compact" ? <BackTop href="/work" label="Work" /> : null}
      <TitleBar title="Runbooks" back={size === "compact" ? null : { href: "/work", label: "Work" }}>{runbooks.length ? <span className="meta">{totals(runbooks)}</span> : null}</TitleBar>
      <div className="scroll">
        <Status read={read} />
        <div className={runbooks.length ? "rbcols" : undefined}>
          {runbooks.length ? (
            <div className="rbtabs">
              <div role="tablist" aria-label="Runbooks" aria-orientation="vertical" ref={tablist}>
                {runbooks.map((runbook) => {
                  const { id: tab, title } = named(runbook);
                  const rungs = rungsOf(runbook.steps);
                  const { done, total } = ladderWords(rungs);
                  return (
                    <a key={tab} role="tab" href={`/work/runbooks/${tab}`} aria-selected={!form && runbook === shown} onClick={() => openNew(false)}>
                      <span className="tname">{title}</span><span className="rbdone"><Segments rungs={rungs} /><span className="num">{`${done} of ${total} steps done`}</span></span>
                    </a>
                  );
                })}
              </div>
              <button type="button" id="rb-new" className="btn secondary" aria-expanded={form ? "true" : "false"} onClick={() => openNew(!form)}><Icon name="plus" size="s15" /><span>New runbook</span></button>
            </div>
          ) : null}
          <div className="rbmain">
            {said ? <p className="note" role="status">{said}</p> : null}
            {!said && starting ? <p className="rbopening" role="status">{`Opening ${starting.title}…`}</p> : null}
            {unknown ? <p className="rbopening" role="status">{`There is no runbook ${id} here.`}</p> : null}
            {shut ? <p className="rbopening" role="status">{`Closing runbook:${id}…`}</p> : null}
            {form ? <NewRunbook cancel={runbooks.length ? () => openNew(false) : null} /> : null}
            {book ? <Runbook key={book.id} runbook={shown} order={order} picked={open && step ? side.step : null} compact={size === "compact"} /> : null}
          </div>
        </div>
      </div>
      {book && size !== "compact" ? <RunbookKeys /> : null}
      {book ? <StepSide at={book.id} title={book.title} order={order} compact={size === "compact"} /> : null}
    </div>
  );
});

/** The keys of a runbook, at the foot of a wide screen. */
const RunbookKeys = memo(function RunbookKeys() {
  return (
    <div className="keys">
      <span><kbd>J</kbd><kbd>K</kbd>move</span><span><kbd>A</kbd>add</span><span><kbd>E</kbd>edit</span><span><kbd>X</kbd>done</span>
      <span><kbd>Shift</kbd><kbd>J</kbd><kbd>K</kbd>reorder</span><span><kbd>M</kbd>menu</span><span><kbd>/</kbd>filter</span>
      <button type="button" data-action="keys-open" aria-haspopup="dialog" aria-keyshortcuts="?" onClick={openKeys}><kbd>?</kbd>all keys</button>
    </div>
  );
});

/** What the read says before its runbooks: the page's skeleton or its error until the first read lands, then whether it is stale. */
const Status = memo(function Status({ read }) {
  const { failed } = useStore(session);
  if (!read.data) return <PageState what="the runbooks" error={read.error} onRetry={() => read.refetch()} />;
  if (!failed && !read.error) return null;
  const at = read.dataUpdatedAt ? new Date(read.dataUpdatedAt).toISOString() : null;
  return <p className="stale" role="status">Reconnecting.{at ? <> Last update <Time iso={at} />.</> : null}</p>;
});

const NOT_READ = "No step in this list. Paste a pull request link, owner/name#12 or #12, one per line.";

/** The New runbook form: the empty page's, or the one New runbook opens over a runbook. */
const NewRunbook = memo(function NewRunbook({ cancel }) {
  const state = useStore(edits);
  const { draft, preview, busy, warning } = state;
  const off = !startable(state);
  const title = draft.title.trim() ? shellQuote(draft.title.trim()) : '"TITLE"';
  return (
    <form className="rbnew" aria-labelledby="rbnew-title" onSubmit={(event) => { event.preventDefault(); startRunbook(go); }}>
      <h2 id="rbnew-title">Start a runbook</h2>
      <p className="lede">Paste the pull requests in the order you will take them, one per line. A line that is not a pull request becomes a step of its own, and a line that starts with $ becomes a command.</p>
      <label htmlFor="rbnew-name">Title</label>
      <input id="rbnew-name" value={draft.title} maxLength={200} autoComplete="off" onChange={(event) => typeDraft({ title: event.target.value })} />
      <label htmlFor="rbnew-lines">Steps <small>Links, owner/repo#12, or #12 in the repository below</small></label>
      <textarea id="rbnew-lines" className="mono" rows={6} wrap="off" value={draft.lines} spellCheck="false" autoComplete="off" aria-describedby="rbnew-read" onKeyDown={sendKey} onChange={(event) => typeDraft({ lines: event.target.value })} />
      <label htmlFor="rbnew-repo">Repository for #12</label>
      <input id="rbnew-repo" value={draft.repo} placeholder="owner/name" autoComplete="off" spellCheck="false" autoCapitalize="off" onChange={(event) => typeDraft({ repo: event.target.value })} />
      <div id="rbnew-read" aria-live="polite">{preview?.error ? <p className="field-error"><Icon name="circle-x" size="s15" />{preview.error}</p>
        : preview?.steps?.length ? <><p className="rbcount">{previewWords(preview.steps)}</p><ol className="rbread">{preview.steps.map((step, at) => <Read key={at} at={at} step={step} />)}</ol></>
          : preview ? <p className="rbcount">{NOT_READ}</p> : null}</div>
      <div className="acts">
        <button type="submit" id="rbnew-start" className="btn primary" {...SEND_KEY} aria-disabled={off ? "true" : "false"} aria-busy={busy ? "true" : undefined}>Start runbook<SendKbd /></button>
        {cancel ? <button type="button" className="btn secondary" onClick={cancel}>Cancel</button> : null}
      </div>
      {warning ? <p className="note" role="status">{warning}</p> : null}
      <p className="meta">Or from a terminal: <code>{`priory runbook new --title ${title} < list.txt`}</code>. A batch gets its own runbook once it goes.</p>
    </form>
  );
});

/** One step of the preview: its place, its pull request or "command", and its title. */
const Read = memo(function Read({ at, step }) {
  const name = step.kind === "pull_request" ? String(step.pull_request).replace(/^github:/, "") : step.command ? "command" : "step";
  return <li><span className="num">{at + 1}</span><span className="mono">{name}</span><span>{step.title ?? ""}</span></li>;
});

const Runbook = memo(function Runbook({ runbook, order, picked, compact }) {
  const [query, setQuery] = useState("");
  const { busy } = useStore(edits);
  const { batch } = runbook;
  const { id, title, tag } = named(runbook);
  const steps = filtered(order, query);
  const under = useStore(cursor)[id] ?? null;
  useEffect(() => showRunbook({ at: id, title, batch: Boolean(batch), order, steps, compact }));
  useEffect(() => () => showRunbook({ at: null }), []);
  const note = noteOf(id);
  const opened = runbook.runbook;
  const { done, total, words } = ladderWords(rungsOf(order));
  const all = total > 0 && done === total;
  return (
    <section className="rbook" aria-label={title}>
      <div className="rbhead">
        <div>
          <h2>{title} <span className="mono">{tag}</span></h2>
          <p className="meta">{runbook.updated ? <>Updated <Time iso={runbook.updated} text={today(runbook.updated) ? clock(runbook.updated) : date(runbook.updated)} />. </> : null}{batch ? <a className="mono" href={`/batches/${batch.id}`}>{batch.key}</a> : <><Opener opened={opened} />{opened.issue ? <> <span className="mono">{opened.issue}</span></> : null}</>}</p>
        </div>
        <div className="rbacts">
          {opened?.talk ? <Talk opened={opened} /> : null}
          <button type="button" className="btn secondary" id="rb-add" aria-disabled={busy ? "true" : "false"} onClick={() => { if (!busy) toForm(openForm(id, order)); }}><Icon name="plus" size="s15" />Add step</button>
          {batch ? null : <Close at={id} title={title} primary={all} busy={busy} />}
        </div>
      </div>
      {note ? <p className="note" role="status">{note}</p> : null}
      <RunbookCount count={runbook.count} />
      <RunbookGroups count={runbook.count} />
      <p className="lstate rbprog" role="progressbar" aria-valuemin={0} aria-valuemax={total} aria-valuenow={done} aria-label={words}><Segments rungs={rungsOf(order)} /><span aria-hidden="true">{words}</span></p>
      <label className="find rbfind">
        <Icon name="search" size="s15" /><span className="sr">Filter steps</span>
        <input type="search" data-search value={query} placeholder="Filter by title, task or pull request" autoComplete="off" spellCheck="false" onChange={(event) => setQuery(event.target.value)} />
      </label>
      {steps.length ? <ol className="ladder rbsteps" aria-label={`Steps of ${title}`}>{steps.map((step) => <Step key={step.id ?? step.position} step={step} at={id} order={order} picked={picked === step.id} under={under === cursorOf(step)} />)}</ol>
        : <p className="empty">{runbook.steps.length ? `No step of ${title} holds “${query.trim()}”.` : "No steps yet."}</p>}
      <Notes at={id} notes={drawnNotes(id, runbook.notes ?? [])} busy={busy} />
    </section>
  );
});

/** Close runbook in the header: it arms first, and is the primary once every step is done. */
const Close = memo(function Close({ at, title, primary, busy }) {
  useStore(edits);
  const armed = armedFor("close", at);
  const press = () => closeRunbook(at, title, go);
  if (armed) return <button type="button" className="btn secondary act armed" id="rb-close" onKeyDown={once} onClick={press}><span><small>Tap again to close</small>Close runbook</span><Countdown at={armed.at} /></button>;
  return <button type="button" className={`btn ${primary ? "primary" : "secondary"}`} id="rb-close" aria-disabled={busy ? "true" : "false"} onKeyDown={once} onClick={() => { if (!busy) press(); }}>Close runbook</button>;
});

/** The notes under a runbook's steps, newest last, and the field that adds one. */
const Notes = memo(function Notes({ at, notes, busy }) {
  const { notes: drafts } = useStore(forms);
  useStore(edits);
  const text = drafts[at] ?? "";
  const field = `rbnote-${at}`;
  const submit = (event) => {
    event.preventDefault();
    if (!busy) sendNote(at);
  };
  return (
    <div className="rbnotes">
      <h3>Notes</h3>
      {notes.length ? <ul>{notes.map((note) => {
        const armed = armedFor("unnote", at, note.id);
        const id = rowId(at, "note", note.id);
        return (
          <li key={note.id}>
            <p>{note.text}<small>{note.by}{note.written ? <>, <Time iso={note.written} text={today(note.written) ? clock(note.written) : date(note.written)} /></> : null}</small></p>
            {armed
              ? <button type="button" className="btn secondary act armed" id={id} onKeyDown={once} onClick={() => removeNote(at, note.id)}><span><small>Tap again to remove</small>Remove</span><Countdown at={armed.at} /></button>
              : <button type="button" className="ghost" id={id} aria-disabled={busy ? "true" : "false"} onKeyDown={once} onClick={() => { if (!busy) removeNote(at, note.id); }}>Remove</button>}
          </li>
        );
      })}</ul> : null}
      <form onSubmit={submit}>
        <label className="sr" htmlFor={field}>Add a note</label>
        <textarea id={field} rows={2} value={text} placeholder="Add a note" autoComplete="off" onKeyDown={sendKey} onChange={(event) => typeNote(at, event.target.value)} />
        <button type="submit" className="btn secondary" {...SEND_KEY} aria-disabled={busy || !text.trim() ? "true" : "false"}>Add note<SendKbd /></button>
      </form>
    </div>
  );
});

/** Who opened a standalone runbook, and the agent's task that did, linked when this machine holds it. */
function Opener({ opened }) {
  if (!opened.task) return `Opened by ${opened.by}.`;
  const { talk } = opened;
  const task = talk ? <a className="mono" href={`/tasks/${talk.id}`}>{opened.task}</a> : <span className="mono">{opened.task}</span>;
  return <>{`Opened by ${opened.by} through task `}{task}{talk && !talk.active ? ", which ended." : "."}</>;
}

/** Talk to the task that opened the runbook: Say on its page while it is active, else Add about the runbook. */
// Names runbook `key` in an empty Add draft; an unsent draft stays as the person left it.
export function prefill(key) {
  const { draft, phase } = adding.get();
  if (phase === "empty" && !draft.text.trim()) changeAdd({ draft: { ...draft, text: `About ${key}: ` } });
}

function Talk({ opened }) {
  const { talk } = opened;
  if (talk.active) return <a className="btn secondary" href={`/tasks/${talk.id}#say`}>Talk</a>;
  const about = () => {
    prefill(opened.key);
    openAdd();
  };
  return <button type="button" className="btn secondary" onClick={about}>Talk</button>;
}

const Step = memo(function Step({ step, at, order, picked, under }) {
  const status = shownStatus(step);
  const pulls = step.pull_requests;
  const { open, busy } = useStore(edits);
  const menu = open?.runbook === at && open.step === step.id;
  const title = step.id ? <button type="button" className="tt" id={rowId(at, step.id, "open")} aria-expanded={picked ? "true" : undefined} onClick={() => toForm(openStep(at, step.id))}>{step.title}</button> : <span className="tt">{step.title}</span>;
  const tools = <>
    {step.kind === "stack" ? <span className="lk">{pulls.length ? `${pulls.length} ${pulls.length === 1 ? "PR" : "PRs"}` : "no PR yet"}</span> : null}
    {step.id ? <button type="button" className="iconbtn menu" id={rowId(at, step.id, "menu")} aria-expanded={menu ? "true" : "false"} aria-label={`Change step ${step.position}`} onClick={() => toggleMenu(at, step.id)}><Icon name="more" size="s20" /></button> : null}
  </>;
  return (
    <Rung rung={{ ...bookRung(status), title }} number={step.position} tools={tools} className={`rbstep${isReady(step.status) ? " ready" : ""}${picked ? " picked" : ""}${under ? " cursor" : ""}`}>
      {(step.gates ?? []).map((gate) => <p key={gate.after} className={`rbgate${gate.met ? " met" : ""}`}><Icon name="lock" size="s15" />{`Waits on step ${gate.after_position}, ${order[gate.after_position - 1]?.title ?? gate.after}`}</p>)}
      {pulls.length ? <p className="rbprs">{pulls.map((pull) => (
        <span key={pull.pull_request}><a className="mono" href={pull.url} target="_blank" rel="noreferrer">{prName(pull)}</a> {prWords(pull)}</span>
      ))}</p> : null}
      {step.command || step.environment ? <p className="rbprs">{step.command ? <code className="cmd">{step.command}</code> : null}{step.environment ? <span className="tag">{step.environment}</span> : null}</p> : null}
      {step.entries.length ? <p className="rbkeys">{step.entries.map((entry) => (entry.task ? <a key={entry.entry} className="mono" href={`/tasks/${entry.task}`}>{entry.key}</a> : <span key={entry.entry} className="mono">{entry.issue}</span>))}</p> : null}
      {menu ? <StepMenu at={at} step={step} order={order} armed={armedFor("remove", at, step.id)} busy={busy} /> : null}
    </Rung>
  );
});

/**
 * A native list of choices that sends the one picked: a pick by pointer, or in the list a phone or
 * Space opens, sends at once. From the keyboard, an arrow or a letter on the closed list only picks
 * one, and Enter sends it.
 */
const PickList = memo(function PickList({ id, label, hint, busy, options, onPick }) {
  const [choice, setChoice] = useState("");
  const keyed = useRef(false);
  const onKeyDown = (event) => {
    once(event);
    if (event.key === "Enter" && choice) {
      event.preventDefault();
      if (!event.repeat) onPick(choice);
      setChoice("");
      return;
    }
    // Escape puts back the prompt, and the hint goes with the choice.
    if (event.key === "Escape" && choice) {
      event.preventDefault();
      event.stopPropagation();
      keyed.current = false;
      setChoice("");
      return;
    }
    keyed.current = pickKey(event);
  };
  const onChange = (event) => {
    const value = event.target.value;
    if (keyed.current) return setChoice(value);
    setChoice("");
    onPick(value);
  };
  return (
    <label className="rbto"><span>{label}</span>
      <select id={id} value={choice} aria-disabled={busy ? "true" : "false"} onKeyDown={onKeyDown} onPointerDown={() => { keyed.current = false; setChoice(""); }} onChange={onChange} onBlur={() => setChoice("")}>
        {options.map(({ value, text, off }) => <option key={value} value={value} disabled={off}>{text}</option>)}
      </select>
      {choice ? <small>{hint}</small> : null}
    </label>
  );
});

/** A row's menu: Edit, Add after, Move up, Move down, Move to…, Waits on… and, on a step that is not a stack's, Remove, which arms first. */
const StepMenu = memo(function StepMenu({ at, step, order, armed, busy }) {
  const move = (where, control) => {
    if (busy) return;
    moveStep(at, order, step.id, where);
    refocus(rowId(at, step.id, control));
  };
  const item = (where, glyph, label) => {
    const off = busy || !moveBody(order, step.id, where);
    return <button type="button" className="btn secondary" id={rowId(at, step.id, where)} aria-disabled={off ? "true" : "false"} onKeyDown={once} onClick={() => { if (!off) move(where, where); }}><Icon name={glyph} size="s15" />{label}</button>;
  };
  const others = order.filter((other) => other.id && other.id !== step.id);
  const gated = new Set((step.gates ?? []).map((gate) => gate.after));
  const gate = (after) => {
    if (busy) return;
    gateStep(at, step.id, after, gated.has(after));
    refocus(rowId(at, step.id, "gate"));
  };
  const index = order.findIndex((other) => other.id === step.id);
  const next = order[index + 1] ?? order[index - 1];
  const remove = () => {
    removeStep(at, step.id);
    refocus(rowId(at, step.id, "remove"), next && rowId(at, next.id, "menu"));
  };
  const operational = step.kind !== "stack";
  const write = (open) => () => {
    if (busy) return;
    toggleMenu(at, step.id);
    open();
  };
  return (
    <span className="emenu">
      {operational ? <button type="button" className="btn secondary" id={rowId(at, step.id, "edit")} aria-disabled={busy ? "true" : "false"} onClick={write(() => toForm(openForm(at, order, step)))}><Icon name="pencil" size="s15" />Edit</button> : null}
      <button type="button" className="btn secondary" id={rowId(at, step.id, "after")} aria-disabled={busy ? "true" : "false"} onClick={write(() => toForm(openForm(at, order, null, step.id)))}><Icon name="plus" size="s15" />Add after</button>
      {item("up", "arrow-up", "Move up")}
      {item("down", "arrow-down", "Move down")}
      <PickList id={rowId(at, step.id, "to")} label="Move to…" hint="Enter moves it there" busy={busy} onPick={(where) => move(where, "to")} options={[
        { value: "", text: "Pick a place", off: true },
        { value: "top", text: "To the top", off: !moveBody(order, step.id, "top") },
        ...others.map((other) => ({ value: other.id, text: `After step ${other.position}, ${other.title}`, off: !moveBody(order, step.id, other.id) })),
      ]} />
      <PickList id={rowId(at, step.id, "gate")} label="Add a gate…" hint="Enter sets it" busy={busy} onPick={gate} options={[
        { value: "", text: "Pick a step", off: true },
        ...others.map((other) => ({ value: other.id, text: gated.has(other.id) ? `Stop waiting on step ${other.position}` : `Wait on step ${other.position}, ${other.title}` })),
      ]} />
      {!operational ? null : armed
        ? <button type="button" className="btn secondary act armed" id={rowId(at, step.id, "remove")} onKeyDown={once} onClick={remove}><span><small>Tap again to remove</small>Remove</span><Countdown at={armed.at} /></button>
        : <button type="button" className="btn secondary" id={rowId(at, step.id, "remove")} aria-disabled={busy ? "true" : "false"} onKeyDown={once} onClick={() => { if (!busy) removeStep(at, step.id); }}><Icon name="minus" size="s15" />Remove</button>}
    </span>
  );
});
