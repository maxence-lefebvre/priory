// The review page's head and the lines around its diff: the task or pull request read, where the
// diff comes from, a push that waits, the keys, and what a pull request no task holds says when it
// cannot be read. A pull request's title, author and branch names are untrusted text: React draws them as text.
import { memo } from "react";
import { ownPull } from "../review.js";
import { checkSum } from "../stack.js";
import { taskLabel } from "../tasks.js";
import { ago } from "../times.js";
import { Icon } from "./Icon.jsx";
import { Time } from "./Text.jsx";

export const openAsk = (task) => (task?.asks ?? []).find((ask) => ask.state === "open") ?? null;

/** The pull request's checks, the totals of the diff on screen and its head, each said once. */
const Ended = ({ pr }) => <span className="tag">{pr.state === "merged" ? "Merged" : "Closed"}</span>;
const Chips = memo(function Chips({ task, shown, total, state = true }) {
  const pr = ownPull(task);
  const sum = checkSum(pr?.checks);
  return (
    <p className="rvchips">
      {state && task.id == null && pr.state !== "open" ? <Ended pr={pr} /> : null}
      {sum ? <span className={`tag ${sum.state === "failed" ? "t-danger" : sum.state === "passed" ? "t-ok" : ""}`}>{sum.head}</span> : null}
      {total == null ? null : <span className="tag num"><span className="add">{`+${shown.added}`}</span> <span className="del">{`-${shown.deleted}`}</span></span>}
      {shown.head ? <span className="tag mono">{shown.head.slice(0, 7)}</span> : null}
    </p>
  );
});

/**
 * The review's bar: the way back, the pull request's number and title, and on a wide screen its
 * chips and `children`, the panel's tabs and the main act. `compact` is a phone's one row.
 */
export const TitleRow = memo(function TitleRow({ task, shown, total, compact = false, children = null }) {
  const pr = ownPull(task);
  const teammate = task.id == null;
  const back = teammate ? "/" : `/tasks/${task.id}`;
  const title = pr?.title ?? (pr ? `${pr.repo}#${pr.number}` : taskLabel(task.key));
  return (
    <header className={compact ? "rvtop" : "rvtitlebar"}>
      <a className="back" href={back} aria-label={compact ? (teammate ? "Back" : "Back to the task") : undefined}><Icon name="chevron-left" size={compact ? "s22" : "s15"} />{compact ? null : <span>{teammate ? "Back" : "Task"}</span>}</a>
      <div className="rvtitle">
        <div className="rvtitleline">{pr ? <span className="num">{`#${pr.number}`}</span> : null}<h1>{title}</h1></div>
        {compact ? null : <Chips task={task} shown={shown} total={total} />}
        {compact && teammate && pr.state !== "open" ? <p className="rvchips"><Ended pr={pr} /></p> : null}
      </div>
      {children}
    </header>
  );
});

/** The task, its pull request and the totals of the diff on screen, `shown`: its files and its head. `total` is null while the first fetch runs, so no count shows. */
export const Head = memo(function Head({ task, shown, viewedCount, total, back, strip = null, count = true, chips = true }) {
  const pr = ownPull(task);
  const ask = openAsk(task);
  // A teammate's pull request has no task: its address, its author and where it stands.
  const teammate = task.id == null;
  return (
    <div className="rvhead">
      {teammate ? (
        <p className="ctx">{back ? <a className="back" href="/"><Icon name="chevron-left" size="s15" />Back</a> : null}<span className="mono">{`${pr.repo}#${pr.number}`}</span>{pr.author ? <span>{`by ${pr.author}`}</span> : null}</p>
      ) : <p className="ctx">{back ? <a className="back" href={`/tasks/${task.id}`}><Icon name="chevron-left" size="s15" />Task</a> : null}<span className="mono">{taskLabel(task.key)}</span><span>{task.step}</span></p>}
      {ask ? <h2 className="question">{ask.question ?? ask.title}</h2> : null}
      {teammate ? <p className="rvwho">No task holds this pull request, so there is no ask and no agent.</p> : null}
      {pr ? <a className="prpin" href={pr.url} rel="noopener noreferrer" target="_blank"><Icon name="workflow" size="s15" /><span>{teammate ? "Open it on GitHub" : <><span className="mono">{`${pr.repo}#${pr.number}`}</span>{` ${pr.title ?? ""}`}</>}</span><Icon name="external-link" size="s15" /></a> : null}
      {chips ? <Chips task={task} shown={shown} total={total} state={false} /> : null}
      {strip ?? (count && total != null ? <p className="rvcount"><b>{`${viewedCount} of ${total}`}</b>{` ${total === 1 ? "file" : "files"} viewed`}</p> : null)}
    </div>
  );
});

