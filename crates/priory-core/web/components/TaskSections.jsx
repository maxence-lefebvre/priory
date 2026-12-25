// Issue, Brief, Progress, Plan, Links, Steps, PR, Inbox and Trace of a task, each left out when the task lacks it.
import { memo } from "react";
import { lostComments, ownAskId, planParts } from "../asks.js";
import { progressView } from "../desk.js";
import { STATES, role } from "../icons.js";
import { eventWords, handled } from "../inbox.js";
import { tokenText } from "../runs.js";
import { prStack, pullUrl, stateWords } from "../stack.js";
import { taskLabel, triageWords } from "../tasks.js";
import { useMinute } from "../hooks/useScreen.js";
import { resultLinks } from "../cards.js";
import { Checks } from "./Checks.jsx";
import { Icon, Tile } from "./Icon.jsx";
import { LinkCards } from "./LinkCards.jsx";
import { CommentedPart, GoneDrafts, Resolved } from "./PlanComments.jsx";
import { Markdown } from "./Md.jsx";
import { Linked, Time } from "./Text.jsx";

export const Section = memo(function Section({ id, icon, title, meta, children }) {
  return <section className="sect" id={id}><div className="sh"><Icon name={icon} size="s15" />{title}<span className="meta">{meta}</span></div>{children}</section>;
});

/** The title of the issue a task came from, under a heading that does not already say it. */
export const IssueTitle = memo(function IssueTitle({ title, heading }) {
  return title && title !== heading ? <p className="issuetitle"><Linked text={title} /></p> : null;
});

