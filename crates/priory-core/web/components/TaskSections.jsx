// Issue, Brief, Progress, Plan and PR of a task, each left out when the task lacks it: sections
// on an ask's page, entries in the task's thread.
import { createContext, memo, useContext } from "react";
import { lostComments, ownAskId, planParts } from "../asks.js";
import { progressView } from "../desk.js";
import { prStack, pullUrl, stateWords } from "../stack.js";
import { triageWords } from "../tasks.js";
import { Checks } from "./Checks.jsx";
import { Icon, Tile } from "./Icon.jsx";
import { CommentedPart, GoneDrafts, Resolved, SourceToggle } from "./PlanComments.jsx";
import { Markdown } from "./Md.jsx";
import { PicturesOf } from "./Pictures.jsx";
import { Linked, Time } from "./Text.jsx";

/** True inside a task's thread, where a section is one of its entries. */
export const InThread = createContext(false);

export const Section = memo(function Section({ id, icon, title, meta, children }) {
  if (useContext(InThread)) return <li id={id} className="e sect"><p className="who"><Icon name={icon} size="s15" /><span>{title}</span>{meta ? <span className="meta">{meta}</span> : null}</p>{children}</li>;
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
      {long ? <details className="whole"><summary>Show the whole brief</summary><Markdown text={request} repo={task.repo} flow /></details> : null}
      {long ? <Markdown text={`${request.slice(0, BRIEF_SHOWN).trimEnd()}…`} repo={task.repo} flow /> : null}
      {request && !long ? <Markdown text={request} repo={task.repo} flow /> : null}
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
      <Markdown text={part.text} repo={repo} strict flow />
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
    // "Source lines" sits on its part's heading row, so the plan's first words come higher.
    const meta = (part) => <><PlanMeta part={part} />{commented ? <SourceToggle part={part} ask={ask} /> : null}</>;
    return (
      <Section id="plan" icon="check" title="Plan" meta={meta(first)}>
        <PicturesOf pictures={task.plan_file.pictures}>
          {body(first)}
          {others.map((part) => (
            <PlanPart key={part.path || part.from} part={part} body={body} meta={meta} />
          ))}
        </PicturesOf>
        {commented ? <><GoneDrafts ask={ask} paths={[first, ...others].map((part) => part.path ?? "")} /><Resolved comments={lostComments(task.plan_file, ask.revision)} /></> : null}
      </Section>
    );
  }
  if (!task.plan) return null;
  return <Section id="plan" icon="check" title="Plan" meta={`${task.plan.step}, run ${task.plan.run}`}><Markdown text={task.plan.summary} repo={task.repo} /></Section>;
});

const PlanPart = memo(function PlanPart({ part, body, meta }) {
  return <><div className="sh"><Icon name="check" size="s15" />Plan<span className="meta">{meta(part)}</span></div>{body(part)}</>;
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

const stackOf = (task, tasks) => task.stack ?? tasks?.find((each) => each.id === task.id)?.stack;

/** `tasks` is the tasks listing, which names the other tasks and holds a stack the detail lacks. `only` keeps those keys. */
/** `ask`, on an ask's page, is the ask whose plan takes comments. */
export const TaskSections = memo(function TaskSections({ task, tasks, only, ask }) {
  const stack = stackOf(task, tasks);
  const shows = (key) => !only || only.includes(key);
  return <>{shows("issue") ? <Issue task={task} /> : null}{shows("brief") ? <Brief task={task} /> : null}{shows("progress") ? <Progress task={task} /> : null}{shows("plan") ? <Plan task={task} ask={ask} /> : null}{shows("pr") ? <PullRequest task={task} stack={stack} /> : null}</>;
});