/**
 * Where the diff comes from: the commits GitHub names for the pull request, or for the branch when
 * there is none, as the daemon last fetched them, and what failed when GitHub could not be read.
 */
const Source = memo(function Source({ diff, reload }) {
  const fetched = diff.fetched;
  if (!diff.source || !fetched?.at) return null;
  // The clone's head is not GitHub's, or GitHub could not be read: each sentence shows.
  const differs = diff.github?.compared ? (diff.github.differs ?? []) : [];
  const from = diff.source === "branch" ? "the branch on GitHub" : "the pull request on GitHub";
  if (differs.length || fetched.error) {
    const said = [
      ...(fetched.error ? [`GitHub could not be read: ${fetched.error}.`] : []),
      ...differs.map((one) => `${one[0].toUpperCase()}${one.slice(1)}.`),
    ].join(" ");
    const tail = differs.length ? " Fetched " : ` This is ${from} as fetched `;
    return <p className="rvsource warn" role="status"><Icon name="triangle-alert" size="s13" /><span>{`${said}${tail}`}<Time iso={fetched.at} text={ago(fetched.at)} />.</span></p>;
  }
  // No task's events bring a teammate's push: this page reads GitHub again only when it opens.
  return <p className="rvsource"><span>{`From ${from}, fetched `}<Time iso={fetched.at} text={ago(fetched.at)} />{reload ? ". A push since then shows when you reload the page." : "."}</span></p>;
});

/** What came while the person reads: a push, shown only when they ask, and where the diff comes from. */
export const Bars = memo(function Bars({ push, onShow, diff, reload = false, pullHead = null }) {
  const lags = pullHead && diff?.head && diff.head !== pullHead;
  return (
    <>
      {lags ? <p className="rvsource warn" role="status"><Icon name="triangle-alert" size="s13" /><span>{"The pull request on GitHub is at "}<span className="mono">{pullHead.slice(0, 7)}</span>{", and this diff is at "}<span className="mono">{diff.head.slice(0, 7)}</span>{": Priory has not fetched the newer head. Reload the page in a minute."}</span></p> : null}
      {push ? <div className="rvpush" role="status"><Icon name="arrow-up" size="s15" /><span>{"A new push came: head "}<span className="mono">{push.head.slice(0, 7)}</span>{". The diff on screen stays until you show it."}</span><button type="button" className="ghost" onClick={onShow}>Show the new push</button></div> : null}
      <Source diff={diff} reload={reload} />
    </>
  );
});

const HINTS = {
  files: [["] [", "next, previous file"], ["↓ ↑", "lines"], ["Shift ↓ ↑", "more, fewer lines"], ["C", "comment"], ["V", "mark viewed"], ["F", "files"], ["D", "description"], ["T", "the tree"], ["A", "answer"], ["Esc", "your turns"]],
  guide: [["] [", "next, previous file"], ["J", "walk the guide"], ["C", "comment"], ["V", "mark viewed"], ["F", "files"], ["D", "description"], ["A", "answer"], ["Esc", "your turns"]],
  walk: [["J K", "next, previous station"], ["0", "back to the step"], ["C", "comment"], ["V", "mark viewed"], ["F", "files"], ["D", "description"], ["A", "answer"], ["Esc", "your turns"]],
  quiz: [["1 to 4", "pick, while the quiz has the focus"], ["Enter", "check"], ["S", "skip the quiz"], ["0", "back in the diff"], ["J K", "next, previous station"], ["A", "answer"], ["Esc", "your turns"]],
};
const SHOT_HINTS = [["] [", "next, previous screenshot"], ["Enter", "pin a note"], ["S", "close the screenshots"], ["A", "answer"], ["Esc", "close the panel"]];

