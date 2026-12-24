// Runbooks (DESIGN.md, Runbooks page): what is left to ship each going batch, and each runbook that
// belongs to no batch, with the New runbook form, each row's menu, and Talk to the task that opened
// one. Titles come from issues and pull requests, so each is a text child, never HTML or Markdown.
import { memo, useEffect, useRef, useState } from "react";
import { adding, changeAdd, openAdd } from "../components/AddSheet.jsx";
import { Drain } from "../components/TaskActs.jsx";
import { Icon } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { Time } from "../components/Text.jsx";
import { clock, date, today } from "../times.js";
import { useStore } from "../hooks/useData.js";
import { useKeptFocus } from "../hooks/useKeptFocus.js";
import { useRunbooks } from "../hooks/useRunbooks.js";
import { drawnSteps, edits, moveBody, moveStep, noteOf, openNew, opening, pickKey, previewWords, removeStep, seen, shellQuote, startable, startRunbook, toggleMenu, typeDraft } from "../runbookedits.js";
import { go } from "../router.js";
import { addressed, filtered, isReady, left, named, picked, prName, prWords, statusLook, totals } from "../runbooks.js";
import { session } from "../session.js";
import { listClass, usePlace } from "./place.js";

export const Runbooks = memo(function Runbooks() {
  const { size, href } = usePlace();
  const read = useRunbooks();
  const runbooks = read.data?.runbooks ?? [];
  const { newing } = useStore(edits);
  useEffect(() => {
    if (read.data) seen(read.data);
  }, [read.data]);
  // An address that names a runbook the list lacks shows none of the others: it is opening, a write
  // to it says why it is not here, or there is no such runbook.
  const id = addressed(href);
  const listed = !id || runbooks.some((runbook) => named(runbook).id === id);
  const starting = listed ? null : opening(id);
  const said = listed ? null : noteOf(id);
  const unknown = read.data && !listed && !starting && !said;
  const shown = listed ? picked(runbooks, href) : null;
  // One place in the tree for the form, so it keeps its element and focus as the first runbook lands.
  const form = read.data && (newing || (!runbooks.length && !starting && !said));
  const page = useRef(null);
  useKeptFocus(page);
  return (
    <div ref={page} className={listClass(size, "list page")}>
      {size === "compact" ? <div className="top"><a className="back" href="/more"><Icon name="chevron-left" size="s22" />More</a></div> : null}
      <div className="jhead"><h1>Runbooks</h1>{runbooks.length ? <span className="meta">{totals(runbooks)}</span> : null}</div>
      <div className="scroll">
        <Status read={read} />
        {runbooks.length ? (
          <div className="rbtabs">
            <div role="tablist" aria-label="Runbooks">
              {runbooks.map((runbook) => {
                const { id: tab, title } = named(runbook);
                return (
                  <a key={tab} role="tab" href={`/runbooks/${tab}`} aria-selected={!form && runbook === shown} onClick={() => openNew(false)}>
                    {title}<span className="num">{`${left(runbook)} to do`}</span>
                  </a>
                );
              })}
            </div>
            <button type="button" id="rb-new" className="btn secondary" aria-expanded={form ? "true" : "false"} onClick={() => openNew(!form)}><Icon name="plus" size="s15" />New runbook</button>
          </div>
        ) : null}
        {said ? <p className="note" role="status">{said}</p> : null}
        {!said && starting ? <p className="rbopening" role="status">{`Opening ${starting.title}…`}</p> : null}
        {unknown ? <p className="rbopening" role="status">{`There is no runbook ${id} here.`}</p> : null}
        {form ? <NewRunbook cancel={runbooks.length ? () => openNew(false) : null} /> : null}
        {shown && !form ? <Runbook key={named(shown).id} runbook={shown} /> : null}
      </div>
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
      <textarea id="rbnew-lines" className="mono" rows={6} wrap="off" value={draft.lines} spellCheck="false" autoComplete="off" aria-describedby="rbnew-read" onChange={(event) => typeDraft({ lines: event.target.value })} />
      <label htmlFor="rbnew-repo">Repository for #12</label>
      <input id="rbnew-repo" value={draft.repo} placeholder="owner/name" autoComplete="off" spellCheck="false" autoCapitalize="off" onChange={(event) => typeDraft({ repo: event.target.value })} />
      <div id="rbnew-read" aria-live="polite">{preview?.error ? <p className="field-error"><Icon name="circle-x" size="s15" />{preview.error}</p>
        : preview?.steps?.length ? <><p className="rbcount">{previewWords(preview.steps)}</p><ol className="rbread">{preview.steps.map((step, at) => <Read key={at} at={at} step={step} />)}</ol></>
          : preview ? <p className="rbcount">{NOT_READ}</p> : null}</div>
      <div className="acts">
        <button type="submit" id="rbnew-start" className="btn primary" aria-disabled={off ? "true" : "false"} aria-busy={busy ? "true" : undefined}>Start runbook</button>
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

const Runbook = memo(function Runbook({ runbook }) {
  const [query, setQuery] = useState("");
  useStore(edits);
  const { batch, done, total } = runbook;
  const { id, title, tag } = named(runbook);
  const order = drawnSteps(id, runbook.steps);
  const steps = filtered(order, query);
  const note = noteOf(id);
  const opened = runbook.runbook;
  const progress = `${done} of ${total} done`;
  return (
    <section className="rbook" aria-label={title}>
      <div className="rbhead">
        <div>
          <h2>{title} <span className="mono">{tag}</span></h2>
          <p className="meta">{progress}{runbook.updated ? <>, updated <Time iso={runbook.updated} text={today(runbook.updated) ? clock(runbook.updated) : date(runbook.updated)} /></> : null}. {batch ? <a className="mono" href={`/batches/${batch.id}`}>{batch.key}</a> : <><Opener opened={opened} />{opened.issue ? <> <span className="mono">{opened.issue}</span></> : null}</>}</p>
        </div>
        {opened?.talk ? <div className="rbacts"><Talk opened={opened} /></div> : null}
      </div>
      {note ? <p className="note" role="status">{note}</p> : null}
      <div className="rbprog" role="progressbar" aria-valuemin={0} aria-valuemax={total} aria-valuenow={done} aria-label={progress}><span style={{ width: `${total ? (100 * done) / total : 0}%` }} /></div>
      <label className="find rbfind">
        <Icon name="search" size="s15" /><span className="sr">Filter steps</span>
        <input type="search" value={query} placeholder="Filter by title, task or pull request" autoComplete="off" spellCheck="false" onChange={(event) => setQuery(event.target.value)} />
      </label>
      {steps.length ? <ol className="rbsteps">{steps.map((step) => <Step key={step.id ?? step.position} step={step} at={id} order={order} />)}</ol>
        : <p className="empty">{runbook.steps.length ? `No step of ${title} holds “${query.trim()}”.` : "No steps yet."}</p>}
    </section>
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

const Step = memo(function Step({ step, at, order }) {
  const [role, icon] = statusLook(step.status);
  const pulls = step.pull_requests;
  const { open, armed, busy } = useStore(edits);
  const menu = open?.runbook === at && open.step === step.id;
  return (
    <li className={`rbstep${isReady(step.status) ? " ready" : ""}`}>
      <span className="n num">{step.position}</span>
      <span className={`rbpill t-${role}`} title={step.status}><Icon name={icon} size="s15" /><span className="st">{step.status}</span></span>
      <span className="rbtitle">
        <span className="tt">{step.title}</span>
        {pulls.length ? <span className="rbprs">{pulls.map((pull) => (
          <span key={pull.pull_request}><a className="mono" href={pull.url} target="_blank" rel="noreferrer">{prName(pull)}</a> {prWords(pull)}</span>
        ))}</span> : null}
        <span className="rbkeys">{step.entries.map((entry) => (entry.task ? <a key={entry.entry} className="mono" href={`/tasks/${entry.task}`}>{entry.key}</a> : <span key={entry.entry} className="mono">{entry.issue}</span>))}</span>
      </span>
      {step.kind === "stack" ? <span className="lk">{pulls.length ? `${pulls.length} ${pulls.length === 1 ? "PR" : "PRs"}` : "no PR yet"}</span> : null}
      {step.id ? <button type="button" className="iconbtn menu" id={rowId(at, step.id, "menu")} aria-expanded={menu ? "true" : "false"} aria-label={`Change step ${step.position}`} onClick={() => toggleMenu(at, step.id)}><Icon name="more" size="s20" /></button> : null}
      {menu ? <StepMenu at={at} step={step} order={order} armed={armed?.runbook === at && armed.step === step.id ? armed : null} busy={busy} /> : null}
    </li>
  );
});

// An id no other control's parts can spell, so the focus finds the same button after a redraw.
const rowId = (...parts) => encodeURIComponent(JSON.stringify(["runbook", ...parts]));

// Once a write redraws the rows, the focus goes back to `id`, or to `then` when `id` left with its row.
function refocus(id, then) {
  requestAnimationFrame(() => {
    const at = document.activeElement;
    if (at && at !== document.body) return;
    (document.getElementById(id) ?? (then && document.getElementById(then)))?.focus({ preventScroll: true });
  });
}

// A held Enter repeats its press: only the first one acts.
const once = (event) => {
  if (event.repeat && event.key === "Enter") event.preventDefault();
};

/** A row's menu: Move up, Move down, Move to… and, on a step that is not a stack's, Remove, which arms first. */
const StepMenu = memo(function StepMenu({ at, step, order, armed, busy }) {
  const [choice, setChoice] = useState("");
  const keyed = useRef(false);
  const move = (where, control) => {
    if (busy) return;
    moveStep(at, order, step.id, where);
    refocus(rowId(at, step.id, control));
  };
  const item = (where, glyph, label) => {
    const off = busy || !moveBody(order, step.id, where);
    return <button type="button" className="btn secondary" id={rowId(at, step.id, where)} aria-disabled={off ? "true" : "false"} onKeyDown={once} onClick={() => { if (!off) move(where, where); }}><Icon name={glyph} size="s15" />{label}</button>;
  };
  // A closed list changes its value on an arrow or a letter: that only picks a place, and Enter sends
  // it. A pick by pointer, or in the list a phone or Space opens, sends at once.
  const onKeyDown = (event) => {
    once(event);
    if (event.key === "Enter" && choice) {
      event.preventDefault();
      if (!event.repeat) move(choice, "to");
      setChoice("");
      return;
    }
    // Escape puts back "Pick a place", and the hint goes with the place picked.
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
    const where = event.target.value;
    if (keyed.current) return setChoice(where);
    setChoice("");
    move(where, "to");
  };
  const index = order.findIndex((other) => other.id === step.id);
  const next = order[index + 1] ?? order[index - 1];
  const remove = () => {
    removeStep(at, step.id);
    refocus(rowId(at, step.id, "remove"), next && rowId(at, next.id, "menu"));
  };
  return (
    <span className="emenu">
      {item("up", "arrow-up", "Move up")}
      {item("down", "arrow-down", "Move down")}
      <label className="rbto"><span>Move to…</span>
        <select id={rowId(at, step.id, "to")} value={choice} aria-disabled={busy ? "true" : "false"} onKeyDown={onKeyDown} onPointerDown={() => { keyed.current = false; setChoice(""); }} onChange={onChange} onBlur={() => setChoice("")}>
          <option value="" disabled>Pick a place</option>
          <option value="top" disabled={!moveBody(order, step.id, "top")}>To the top</option>
          {order.filter((other) => other.id && other.id !== step.id).map((other) => <option key={other.id} value={other.id} disabled={!moveBody(order, step.id, other.id)}>{`After step ${other.position}, ${other.title}`}</option>)}
        </select>
        {choice ? <small>Enter moves it there</small> : null}
      </label>
      {step.kind === "stack" ? null : armed
        ? <button type="button" className="btn secondary act armed" id={rowId(at, step.id, "remove")} onKeyDown={once} onClick={remove}><span><small>Tap again to remove</small>Remove</span><Drain at={armed.at} /></button>
        : <button type="button" className="btn secondary" id={rowId(at, step.id, "remove")} aria-disabled={busy ? "true" : "false"} onKeyDown={once} onClick={() => { if (!busy) removeStep(at, step.id); }}><Icon name="minus" size="s15" />Remove</button>}
    </span>
  );
});
