// The review guide (DESIGN.md, Review): its strip of stations, the panel that says what it waits for,
// and the walk through its steps and what it leaves out. Its text is a model's or the description's,
// so it draws only through Markdown, with named blocks as their source.
import { memo, useEffect, useState } from "react";
import { marked } from "../diffs.js";
import { SLOW_MS, SMALL, authorOf, costWords } from "../guide.js";
import { timers } from "../times.js";
import { Icon } from "./Icon.jsx";
import { Markdown } from "./Md.jsx";

const short = (sha) => String(sha ?? "").slice(0, 7);
const Sha = ({ sha }) => <span className="mono">{short(sha)}</span>;
const nameOf = (step) => marked(step.file?.path ?? step.name).text;
const lastPart = (path) => path.split("/").pop();
const capital = (text) => (text ? `${text[0].toUpperCase()}${text.slice(1)}` : "");
const sentence = (text) => capital(String(text ?? "").replace(/[.\s]+$/, ""));
const linesWords = (range) => (!range ? "the whole file" : range.start === range.end ? `line ${range.start}` : `lines ${range.start} to ${range.end}`);
const listed = (numbers) => (numbers.length === 1 ? `Step ${numbers[0]}` : `Steps ${numbers.slice(0, -1).join(", ")} and ${numbers.at(-1)}`);

/** A station's name, as the strip, the panel and the foot say it. */
export function stationName(walk, station) {
  if (station === "outside") return "Outside the guide";
  if (station === "quiz") return "Quiz";
  const step = walk.steps.find((one) => String(one.n) === station);
  return step ? step.title : "";
}

/** The step a person starts the walk at: the step of the file on screen, else where they stopped, else the first. */
export function startOf(walk, current) {
  const own = current ? walk.byFile.get(current)?.[0] : null;
  if (own) return String(own);
  return walk.last && walk.stations.includes(walk.last) ? walk.last : walk.stations[0] ?? null;
}

// The most bars the strip draws for files: past it, a bar stands for several files.
const BARS = 24;

/**
 * The walk's stations as one strip: a step is a bar, outside a dashed square, the quiz a square.
 * Before a guide is ready, the same strip shows the files viewed, so its arrival moves nothing.
 */
// A guide for a push the screen does not show yet: its steps differ on screen, nothing changed since it.
function changedWords(walk) {
  const count = walk.steps.filter((step) => step.changed).length;
  if (!count) return "";
  return walk.behind ? `, ${count} ${count === 1 ? "differs" : "differ"} on screen` : `, ${count} changed since the guide`;
}

export const GuideStrip = memo(function GuideStrip({ walk, onGo, viewed, files, viewedOf }) {
  const { stations, station, visited, steps } = walk;
  if (!walk.ready || !stations.length) {
    const size = Math.max(1, Math.ceil(files.length / BARS));
    const bars = [];
    for (let at = 0; at < files.length; at += size) bars.push(files.slice(at, at + size).every(viewedOf));
    const seen = files.filter(viewedOf).length;
    return (
      <div className="gdstrip">
        <div className="gdsegs" aria-hidden="true">{bars.map((done, at) => <span key={at} className={`gdseg step${done ? " done" : ""}`} />)}</div>
        <p className="rvcount"><b>{`${seen} of ${files.length}`}</b>{` ${files.length === 1 ? "file" : "files"} viewed`}</p>
      </div>
    );
  }
  const caption = station === "outside" ? <><b>Outside the guide</b>{`, ${viewed} of ${walk.outside.files.length} viewed`}</>
    : station === "quiz" ? <><b>Quiz</b>{`, ${walk.questions.length} ${walk.questions.length === 1 ? "question" : "questions"}`}</>
    : station ? <><b>{`Step ${station} of ${steps.length}`}</b>{changedWords(walk)}</>
    : <><b>{`${steps.length} ${steps.length === 1 ? "step" : "steps"}`}</b>{", not started"}</>;
  return (
    <div className="gdstrip">
      <nav className="gdsegs" aria-label="Stations of the guide">
        {stations.map((one) => (
          <button key={one} type="button" className={`gdseg ${one === "outside" ? "out" : one === "quiz" ? "quiz" : "step"}${visited.includes(one) ? " done" : ""}${one === station ? " on" : ""}`}
            aria-current={one === station ? "step" : undefined} aria-label={one === "outside" || one === "quiz" ? stationName(walk, one) : `Step ${one}: ${stationName(walk, one)}`} onClick={() => onGo(one)} />
        ))}
      </nav>
      <p className="rvcount">{caption}</p>
    </div>
  );
});