/** `url` when it is a web page, so an issue's link never runs script. */
const webPage = (url) => (/^https?:\/\//i.test(String(url ?? "")) ? url : null);

const Issue = memo(function Issue({ task }) {
  const { description, url, issue_state: state } = task.brief || {};
  if (!description && !state) return null;
  const link = webPage(url);
  return (
    <Section id="issue" icon="file-text" title="Issue" meta={state?.name ?? ""}>
      {state ? <p className="text">{"In "}<b>{state.name}</b>{" since "}<Time iso={state.at} /></p> : null}
      {description ? <Markdown text={description} repo={task.repo} /> : null}
      {link ? <p className="text"><a href={link} rel="noopener noreferrer" target="_blank"><Icon name="external-link" size="s15" />Open the issue</a></p> : null}
    </Section>
  );
});

// A request longer than this shows its start, and the rest behind "Show the whole brief".
const BRIEF_SHOWN = 1200;

const Brief = memo(function Brief({ task }) {
  const { request, result } = task.brief || {};
  if (!request && !result) return null;
  const long = request && request.length > BRIEF_SHOWN;
  return (
    <Section id="brief" icon="file-text" title="Brief" meta={result ? `${result.step}, run ${result.run}` : ""}>
      {request ? <p className="meta">The request</p> : null}
      {long ? <details className="whole"><summary>Show the whole brief</summary><Markdown text={request} repo={task.repo} /></details> : null}
      {long ? <Markdown text={`${request.slice(0, BRIEF_SHOWN).trimEnd()}…`} repo={task.repo} /> : null}
      {request && !long ? <Markdown text={request} repo={task.repo} /> : null}
      {result ? <Markdown text={result.summary} repo={task.repo} /> : null}
    </Section>
  );
});

const Line = memo(function Line({ label, text, repo }) {
  return text ? <><p className="meta">{label}</p><p className="text"><Linked text={text} repo={repo} /></p></> : null;
});

const Progress = memo(function Progress({ task }) {
  const progress = progressView(task.progress);
  if (!progress) return null;
  return (
    <Section id="progress" icon="check" title="Progress" meta="">
      <Line label="Goal" text={progress.goal} repo={task.repo} />
      {progress.criteria.length ? (
        <><p className="meta">Acceptance criteria</p><ol className="hist crit">{progress.criteria.map((criterion) => (
          <li key={criterion.id}><span className="mono">{criterion.id}</span><span><Markdown text={criterion.description} repo={task.repo} inline /></span><span className="tag">{criterion.state}</span></li>
        ))}</ol></>
      ) : null}
      <Line label="Latest change" text={progress.latestChange} repo={task.repo} />
      <Line label="Next" text={progress.nextAction} repo={task.repo} />
    </Section>
  );
});

const PlanMeta = memo(function PlanMeta({ part }) {
  return <span className="mono" title={part.path || ""}>{part.from}</span>;
});

// A plan is what a person approves, so it hides nothing of its source, wherever it shows.
const PlanBody = memo(function PlanBody({ part, repo }) {
  return (
    <>
      <Markdown text={part.text} repo={repo} strict />
      {part.truncated ? <p className="note"><Icon name="file-text" size="s15" /><span>{`Showing the first 64 KB. Read the rest at ${part.path || part.from}.`}</span></p> : null}
    </>
  );
});

const Plan = memo(function Plan({ task, ask }) {
  if (task.plan_file) {
    const [first, ...others] = planParts(task.plan_file);
    // Only an open ask that approves the plan of this revision takes comments on its lines.
    const commented = ask?.state === "open" && task.plan_file.ask === ownAskId(ask) && task.plan_file.revision === ask.revision;
    const body = (part) => (commented ? <CommentedPart part={part} plan={task.plan_file} ask={ask} repo={task.repo} /> : <PlanBody part={part} repo={task.repo} />);
    return (
      <Section id="plan" icon="check" title="Plan" meta={<PlanMeta part={first} />}>
        {body(first)}
        {others.map((part) => (
          <PlanPart key={part.path || part.from} part={part} body={body} />
        ))}
        {commented ? <><GoneDrafts ask={ask} paths={[first, ...others].map((part) => part.path ?? "")} /><Resolved comments={lostComments(task.plan_file, ask.revision)} /></> : null}
      </Section>
    );
  }
  if (!task.plan) return null;
  return <Section id="plan" icon="check" title="Plan" meta={`${task.plan.step}, run ${task.plan.run}`}><Markdown text={task.plan.summary} repo={task.repo} /></Section>;
});

const PlanPart = memo(function PlanPart({ part, body }) {
  return <><div className="sh"><Icon name="check" size="s15" />Plan<span className="meta"><PlanMeta part={part} /></span></div>{body(part)}</>;
});

/** How many links a task's results carry. */
export const linkCount = (task) => (task.results || []).reduce((sum, result) => sum + (result.links?.length || 0), 0);

/** Whether a task has a Links section, and so a Links tab: a result's link, or a link its runner's post dropped. */
export const hasLinks = (task) => linkCount(task) > 0 || task.dropped?.links > 0;

// Every result's links, newest first, each under its step's name.
const Links = memo(function Links({ task }) {
  const groups = resultLinks(task.results);
  const more = task.dropped?.links || 0;
  if (!groups.length && !more) return null;
  return (
    <Section id="links" icon="external-link" title="Links" meta="newest first">
      {groups.map((group) => (
        <div className="lgroup" key={group.key}><h3>{group.step}<Time iso={group.at} /></h3><LinkCards links={group.links} label={`Links of ${group.step}`} /></div>
      ))}
      {more ? <LinkCards links={[]} more={more} runner={task.runner} /> : null}
    </Section>
  );
});

const PULL_TILES = { merged: "done", closed: "dropped" };

const Stack = memo(function Stack({ stack, latest }) {
  const { label, entries } = prStack(stack, latest);
  if (!label) return null;
  return (
    <><p className="meta">{`Stack, bottom first: ${label}`}</p><ol className="hist" aria-label="Pull requests, bottom first">{entries.map((pull) => (
      <li key={pull.url}>
        <Tile state={PULL_TILES[pull.state] || (pull.next ? "ready" : "queued")} size="sm" />
        <span><a className="autolink mono" href={pull.url} rel="noopener noreferrer" target="_blank">{`#${pull.number}`}</a>{` ${pull.branch} into ${pull.base}${pull.checks ? `, ${pull.checks}` : ""}`}</span>
        <span className={pull.next ? "t-live" : ""}>{pull.next ? `${pull.state}, next to merge` : pull.state}</span>
      </li>
    ))}</ol></>
  );
});

const TRIAGE_TILES = { trivial: "ready", "nothing-to-do": "dropped", "persons-call": "ask" };
const named = (item) => (item.startsWith("https://") ? <a className="autolink" href={item} rel="noopener noreferrer" target="_blank">{item.replace(/^https:\/\/github\.com\//, "")}</a> : item);

// How the agent sorted each review feedback item: trivial, nothing-to-do or persons-call.
const Triage = memo(function Triage({ triage }) {
  if (!triage?.length) return null;
  return (
    <><p className="meta">Feedback, as the agent sorted it</p><ol className="hist pair" aria-label="Review feedback items">{triage.map((entry) => (
      <li key={entry.item}><Tile state={TRIAGE_TILES[entry.class] || "queued"} size="sm" /><span>{named(entry.item)}</span><span>{triageWords(entry.class)}</span></li>
    ))}</ol></>
  );
});

// One span, so the heading's flex row keeps it one item; the title's links sit beside the number's, never in it.
const PullTitle = memo(function PullTitle({ pr }) {
  const number = `#${pr.number}`;
  return <span>{pr.repo ? <a className="autolink" href={pullUrl(pr.repo, pr.number)} rel="noopener noreferrer" target="_blank">{number}</a> : number}{" "}<Linked text={pr.title || ""} repo={pr.repo ?? null} /></span>;
});

const PullRequest = memo(function PullRequest({ task, stack }) {
  const pr = task.pull_request;
  if (pr) {
    return (
      <Section id="pr" icon="workflow" title={<PullTitle pr={pr} />} meta={stateWords(pr.review)}>
        <p className="meta">{`${pr.branch} into ${pr.base}, head `}<span className="mono">{String(pr.head_sha).slice(0, 7)}</span>{`, ${pr.state}`}</p>
        <Checks key={pr.number} checks={pr.checks} ended={pr.checks_ended} />
        <Stack stack={task.stack} latest={pr} /><Triage triage={task.triage} />
      </Section>
    );
  }
  // The summary needs the pull request's events; the stack does not.
  const { label } = prStack(stack);
  if (label) return <Section id="pr" icon="workflow" title={label} meta=""><Stack stack={task.stack} latest={null} /><Triage triage={task.triage} /></Section>;
  return task.triage?.length ? <Section id="pr" icon="workflow" title="Feedback" meta=""><Triage triage={task.triage} /></Section> : null;
});

const INBOX_SHOWN = 20;
// A prompt's state as a tile: delivered, waiting to be typed, being typed, or withdrawn.
const INBOX_TILES = { confirmed: "done", queued: "queued", attempted: "running", uncertain: "prompt", withdrawn: "dropped" };

/** A task's name for another task's id: its key, when the tasks listing holds it. */
export const taskNamer = (tasks) => (id) => {
  const other = tasks?.find((each) => each.id === id);
  return other ? taskLabel(other.key) : `task ${id}`;
};

export const InboxRow = memo(function InboxRow({ event, task, nameOf }) {
  return (
    <li>
      <Tile state={INBOX_TILES[event.prompt] || (event.outcome === "kept" && event.task === task ? "asleep" : "ready")} size="sm" />
      <span><b title={event.type}>{eventWords(event.type)}</b>{` ${event.subject || ""}`}<span className="meta">{handled(event, task, nameOf)}</span></span><Time iso={event.time} />
    </li>
  );
});

const Inbox = memo(function Inbox({ task, tasks }) {
  if (!task.inbox?.length) return null;
  const nameOf = taskNamer(tasks);
  return (
    <Section id="inbox" icon="message-text" title="Inbox" meta="newest first">
      <ol className="hist" aria-label="Events routed to this task, newest first">{task.inbox.slice(0, INBOX_SHOWN).map((event) => (
        <InboxRow key={event.id ?? `${event.time} ${event.type} ${event.subject}`} event={event} task={task.id} nameOf={nameOf} />
      ))}</ol>
      {task.inbox.length > INBOX_SHOWN ? <p className="meta">{`Latest ${INBOX_SHOWN} of ${task.inbox.length}. `}<code>{`priory task ${task.id}`}</code> lists every event.</p> : null}
    </Section>
  );
});

// A context record of a run as one line: a gauge warning or a compaction (docs/daemon/sessions.md).
function contextWords(row) {
  const tokens = (/** @type {number} */ count) => tokenText({ input: count });
  if (row.kind === "warned") return `Context at ${row.percent}%: told the agent to finish its step`;
  if (row.timed_out) return `Compaction${row.before == null ? "" : ` of ${tokens(row.before)} tokens`} timed out after 5 min: held prompts sent anyway`;
  return `Compacted from ${tokens(row.before)} to ${tokens(row.after)} tokens`;
}

export const Run = memo(function Run({ id, run, scores, context }) {
  useMinute();
  const tokens = tokenText(run.tokens);
  const minutes = Math.round(((run.ended ? Date.parse(run.ended) : Date.now()) - Date.parse(run.started)) / 60000);
  return (
    <li id={id}>
      <Tile state={run.ended ? run.end || "moved" : "running"} size="sm" />
      <span><b>{run.step}</b>, run <span className="mono">{run.id}</span>{`${[run.agent, run.model].filter(Boolean).map((part) => `, ${part}`).join("")}, ${minutes} min${run.outcome ? `, ${run.outcome}` : ""}${tokens ? `, ${tokens} tokens` : ""}`}
        {scores.length ? <ol className="scores" aria-label={`Scores of run ${run.id}`}>{scores.map((score) => (
          <li key={score.scorer}><Tile state={score.verdict} size="sm" /><span><span className="mono">{score.scorer}</span> <span className={`v t-${role(score.verdict)}`}>{score.verdict}</span><span className="meta">{score.reason}</span></span></li>
        ))}</ol> : null}
        {context.length ? <ol className="scores context" aria-label={`Context of run ${run.id}`}>{context.map((row, index) => (
          <li key={index}><span className={row.timed_out ? "t-warn" : undefined}>{contextWords(row)}</span><Time iso={row.time} /></li>
        ))}</ol> : null}
      </span><Time iso={run.started} />
    </li>
  );
});

const Trace = memo(function Trace({ task }) {
  if (!task.runs?.length) return null;
  return (
    <Section id="trace" icon="runs" title="Trace" meta="">
      <ol className="hist">{task.runs.map((run) => <Run key={run.id} run={run} scores={(task.scores || []).filter((score) => score.run === String(run.id))} context={(task.context || []).filter((row) => row.run === String(run.id))} />)}</ol>
    </Section>
  );
});

const stackOf = (task, tasks) => task.stack ?? tasks?.find((each) => each.id === task.id)?.stack;

/** The sections a task draws, each [key, label], in their order. */
// Each step's result, oldest first: its step and outcome, and its summary's first line.
const Steps = memo(function Steps({ task }) {
  const results = task.results || [];
  if (!results.length) return null;
  return (
    <Section id="steps" icon="check" title="Steps" meta="oldest first">
      <ol className="hist" aria-label="Each step's result, oldest first">{results.map((result) => (
        <li key={`${result.run} ${result.step}`}><Tile state={STATES[result.outcome] ? result.outcome : "done"} size="sm" /><span><b>{result.step}</b>{` ${result.outcome}`}<span className="meta">{(result.summary || "").split("\n").find((line) => line.trim()) || ""}</span></span><Time iso={result.created} /></li>
      ))}</ol>
    </Section>
  );
});

export function sectionsOf(task, tasks) {
  const pr = task.pull_request || prStack(stackOf(task, tasks)).label ? "PR" : task.triage?.length ? "Feedback" : null;
  return [
    (task.brief?.description || task.brief?.issue_state) && ["issue", "Issue"],
    (task.brief?.request || task.brief?.result) && ["brief", "Brief"],
    progressView(task.progress) && ["progress", "Progress"],
    (task.plan_file || task.plan) && ["plan", "Plan"],
    hasLinks(task) && ["links", "Links"],
    task.results?.length > 0 && ["steps", "Steps"],
    pr && ["pr", pr],
    task.inbox?.length > 0 && ["inbox", "Inbox"],
    task.runs?.length > 0 && ["trace", "Trace"],
  ].filter(Boolean);
}

/** `tasks` is the tasks listing, which names the other tasks and holds a stack the detail lacks. `only` keeps those keys. */
/** `ask`, on an ask's page, is the ask whose plan takes comments. */
export const TaskSections = memo(function TaskSections({ task, tasks, only, ask }) {
  const stack = stackOf(task, tasks);
  const shows = (key) => !only || only.includes(key);
  return <>{shows("issue") ? <Issue task={task} /> : null}{shows("brief") ? <Brief task={task} /> : null}{shows("progress") ? <Progress task={task} /> : null}{shows("plan") ? <Plan task={task} ask={ask} /> : null}{shows("links") ? <Links task={task} /> : null}{shows("steps") ? <Steps task={task} /> : null}{shows("pr") ? <PullRequest task={task} stack={stack} /> : null}{shows("inbox") ? <Inbox task={task} tasks={tasks} /> : null}{shows("trace") ? <Trace task={task} /> : null}</>;
});
