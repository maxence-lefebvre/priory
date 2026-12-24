// Runbooks (DESIGN.md, Runbooks page): what is left to ship each going batch, and each runbook that
// belongs to no batch, read-only but for Talk to the task that opened one. Titles come from issues and pull requests, so each is a text
// child, never HTML or Markdown.
import { memo, useState } from "react";
import { adding, changeAdd, openAdd } from "../components/AddSheet.jsx";
import { Icon } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { Time } from "../components/Text.jsx";
import { clock, date, today } from "../times.js";
import { useStore } from "../hooks/useData.js";
import { useRunbooks } from "../hooks/useRunbooks.js";
import { filtered, isReady, left, named, picked, prName, prWords, statusLook, totals } from "../runbooks.js";
import { session } from "../session.js";
import { listClass, usePlace } from "./place.js";

export const Runbooks = memo(function Runbooks() {
  const { size, href } = usePlace();
  const read = useRunbooks();
  const runbooks = read.data?.runbooks ?? [];
  const shown = picked(runbooks, href);
  return (
    <div className={listClass(size, "list page")}>
      {size === "compact" ? <div className="top"><a className="back" href="/more"><Icon name="chevron-left" size="s22" />More</a></div> : null}
      <div className="jhead"><h1>Runbooks</h1>{runbooks.length ? <span className="meta">{totals(runbooks)}</span> : null}</div>
      <div className="scroll">
        <Status read={read} />
        {read.data && !runbooks.length ? <p className="empty">No runbooks yet. Start one with <code>priory runbook new --title TEXT</code>. A batch gets its own runbook once it goes.</p> : null}
        {runbooks.length ? (
          <div className="rbtabs" role="tablist" aria-label="Runbooks">
            {runbooks.map((runbook) => {
              const { id, title } = named(runbook);
              return (
                <a key={id} role="tab" href={`/runbooks/${id}`} aria-selected={runbook === shown}>
                  {title}<span className="num">{`${left(runbook)} to do`}</span>
                </a>
              );
            })}
          </div>
        ) : null}
        {shown ? <Runbook key={named(shown).id} runbook={shown} /> : null}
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

const Runbook = memo(function Runbook({ runbook }) {
  const [query, setQuery] = useState("");
  const { batch, done, total } = runbook;
  const steps = filtered(runbook.steps, query);
  const { title, tag } = named(runbook);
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
      <div className="rbprog" role="progressbar" aria-valuemin={0} aria-valuemax={total} aria-valuenow={done} aria-label={progress}><span style={{ width: `${total ? (100 * done) / total : 0}%` }} /></div>
      <label className="find rbfind">
        <Icon name="search" size="s15" /><span className="sr">Filter steps</span>
        <input type="search" value={query} placeholder="Filter by title, task or pull request" autoComplete="off" spellCheck="false" onChange={(event) => setQuery(event.target.value)} />
      </label>
      {steps.length ? <ol className="rbsteps">{steps.map((step) => <Step key={step.position} step={step} />)}</ol>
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

const Step = memo(function Step({ step }) {
  const [role, icon] = statusLook(step.status);
  const pulls = step.pull_requests;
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
    </li>
  );
});