// Each Stop names the guide it stops, so two in one box never leave a doubt.
const Stop = ({ walk, id, children }) => (
  <button type="button" className="ghost" disabled={walk.sending?.kind === "stop" && !walk.sending.error} onClick={() => walk.stop(id)}>{children}</button>
);

const Write = ({ walk, children = "Write a guide" }) => {
  const busy = walk.sending?.kind === "start" && !walk.sending.error;
  return <button type="button" className="btn secondary" disabled={busy || !walk.online} onClick={walk.start}>{busy ? <><span className="busy" aria-hidden="true" />Starting</> : children}</button>;
};

/** The guides of older heads that wait or run, which a person can stop. */
const Others = ({ walk }) => (walk.read?.others ?? []).map((other) => (
  <p key={other.id} className="gdother">{`Guide ${other.id}, for commit ${short(other.head)}, ${other.state === "running" ? "is being written" : "waits"}${other.reason ? `: ${other.reason}` : ""}. `}<Stop walk={walk} id={other.id}>{`Stop guide ${other.id}`}</Stop></p>
));

/**
 * What the guide is doing, in one box that keeps its height from the first read to the ready guide,
 * so its arrival moves nothing. It takes no focus: its title is a polite status.
 */
export const GuidePanel = memo(function GuidePanel({ walk, current, lines, commit, onWalk, kept, onKeep, onShow = null }) {
  const { read, state, ready, online, sending } = walk;
  // A run past a guide's usual minute says so once that moment comes.
  const started = state === "writing" && read?.started ? Date.parse(read.started) : null;
  const [ran, setRan] = useState({ started: null, ms: 0 });
  useEffect(() => {
    if (started == null) return undefined;
    const timer = timers.set(() => setRan({ started, ms: Date.now() - started }), Math.max(0, started + SLOW_MS - Date.now()));
    return () => timers.clear(timer);
  }, [started]);
  const ranFor = ran.started === started ? ran.ms : 0;
  let icon = null;
  let title;
  let body = null;
  let acts = null;
  if (!online && ["loading", "idle", "none", "failed", "stopped"].includes(state)) {
    title = "You are offline";
    body = <p>The guide's state shows once this device is back online. The diff that loaded stays readable.</p>;
  } else if (walk.error) {
    title = "Could not read the guide's state";
    body = <p>{`${sentence(walk.error.message)}. The diff is whole without a guide.`}</p>;
    acts = <button type="button" className="ghost" onClick={() => walk.refetch()}>Retry</button>;
  } else if (state === "loading") {
    title = "Reading the guide's state";
    body = <p>The diff is whole without a guide.</p>;
  } else if (state === "none") {
    title = "No guide for this review";
    body = <p>{`${sentence(read.reason)}.`}</p>;
  } else if (state === "idle") {
    title = "No guide yet";
    const older = read?.stale && read.id ? <>{`The last guide, for commit `}<Sha sha={read.head} />{`, ${read.state === "failed" ? "failed" : "was stopped"}: ${read.reason ?? "no reason given"}. `}</> : null;
    const cost = walk.teammate ? costWords(read?.model, walk.usage) : null;
    const unblocked = read?.block === "another_head" ? <p className="gdnote">{"The description's guide is for another head, so it does not show."}</p>
      : read?.block === "refused" ? <p className="gdnote">{"The description's guide fails its checks against the diff, so it does not show."}</p>
      : walk.described === false ? <p className="gdnote">{"The description holds no guide for head "}<Sha sha={read?.current_head ?? read?.head} />{"."}</p> : null;
    const why = walk.teammate ? cost.run : walk.merged ? "This pull request is closed, so no guide starts by itself. A guide can still help you read it."
      : lines < SMALL ? `A small change, ${lines} ${lines === 1 ? "line" : "lines"}: a guide starts on a tap.`
      : !walk.auto ? <>{"Starting a guide when a review opens is off on this device. "}<a href="/menu/appearance">Settings</a></>
      : "One starts for this commit as the review opens.";
    body = <><p>{older}{why}</p>{cost?.window ? <p className="gdnote">{cost.window}</p> : null}{walk.teammate ? unblocked : null}</>;
    acts = <Write walk={walk} />;
  } else if (state === "waiting" || state === "writing") {
    icon = <span className="busy" aria-hidden="true" />;
    title = state === "writing" ? "A review guide is being written" : "A review guide waits to be written";
    body = (
      <>
        <p>{state === "waiting" && read.reason ? `${sentence(read.reason)}. ` : ""}{"For commit "}<Sha sha={read.head} />{read.stale ? ", before the last push" : ""}{"."}</p>
        {ranFor >= SLOW_MS ? <p className="gdnote">{`It has run for ${Math.floor(ranFor / 60000)} min, longer than the minute a guide usually takes. It stops by itself at 10 min, and you can start it again.`}</p> : null}
      </>
    );
    acts = <Stop walk={walk} id={read.id}>{state === "writing" ? "Stop writing this one" : "Do not write this one"}</Stop>;
  } else if (state === "failed" || state === "stopped") {
    icon = <Icon name="triangle-alert" size="s15" />;
    title = state === "failed" ? "The guide could not be written" : "The guide was stopped";
    body = <p>{`${sentence(read.reason ?? "no reason given")}. The diff is whole without a guide.`}</p>;
    acts = <Write walk={walk}>{state === "failed" ? "Try again" : "Write it again"}</Write>;
  } else if (ready) {
    const start = startOf(walk, current);
    const own = current ? walk.byFile.get(current)?.[0] : null;
    // Short enough for one line beside its icon, so the ready box keeps the waiting box's height.
    const counts = `${walk.steps.length} ${walk.steps.length === 1 ? "step" : "steps"}${walk.questions.length ? `, quiz of ${walk.questions.length}` : ""}`;
    const label = !start ? null : own ? `Walk from step ${own}` : walk.last === start ? `Continue at ${start === "outside" || start === "quiz" ? stationName(walk, start).toLowerCase() : `step ${start}`}` : "Walk the guide";
    const changed = walk.steps.filter((step) => step.changed).map((step) => step.n);
    // A guide for a push the screen does not show yet is never shown as current.
    const behind = walk.behind;
    icon = <Icon name={ready.stale || behind ? "arrow-up" : "check"} size="s15" />;
    if (kept && !behind) {
      return (
        <section className="gdbox kept" aria-label="The review guide">
          <p className="gdtitle" role="status">{icon}<span>{`Guide ready: ${counts}`}</span></p>
          {label ? <button type="button" className="ghost" aria-keyshortcuts="J" onClick={() => onWalk(start)}>{label} <kbd>J</kbd></button> : null}
          <Others walk={walk} />
        </section>
      );
    }
    title = behind ? `This guide is for commit ${short(ready.head)}, and you still read ${short(commit)}` : ready.stale ? "A push came after this guide was written" : `Guide ready: ${counts}`;
    body = (
      <>
        {behind ? (
          <p>{`${authorOf(ready)}, for a push the diff on screen does not show yet. Each step's lines are moved back to the diff on screen. `}
            {walk.moves === "failed" ? "Which steps differ could not be read." : walk.moves === "reading" ? "Reading which steps differ." : changed.length ? `${listed(changed)} ${changed.length === 1 ? "differs" : "differ"} there.` : "No step's lines differ there."}</p>
        ) : ready.stale ? (
          <p>{"The guide is for commit "}<Sha sha={ready.head} />{", and the pull request is now at "}<Sha sha={ready.current_head} />{". "}
            {walk.translate ? "Each step's lines are moved to the diff on screen, and a diamond marks a line new since the guide. " : <>{"You still read "}<Sha sha={commit} />{", and nothing moved. "}</>}
            {walk.moves === "failed" ? "Which steps changed could not be read." : walk.moves === "reading" ? "Reading which steps changed." : changed.length ? `${listed(changed)} changed.` : "No step's lines changed."}</p>
        ) : (
          <p>{`${authorOf(ready)}, for commit `}<Sha sha={ready.head} />{". "}{own ? <>{"You are in "}<span className="mono">{marked(lastPart(current.path)).text}</span>{`, which is step ${own}.`}</> : null}</p>
        )}
        {ready.dropped?.length ? <p className="gdnote">{`${ready.dropped.length} of its steps or questions did not pass the checks: ${ready.dropped[0]}.`}</p> : null}
      </>
    );
    acts = (
      <>
        {label ? <button type="button" className="btn primary" aria-keyshortcuts="J" onClick={() => onWalk(start)}><span>{label}</span><kbd>J</kbd></button> : null}
        {behind ? (onShow ? <button type="button" className="btn secondary" onClick={onShow}>Show the new push</button> : null)
          : ready.stale ? <Write walk={walk}>Write a fresh guide</Write> : <button type="button" className="btn secondary" onClick={onKeep}>Keep reading</button>}
      </>
    );
  }
  return (
    <section className={`gdbox ${state}`} aria-label="The review guide" aria-busy={state === "loading" || undefined}>
      <p className="gdtitle" role="status">{icon}<span>{title}</span></p>
      <div className="gdbody">{body}<Others walk={walk} /></div>
      {sending?.error ? <p className="note fail" role="alert">{sending.error}</p> : null}
      {acts ? <div className="gdacts">{acts}</div> : null}
    </section>
  );
});

