// The end of the review of a pull request no task holds (DESIGN.md, Review): what goes to GitHub
// under which login, and its three ends, each in the person's name: Approve, Request changes and
// Comment. Each holds 5 s for Undo, as a task's review does, and goes to GitHub alone: no agent reads it.
import { memo, useEffect, useRef, useState } from "react";
import { HOLD_MS } from "../asks.js";
import { timers } from "../times.js";
import { asideWords, countWords, githubWords, linesWords, outgoing } from "../reviewdrafts.js";
import { useShownGuard } from "../pages/Asks.jsx";
import { AskOption } from "./AskOption.jsx";
import { Icon } from "./Icon.jsx";
import { Box, MoreBelow, Out, PostAgain, useHeadingFocus } from "./ReviewEnd.jsx";

// An armed Approve disarms after this long, as an armed answer does.
export const ARMED_MS = 4000;
const NAMES = ["approve", "request_changes", "comment"];
const short = (head) => head.slice(0, 7);
const capital = (words) => `${words[0].toUpperCase()}${words.slice(1)}`;
// The server's words keep their case: a why may start with a login or a repository's name.
const sentence = (why) => `${why}${why.endsWith(".") ? "" : "."}`;
const unique = (list) => [...new Set(list)];

/** Where a draft goes on the head the review is on: its lines, the lines a push moved it to, or the review's text. */
function placeWords(draft) {
  const place = draft.place;
  if (!place || place.state === "same") return null;
  if (place.state === "moved") return `A push moved its lines: it goes on ${linesWords(place)}.`;
  return asideWords(draft, place.state === "outside" ? "outside" : "older");
}

/** What the last review sent did on GitHub, while that is news: it posts, it is posted, or GitHub refused it and its comments are drafts again. */
const LastSent = memo(function LastSent({ latest, onRetry, retry }) {
  if (latest.outcome === "refused") {
    return (
      <Box tone="danger" icon="circle-x" title="Your last review did not reach GitHub" text={`${sentence(latest.why ?? "GitHub refused it")} Its comments are drafts again, below, as they were.`} />
    );
  }
  if (latest.outcome !== "applied") return null;
  const count = latest.comments.filter((one) => one.kind === "line").length;
  const github = githubWords(latest.github, count);
  // While GitHub may have it, the post reads GitHub for it by itself, and a retry would only be refused.
  const stuck = latest.github.state === "failed";
  return (
    <Box tone={github.tone} icon={github.tone === "ok" ? "check" : github.tone === "danger" ? "circle-x" : "triangle-alert"} title={github.title} text={github.text}>
      {latest.github.url ? <p className="outacts"><a className="note" href={latest.github.url} rel="noopener noreferrer" target="_blank">Open the review on GitHub<Icon name="external-link" size="s13" /></a></p> : null}
      {stuck ? <PostAgain review={latest} onRetry={onRetry} retrying={retry.busy} /> : null}
      {retry.note ? <p className="note fail" role="status">{retry.note}</p> : null}
    </Box>
  );
});

/**
 * The end of a pull request's review. `review` is the review read, with its `ends`; `drafts` the
 * drafts the page shows; `head` the commit on screen and `push` a newer one not shown yet; `pr` the
 * pull request; `sender` from `useReviewSend`. `onReread` reads the review again.
 */