export const Hints = memo(function Hints({ mode, place, shots, teammate = false, open = false }) {
  // S opens the screenshots, except while the quiz holds it.
  const all = place === "shots" ? SHOT_HINTS : shots && mode !== "quiz" ? [...HINTS[mode].slice(0, -2), ["S", "screenshots"], ...HINTS[mode].slice(-2)] : HINTS[mode];
  // A pull request no task holds has no ask: A opens its review's end. Esc closes an open panel first.
  const keys = all.map(([key, words]) => (key === "A" && teammate ? [key, "your review"] : key === "Esc" && open ? [key, "close the panel"] : [key, words]));
  return <p className="rvhints" aria-hidden="true">{keys.map(([key, words]) => <span key={key}><kbd>{key}</kbd>{words}</span>)}</p>;
});

/**
 * The task-shaped detail of a pull request no task holds, as the page reads a task: no id, no ask
 * and no run, its diff, and its own pull request.
 */
export const pullTask = (pull) => ({
  id: null,
  key: null,
  repo: pull.repo,
  asks: [],
  results: [],
  diff: pull.diff,
  // The head GitHub names now, which the diff's own head may lag.
  pullHead: pull.head ?? null,
  own_pull_request: { repo: pull.repo, number: pull.number, title: pull.title ?? null, url: pull.url, state: pull.state ?? "open", author: pull.author ?? null, checks: null },
});

/** Whether a read again may change what the page of a pull request that cannot be read says: GitHub away, a refusal or a failed fetch. */
export const retries = (pull) => pull?.read === "away" || pull?.read === "refused" || (pull?.read === "ready" && pull.diff?.state === "failed");

/** What a pull request that cannot be read says, `[title, why, what to do]`, from the page's read of `id`. */
export function pullNote(id, read) {
  const [owner, name, number] = id.split("/");
  const repo = `${owner}/${name}`;
  const status = read.error?.status;
  if (status === 404) return [`Priory does not know ${repo}`, `No factory names this repository, so Priory read nothing of ${repo}#${number} from GitHub.`, "A factory names its repositories in its [repos] table or in a trigger's repo."];
  if (status === 400) return ["This is not a pull request's address", `Priory read nothing for /review/${id}.`, "An address is /review/owner/name/number."];
  const pull = read.data;
  if (!pull || pull.diff?.state === "ready" || pull.diff?.state === "busy") return null;
  if (pull.read === "missing") return [`No pull request ${repo}#${number}`, pull.reason, null];
  if (pull.read === "refused") return ["GitHub refused the read", pull.reason, null];
  if (pull.read === "away") return ["GitHub did not answer", pull.reason, "Priory has no earlier fetch of this pull request to show."];
  return ["There is no diff to review", `${pull.diff?.reason ?? "GitHub named no diff"}.`, null];
}

/** The page of a pull request that cannot be read: what is true, and what to do. */
export const PullNote = memo(function PullNote({ id, note, onRetry, wide }) {
  const [title, why, todo] = note;
  const [owner, name, number] = id.split("/");
  return (
    <div className="review">
      {wide ? null : <header className="rvtop"><a className="back" href="/" aria-label="Back"><Icon name="chevron-left" size="s22" /></a><b>Review</b></header>}
      <div className="pagestate rvnote" role="alert">
        <Icon name="triangle-alert" size="s20" />
        <h1>{title}</h1>
        <p>{why}</p>
        {todo ? <p>{todo}</p> : null}
        <div className="acts">
          {onRetry ? <button type="button" className="btn primary" onClick={onRetry}>Read it again</button> : null}
          <a className="btn secondary" href={`https://github.com/${owner}/${name}/pull/${number}`} rel="noopener noreferrer" target="_blank">Open it on GitHub</a>
        </div>
      </div>
    </div>
  );
});