const StepRow = ({ step, visited, onGo }) => (
  <li>
    <button type="button" className="gdrow" onClick={() => onGo(String(step.n))}>
      <span className={`gdnum${visited ? " done" : ""}`} aria-hidden="true">{visited ? <Icon name="check" size="s13" /> : step.n}</span>
      <span className="gdrowt"><span className="gdrowh">{step.title}</span><span className="gdrowm mono">{`${nameOf(step)}${step.range ? ` ${step.range.start}${step.range.end !== step.range.start ? `-${step.range.end}` : ""}` : ""}`}</span></span>
      {step.changed ? <span className="tag">changed</span> : null}
      <span className="visually-hidden">{visited ? ", visited" : ""}</span>
    </button>
  </li>
);

/** One step, open: its text, where it is, what a push changed of it, and on a phone its lines. */
const StepCard = ({ step, total, ready, behind, onShow, onOpenFile, diff }) => (
  <li>
    <article className="gdcard" aria-labelledby={`gd-step-${step.n}`}>
      <p className="gdof">{`Step ${step.n} of ${total}`}</p>
      <h2 id={`gd-step-${step.n}`}>{step.title}</h2>
      {step.text ? <Markdown text={step.text} strict blocks={false} /> : null}
      <p className="gdwhere mono">{`${nameOf(step)}, ${linesWords(step.range)}`}</p>
      {step.more.filter((one) => one.file).map((one, at) => (
        <button key={at} type="button" className="ghost gdmore" onClick={() => onOpenFile(one.file, one.range?.start ?? null)}>{`Also ${marked(one.file.path).text}, ${linesWords(one.range)}`}</button>
      ))}
      {!step.file ? <p className="gdnote">{`The diff on screen has no file ${step.name}.`}</p> : null}
      {step.unplaced ? <p className="gdnote warn"><Icon name="triangle-alert" size="s13" />{"A push moved these lines, and where they sit now could not be read. The whole file shows."}</p> : null}
      {step.changed && !step.unplaced && behind ? (
        <div className="gdmoved">
          <p className="gdtitle"><Icon name="triangle-alert" size="s15" /><span>These lines differ in the diff on screen</span></p>
          <p>{"The guide describes "}<Sha sha={ready.head} />{", a push you have not shown. Show it to read these lines as the guide does."}</p>
          {onShow ? <button type="button" className="ghost gdmore" onClick={onShow}>Show the new push</button> : null}
        </div>
      ) : step.changed && !step.unplaced ? (
        <div className="gdmoved">
          <p className="gdtitle"><Icon name="triangle-alert" size="s15" /><span>Changed since the guide was written</span></p>
          <p>{"The guide describes "}<Sha sha={ready.head} />{`. A push since changed these lines${step.fresh.length ? `, and a diamond marks the ${step.fresh.length} new ${step.fresh.length === 1 ? "line" : "lines"}` : ""}.`}</p>
        </div>
      ) : null}
      {diff}
    </article>
  </li>
);