export const PullEnd = memo(function PullEnd({ review, drafts, head, push, writing, pr, sender, writes, onOpen, onBack, onReread, backTo, readNote, ending, onEnding, onCarried, top = null, strip = null }) {
  const summary = ending.summary ?? "";
  const setSummary = (value) => onEnding((now) => ({ ...now, summary: value }));
  const summaryField = useRef(null);
  const list = useRef(null);
  useHeadingFocus(list);
  const foot = useRef(null);
  // An Approve that may merge, armed by its first tap, with what GitHub said.
  const [armed, setArmed] = useState(null);
  const [checking, setChecking] = useState(false);
  const [retry, setRetry] = useState({ busy: false, note: null });
  const timer = useRef(0);
  useEffect(() => () => timers.clear(timer.current), []);
  const out = outgoing(drafts);
  const words = countWords(out);
  const login = review?.login ?? null;
  const name = login ?? "the runner's login";
  const pull = `${pr.repo}#${pr.number}`;
  const ends = review?.ends ?? null;
  const latest = review?.sent?.[0] ?? null;
  const said = Boolean(out.code.length || summary.trim());
  // The last review may still land on GitHub: another send now could post the same review twice.
  const onItsWay = latest?.outcome === "applied" && ["due", "posting", "unsure"].includes(latest.github?.state);
  // A pull request's post fails only when no read could say whether GitHub took it: it may be there.
  const maybePosted = latest?.outcome === "applied" && latest.github?.state === "failed";
  const off = !head || Boolean(sender.pending) || sender.busy || sender.looking || checking || onItsWay;
  // What a tap answers: the drafts and their words, the head, a push, and the ends. A change
  // disarms Approve, and new ends take no tap for 600 ms.
  const shown = JSON.stringify([drafts.map((one) => [one.id, one.body]), head, push?.head ?? null, ends]);
  const takes = useShownGuard(shown);
  const armedNow = armed?.shown === shown ? armed : null;

  const go = (event, merges = false) => {
    const call = crypto.randomUUID();
    setArmed(null);
    timers.clear(timer.current);
    onCarried({ call, summary, answer: null, ask: null });
    sender.send({ fields: { head, drafts, summary, answer: null, event, merges, login }, hold: HOLD_MS, call });
  };
  // Approve reads GitHub at the press: one that may merge at once arms, and the second tap sends it.
  const approve = async () => {
    if (armedNow) return go("APPROVE", true);
    setChecking(true);
    const merges = await writes.merges().catch(() => "Priory could not read whether auto-merge is on");
    setChecking(false);
    if (!merges) return go("APPROVE");
    setArmed({ merges, shown });
    timers.clear(timer.current);
    timer.current = timers.set(() => setArmed(null), ARMED_MS);
    return undefined;
  };
  const retryPost = async () => {
    setRetry({ busy: true, note: null });
    const failed = await writes.retry(latest.call);
    setRetry({ busy: false, note: failed ? `Could not post again: ${failed.words}` : null });
  };

  const goesWith = words !== "no comment" ? `, with ${words}` : summary.trim() ? ", with your summary" : "";
  const carries = unique([words === "no comment" ? null : words, summary.trim() ? "your summary" : null].filter(Boolean)).join(" and ");
  const empty = "Write a comment or a summary first.";
  const acts = {
    approve: {
      label: armedNow ? `Tap again: approve as ${name}` : `Approve as ${name}`,
      note: push?.reload ? `GitHub has a newer head, ${short(push.head)}. Reload the page and read it before you approve.`
        : push ? `A push came: head ${short(push.head)}. Show it before you approve.`
        : armedNow ? `${capital(armedNow.merges)}, so this may merge it at once. Then 5 s to undo.`
          : head ? `Approves head ${short(head)}${goesWith}. 5 s to undo.` : null,
      blocked: Boolean(push),
      press: approve,
    },
    request_changes: {
      label: `Request changes as ${name}`,
      note: !said ? empty : head ? `On head ${short(head)}${goesWith}. 5 s to undo.` : null,
      blocked: !said,
      press: () => go("REQUEST_CHANGES"),
    },
    comment: {
      label: `Comment as ${name}`,
      note: !said ? empty : `${capital(carries)}, no verdict. 5 s to undo.`,
      blocked: !said,
      press: () => go("COMMENT"),
    },
  };
  const open = ends ? NAMES.filter((one) => ends[one]?.open) : [];
  // Each end GitHub would not take says why once, and draws no button.
  const shut = ends ? unique(NAMES.filter((one) => !ends[one]?.open).map((one) => ends[one]?.why).filter(Boolean)) : [];
  const unread = ends && !open.length && shut.some((why) => why.startsWith("GitHub did not answer"));
  return (
    <>
      <div className="rvsidescroll rvend" ref={list}>
        {top}
        {onBack ? <button type="button" className="ghost back rvendback" aria-keyshortcuts={backTo === "description" ? "D" : undefined} onClick={onBack}><Icon name="chevron-left" size="s15" />{`The ${backTo}`}</button> : null}
        <h2>What your review sends</h2>
        {readNote ? <p className="note fail" role="status">{readNote}</p> : null}
        {/* A refusal stays in sight above the drafts it gave back; any other news, until new drafts come. */}
        {latest && (!drafts.length || latest.outcome === "refused") ? <LastSent latest={latest} onRetry={retryPost} retry={retry} /> : null}
        <Box icon="workflow" title={`To GitHub: one review${out.code.length ? ` with ${words}` : summary.trim() ? " with its summary" : ""}`} text={`On ${pull}, posted as ${login ?? "the runner's gh login, which gh did not name"}${login ? ", the login this Priory uses" : ""}.`}>
          {out.code.length ? <ul className="outlist">{out.code.map((draft) => <Out key={draft.id} draft={draft} onOpen={onOpen} said={placeWords(draft)} />)}</ul> : null}
        </Box>
        {drafts.length ? null : <p className="note">No drafts yet. Pick lines in the diff to write one, or approve as it is.</p>}
        {writing ? <p className="note warn">A comment you are writing is not a draft yet: save it to send it.</p> : null}
        {ending.summary != null || summary ? (
          <label className="outsummary" data-sends={summary.trim() ? "" : undefined}><span>Summary, optional<small>GitHub shows it as the review's text.</small></span><textarea className="field" rows={2} value={summary} ref={summaryField} onChange={(event) => setSummary(event.target.value)} /></label>
        ) : (
          <p className="outsummary"><button type="button" className="ghost" onClick={() => {
            setSummary("");
            requestAnimationFrame(() => summaryField.current?.focus());
          }}><Icon name="plus" size="s15" />Add a summary</button><small>GitHub shows it as the review's text.</small></p>
        )}
        <p className="note"><span>{"Not sent: which files you viewed. That stays on this device. Others' comments are on GitHub: "}<a href={pr.url} rel="noopener noreferrer" target="_blank">read them there</a>.</span></p>
        <MoreBelow scroller={list} foot={foot} sends={String(Boolean(summary.trim()))} />
      </div>
      {strip}
      <div className="rvacts rvendacts" ref={foot}>
        {head ? null : <p className="note" role="status">Sending waits for the diff: the first fetch from GitHub still runs.</p>}
        {open.length ? (
          <div className={`pullacts n${open.length}`} role="group" aria-label={`Send the review as ${name}`}>
            {open.map((one, index) => {
              const act = acts[one];
              return <AskOption key={one} option={act.label} index={index} off={off || act.blocked} armed={one === "approve" && Boolean(armedNow)} sending={one === "approve" && checking}
                label={<span>{act.label}{act.note ? <small className={act.blocked && one === "approve" ? "warn" : undefined}>{act.note}</small> : null}</span>}
                onPress={(event) => !off && !act.blocked && takes(event) && act.press()} />;
            })}
          </div>
        ) : null}
        {onItsWay && open.length ? <p className="note" role="status">Your last review is still on its way to GitHub. Send again once it is posted or refused.</p> : null}
        {maybePosted && open.length ? <p className="note warn"><span>{"GitHub may have your last review: no read could say whether the post landed. "}<a href={pr.url} rel="noopener noreferrer" target="_blank">Look on the pull request</a>{" before you send again, or it may go twice."}</span></p> : null}
        {shut.map((why) => <p className="note" key={why}>{sentence(why)}</p>)}
        {unread ? <button type="button" className="btn" onClick={onReread}>Read it again</button> : null}
      </div>
    </>
  );
});