const UNCOUNTED = "Could not count the lines no step shows.";

/** What no step shows: its files, its lines, and each file the guide's run did not read, and why. */
const Outside = memo(function Outside({ walk, files, viewedOf, onOpenFile }) {
  const out = walk.outside.files;
  const left = walk.outside.lines;
  const lines = (list) => list.reduce((sum, file) => sum + (file.added ?? 0) + (file.deleted ?? 0), 0);
  const all = lines(files);
  const here = lines(out);
  const unshown = left ? left.reduce((sum, one) => sum + one.count, 0) : null;
  const guided = files.length - out.length;
  return (
    <section className="gdout" aria-labelledby="gd-outside">
      <h2 id="gd-outside">Outside the guide</h2>
      <p>{out.length ? `The guide's steps show ${guided} of ${files.length} files. These ${out.length} are in no step. They are part of what you approve.` : "The guide's steps show every file."}</p>
      {all && left ? <meter className="gdmeter" min={0} max={all} value={all - here - unshown} aria-label="Changed lines a step shows" /> : null}
      {walk.outside.failed ? <p className="gdnote warn" role="status">{UNCOUNTED}{" "}<button type="button" className="ghost" onClick={() => walk.outside.recount()}>Retry</button></p>
        : all ? <p className="gdnote">{left ? `${all - here - unshown} of ${all} changed lines are in a step. ${here + unshown} are not.` : "Counting the changed lines no step shows."}</p> : null}
      {left?.length ? (
        <>
          <h3>Lines no step shows</h3>
          <p>{`${unshown} changed ${unshown === 1 ? "line" : "lines"} of the steps' own files ${unshown === 1 ? "is" : "are"} in no step.`}</p>
          <ul className="gdfiles gdlines">{left.map((one) => (
            <li key={one.file.path}><button type="button" className="gdrow" onClick={() => onOpenFile(one.file, one.first, one.side)}>
              <span className="gdnum out" aria-hidden="true"><Icon name="file-text" size="s13" /></span>
              <span className="gdrowt"><span className="gdrowh mono">{marked(one.file.path).text}</span><span className="gdrowm">{`${one.count} of ${(one.file.added ?? 0) + (one.file.deleted ?? 0)} changed lines in no step${one.first ? `, from line ${one.first}` : ""}`}</span></span>
            </button></li>
          ))}</ul>
        </>
      ) : null}
      {walk.read?.unread?.length ? (
        <>
          <h3>Not read by the guide</h3>
          <ul className="gdunread">{walk.read.unread.map((one, at) => <li key={at}><span className="mono">{marked(one.file).text}</span>{`: ${one.why}`}</li>)}</ul>
        </>
      ) : null}
      {walk.outside.names.length ? <p className="gdnote">{`The guide also names ${walk.outside.names.length === 1 ? "a file" : `${walk.outside.names.length} files`} the diff on screen does not list: ${walk.outside.names.join(", ")}.`}</p> : null}
      {walk.read?.unlisted ? <p className="gdnote">{`${walk.read.unlisted} more files are past the diff's first 3,000, outside the guide too.`}</p> : null}
      <ul className="gdfiles">{out.map((file, at) => (
        <li key={at}><button type="button" className="gdrow" onClick={() => onOpenFile(file, null)}>
          <span className={`gdnum${viewedOf(file) ? " done" : ""}`} aria-hidden="true">{viewedOf(file) ? <Icon name="check" size="s13" /> : null}</span>
          <span className="gdrowt"><span className="gdrowh mono">{marked(file.path).text}</span><span className="gdrowm">{viewedOf(file) ? "viewed" : "not viewed"}</span></span>
        </button></li>
      ))}</ul>
      {out.length ? <p className="gdnote">The Files tab lists only these files while you read them here.</p> : null}
    </section>
  );
});

/**
 * The walk: who wrote the guide, its steps with the one walked open, then its other stations. `quiz`
 * is the quiz station's content and `diffOf(step)` a step's lines, on a phone.
 */
export const GuideWalk = memo(function GuideWalk({ walk, files, viewedOf, onGo, onOpenFile, quiz, diffOf, onShow = null }) {
  const { ready, station, steps } = walk;
  if (!ready) return null;
  const by = <p className="gdby">{`${authorOf(ready)}, for commit `}<Sha sha={ready.head} />{ready.stale ? <>{", before a push to "}<Sha sha={ready.current_head} /></> : null}{". Its text is untrusted: read the lines themselves."}</p>;
  if (station === "outside") return <div className="gdwalk">{by}<Outside walk={walk} files={files} viewedOf={viewedOf} onOpenFile={onOpenFile} /></div>;
  if (station === "quiz") return <div className="gdwalk">{quiz}</div>;
  const outLines = walk.outside.files.reduce((sum, file) => sum + (file.added ?? 0) + (file.deleted ?? 0), 0) + (walk.outside.lines ?? []).reduce((sum, one) => sum + one.count, 0);
  return (
    <div className="gdwalk">
      {by}
      <ol className="gdsteps">
        {steps.map((step) => (String(step.n) === station
          ? <StepCard key={step.n} step={step} total={steps.length} ready={ready} behind={walk.behind} onShow={onShow} onOpenFile={onOpenFile} diff={diffOf?.(step)} />
          : <StepRow key={step.n} step={step} visited={walk.visited.includes(String(step.n))} onGo={onGo} />))}
      </ol>
      <ul className="gdstations">
        {walk.stations.includes("outside") ? <li><button type="button" className="gdrow" onClick={() => onGo("outside")}><span className="gdnum out" aria-hidden="true"><Icon name="file-text" size="s13" /></span><span className="gdrowt"><span className="gdrowh">Outside the guide</span><span className="gdrowm">{`${walk.outside.files.length} ${walk.outside.files.length === 1 ? "file" : "files"}, ${walk.outside.failed ? "lines not counted" : `${outLines} lines`}`}</span></span></button></li> : null}
        {walk.stations.includes("quiz") ? <li><button type="button" className="gdrow" onClick={() => onGo("quiz")}><span className="gdnum quiz" aria-hidden="true"><Icon name="circle-help" size="s13" /></span><span className="gdrowt"><span className="gdrowh">Quiz</span><span className="gdrowm">{`${walk.questions.length} ${walk.questions.length === 1 ? "question" : "questions"}, never blocks`}</span></span></button></li> : null}
      </ul>
    </div>
  );
});
