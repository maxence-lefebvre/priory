// The end of a review (DESIGN.md, Review): one place lists what goes out, to the agent and to
// GitHub under which login, takes a summary and the answer to the waiting ask, and sends it all in
// one act with 5 s to undo. After the send it says what reached the agent and GitHub.
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { HOLD_MS, holdable, press, runsCommand } from "../asks.js";
import { agentWords, countWords, githubWords, linesWords, outgoing, pinsOf, secondsLeft, sendBody } from "../reviewdrafts.js";
import { marked } from "../diffs.js";
import { appendLine } from "../rebase.js";
import { clock as hourOf, timers } from "../times.js";
import { optionsShown, useShownGuard } from "../pages/Asks.jsx";
import { AskOption } from "./AskOption.jsx";
import { Countdown } from "./Countdown.jsx";
import { Icon } from "./Icon.jsx";
import { Rebase } from "./Rebase.jsx";
import { SEND_KEY, SEND_SCOPE_PROPS, SendKbd, sendKey } from "./SendKey.jsx";

const clock = () => Date.now();

/** The server's words as a sentence: "the ask was answered" reads "The ask was answered." */
const sentence = (why) => (why ? `${why[0].toUpperCase()}${why.slice(1)}${why.endsWith(".") ? "" : "."}` : "");
const dropped = (status) => status === 0 || status === 504;

// What a pull request's review says it does, by its event, and what its hold says it is doing.
const VERDICTS = { APPROVE: "your approval", REQUEST_CHANGES: "your request for changes" };
const DOING = { APPROVE: "Approving", REQUEST_CHANGES: "Requesting changes", COMMENT: "Commenting" };

/** "your answer and your 3 comments", "your approval and your 3 comments", "your 3 comments", or "your answer". */
const sentWords = (count, answered, event = null) => [VERDICTS[event] ?? null, answered ? "your answer" : null, count === "no comment" ? null : `your ${count}`].filter(Boolean).join(" and ") || "your review";

const undone = (count, answered, event) => ({ tone: "ok", text: `Undone: ${sentWords(count, answered, event)}, back as ${(answered || VERDICTS[event]) && count === "no comment" ? "it was" : "they were"}.` });

/** What the strip says of a pull request's review `done` that applied, as GitHub takes it or gives it back. */
function postNote(done, words) {
  if (!done) return null;
  if (done.outcome === "refused") return { tone: "fail", text: `Not sent: ${sentence(done.why)} Your drafts and your words stay here.` };
  switch (done.github?.state) {
    case "posted": return { tone: "ok", text: `Posted on GitHub: ${words}.` };
    case "failed": return { tone: "fail", text: `Not posted on GitHub: ${words}. The end says why.` };
    case "unsure": return { tone: "warn", text: `GitHub may have ${words}. The end says what Priory does next.` };
    default: return { tone: "ok", text: `Posting on GitHub: ${words}.` };
  }
}

/** What the strip says while a review is held: a task's goes to its agent and GitHub, a pull request's to GitHub alone. */
const holdWords = (pending, left, agent) => (agent
  ? `Sending ${sentWords(pending.count, pending.answered)}. Nothing goes to the agent or GitHub for ${left} s.`
  : `${DOING[pending.event] ?? DOING.COMMENT}${pending.count === "no comment" ? "" : ` with ${pending.count}`}. Nothing goes to GitHub for ${left} s.`);

/**
 * The send and its undo for task `task`, or for a pull request no task holds, whose review has no
 * `agent`: `pending` is the review in its hold, from this device's tap or from the read after a
 * reload, and `note` what the last send or undo did.
 */
export function useReviewSend({ writes, held, sent = null, reread, agent = true }) {
  const [pending, setPending] = useState(null);
  const [note, setNote] = useState(null);
  const [busy, setBusy] = useState(false);
  // A send whose reply dropped: each later read looks for its call, in the hold or in the sent list,
  // and the note says what the server has once it names the call.
  const [lost, setLost] = useState(null);
  // A hold this device did not start, read after a reload or from another device, shows too.
  // The call of the hold the person undid: its strip goes at once, though the read still holds it.
  const [gone, setGone] = useState(null);
  // A pull request's review that applied: its note follows the post on GitHub, read by read.
  const [followed, setFollowed] = useState(null);
  const shown = useMemo(() => pending ?? (held && held.call !== gone ? { call: held.call, until: Date.parse(held.due), count: countWords(outgoing(held.comments ?? [])), answered: held.ask != null, event: held.event ?? null } : null), [pending, held, gone]);
  const until = shown?.until;
  const holding = shown?.call;
  // What the hold carries, for the note once it applies.
  const holdCount = shown?.count;
  const holdAnswered = shown?.answered;
  const holdEvent = shown?.event;
  useEffect(() => {
    if (until == null) return undefined;
    // The hold ends on the server: the page reads what came of it a moment after, and says why
    // when the server refused it.
    const timer = timers.set(() => {
      setPending(null);
      reread().then((read) => {
        const done = read?.sent?.find((one) => one.call === holding);
        if (done?.outcome === "refused") setNote({ tone: "fail", text: `Not sent: ${sentence(done.why)} Your drafts and your words stay here.` });
        else if (done?.outcome === "applied" && !agent) setFollowed({ call: holding, words: sentWords(holdCount, holdAnswered, holdEvent) });
        else if (done?.outcome === "applied") setNote({ tone: "ok", text: `Sent: ${sentWords(holdCount, holdAnswered, holdEvent)}.` });
      }, () => {});
    }, Math.max(until - Date.now(), 0) + 700);
    return () => timers.clear(timer);
  }, [until, holding, holdCount, holdAnswered, holdEvent, reread, agent]);
  const followedNote = followed ? postNote(sent?.find((one) => one.call === followed.call), followed.words) : null;
  const lostHeld = lost != null && held?.call === lost.call;
  const lostDone = lost ? sent?.find((one) => one.call === lost.call) : null;
  let lostNote = null;
  if (lostDone?.outcome === "applied") lostNote = lost.undo ? { tone: "fail", text: "Too late to undo: the review went out." } : { tone: "ok", text: `Sent: ${sentWords(lost.count, lost.answered, lost.event)}.` };
  else if (lostDone?.outcome === "withdrawn" && lost.undo) lostNote = undone(lost.count, lost.answered, lost.event);
  else if (lostDone) lostNote = { tone: "fail", text: `Not sent: ${lostDone.outcome === "withdrawn" ? "it was undone." : sentence(lostDone.why) || "Priory refused it."} Your drafts stay here.` };
  else if (lost && !lostHeld) lostNote = { tone: "warn", text: "Not confirmed: the connection dropped before Priory answered. This page looks for the review on the server, and says what it finds." };
  // A daemon may apply the send seconds after the reply dropped: the page reads again a while.
  const looking = lost != null && !lostHeld && !lostDone;
  useEffect(() => {
    if (!looking) return undefined;
    let reads = 0;
    const timer = setInterval(() => {
      if (++reads > 20) clearInterval(timer);
      reread().catch(() => {});
    }, 3000);
    return () => clearInterval(timer);
  }, [looking, reread]);
  const send = useCallback(async ({ fields, hold, call = crypto.randomUUID() }) => {
    const body = sendBody({ ...fields, call, hold });
    setNote(null);
    setLost(null);
    setFollowed(null);
    setBusy(true);
    const count = countWords(outgoing(fields.drafts));
    const answered = Boolean(fields.answer);
    const event = fields.event ?? null;
    if (hold) setPending({ call, until: clock() + hold, count, answered, event });
    const failed = await writes.send(body);
    setBusy(false);
    if (failed && dropped(failed.status)) {
      // The server may hold it, send it, or apply it seconds later: "Not confirmed" stays until a
      // read names the call.
      setPending((now) => (now?.call === call ? null : now));
      setLost({ call, count, answered, event });
      reread().catch(() => {});
      return false;
    }
    if (failed) {
      setPending((now) => (now?.call === call ? null : now));
      // An undo that came first refuses the send: that is what the person asked for.
      if (failed.status !== 409 || !/undo/i.test(failed.words)) setNote({ tone: "fail", text: `Not sent: ${failed.words} Your drafts stay here.` });
      return false;
    }
    if (!hold) {
      setNote({ tone: "ok", text: `Sent: ${sentWords(count, answered, event)}.` });
      reread();
    }
    return true;
  }, [writes, reread]);
  const undo = useCallback(async () => {
    if (!shown) return;
    const held = shown;
    const { call, count, answered, event } = held;
    setNote(null);
    setLost(null);
    setPending(null);
    setGone(call);
    const failed = await writes.undo(call);
    if (!failed) setNote(undone(count, answered, event));
    else if (failed.status === 409) setNote({ tone: "fail", text: "Too late to undo: the review went out." });
    else {
      // The review may still be held: the strip and its Undo stay, with the note beside them, as on
      // the Desk, until a read shows the review gone.
      setGone(null);
      setPending((now) => now ?? held);
      setNote({ tone: "fail", text: dropped(failed.status) ? "The connection dropped before Priory confirmed the undo. The strip stays while the review is held: undo it again." : `Could not undo: ${failed.words} The strip stays while the review is held: undo it again.` });
    }
    const read = await reread().catch(() => null);
    if (failed && failed.status !== 409 && read && read.held?.call !== call) {
      // A read that names neither the hold nor the call may come before the send itself lands:
      // the page goes on looking, and says "Undone" only once the server has withdrawn it.
      const done = read.sent?.find((one) => one.call === call);
      setPending((now) => (now?.call === call ? null : now));
      if (done?.outcome === "applied") setNote({ tone: "fail", text: "Too late to undo: the review went out." });
      else if (done?.outcome === "withdrawn") setNote(undone(count, answered, event));
      else {
        setNote(null);
        setLost({ call, count, answered, event, undo: true });
        return;
      }
      setGone(call);
    }
  }, [shown, writes, reread]);
  const clearNote = () => {
    setNote(null);
    setLost(null);
    setFollowed(null);
  };
  return { pending: shown, note: lost ? lostNote : note ?? followedNote, busy, looking, send, undo, clearNote, agent };
}

/** The strip that holds a sent review's undo, wherever the person is on the page. */
export const UndoBar = memo(function UndoBar({ sender }) {
  const [now, setNow] = useState(clock);
  const { pending, note } = sender;
  useEffect(() => {
    if (!pending) return undefined;
    const timer = setInterval(() => setNow(clock()), 250);
    return () => clearInterval(timer);
  }, [pending]);
  if (pending) {
    // Until the first tick, `now` may be older than the tap: the hold never shows more than its 5 s.
    const left = Math.min(HOLD_MS / 1000, secondsLeft({ due: new Date(pending.until).toISOString() }, now));
    return (
      <div className="rvundo" role="status">
        <Countdown at={pending.until - HOLD_MS} ms={HOLD_MS} />
        <span>{holdWords(pending, left, sender.agent)}{note ? <b className="rvundonote">{` ${note.text}`}</b> : null}</span>
        <button type="button" className="btn" aria-keyshortcuts="Z" onClick={sender.undo}>Undo<kbd>Z</kbd></button>
      </div>
    );
  }
  if (!note) return null;
  return <div className={`rvundo ${note.tone}`} role="status"><span>{note.text}</span><button type="button" className="ghost" onClick={sender.clearNote}>Dismiss</button></div>;
});

/** One comment as the end lists it: where it is, then its text. A comment on code opens its lines. */
export const Out = memo(function Out({ draft, number = null, screen, onOpen, said = null }) {
  const where = draft.kind === "line" ? `${marked(draft.path).text} ${linesWords(draft)}` : `${screen ?? `Screenshot ${draft.evidence}`}, pin ${number}`;
  return (
    <li className="outrow" data-sends="">
      {draft.kind === "line" && onOpen ? <button type="button" className="outwhere mono" onClick={() => onOpen(draft)}>{where}</button> : <span className="outwhere mono">{where}</span>}
      <span className="outbody">{draft.body}</span>
      {said ? <small className="outsaid">{said}</small> : null}
    </li>
  );
});

/**
 * "2 more below" at the foot of the end's list, while comments sit under the bottom of `scroller`:
 * a press scrolls to them. The options below the list stay where they are.
 */
export const MoreBelow = memo(function MoreBelow({ scroller, foot, sends }) {
  const [below, setBelow] = useState(0);
  useEffect(() => {
    const element = scroller.current;
    const under = foot.current;
    if (!element) return undefined;
    // Each comment, the summary and the written answer that will go out, under the bottom of the
    // list or of the foot it sits in.
    const hidden = (box) => [...(box?.querySelectorAll("[data-sends]") ?? [])].filter((one) => one.getBoundingClientRect().bottom > box.getBoundingClientRect().bottom - 4).length;
    const count = () => setBelow(hidden(element) + hidden(under));
    count();
    element.addEventListener("scroll", count, { passive: true });
    under?.addEventListener("scroll", count, { passive: true });
    const sizes = new ResizeObserver(count);
    for (const box of [element, under].filter(Boolean)) {
      sizes.observe(box);
      for (const child of box.children) sizes.observe(child);
    }
    return () => {
      element.removeEventListener("scroll", count);
      under?.removeEventListener("scroll", count);
      sizes.disconnect();
    };
  }, [scroller, foot, sends]);
  if (!below) return null;
  const down = () => {
    scroller.current?.scrollBy({ top: scroller.current.clientHeight * 0.8 });
    foot.current?.querySelector(".outwrite[data-sends]")?.scrollIntoView({ block: "nearest" });
  };
  return <button type="button" className="rvmore" onClick={down}><Icon name="chevron-down" size="s15" />{`${below} more below`}</button>;
});

export const Box = memo(function Box({ tone, icon, title, text, children }) {
  return (
    <section className={`outbox ${tone ?? ""}`}>
      <div className="outhead"><Icon name={icon} size="s15" /><div><b>{title}</b>{text ? <p>{text}</p> : null}</div></div>
      {children}
    </section>
  );
});

/** What the latest sent review did, when it left something to do: a copy that did not reach GitHub. */
/** Post again and copy, for a review GitHub does not have. */
export const PostAgain = memo(function PostAgain({ review, onRetry, retrying }) {
  const lines = review.comments.filter((one) => one.kind === "line");
  const copy = () => navigator.clipboard?.writeText(lines.map((one) => `${one.path} ${linesWords(one)}\n${one.body}`).join("\n\n"));
  return (
    <p className="outacts">
      <button type="button" className="btn primary" disabled={retrying} onClick={onRetry}><Icon name="rotate-ccw" size="s15" />{retrying ? "Posting" : "Post the review again"}</button>
      {lines.length ? <button type="button" className="btn" onClick={copy}><Icon name="copy" size="s15" />{`Copy the ${lines.length === 1 ? "comment" : lines.length}`}</button> : null}
    </p>
  );
});

/** A review sent: what the agent and GitHub have. `foot` keeps its buttons for the foot of the page. */
const SentReview = memo(function SentReview({ review, pull, onRetry, retrying, retryNote, foot = false }) {
  const count = review.comments.filter((one) => one.kind === "line").length;
  const github = githubWords(review.github, count);
  const agent = agentWords(review);
  const stuck = review.github.state === "failed" || review.github.state === "unsure";
  return (
    <div className="rvsent">
      <h2>{stuck ? `The agent has your ${review.ask != null ? "answer" : "comments"}. GitHub ${review.github.state === "unsure" ? "may have" : "does not have"} the review.` : "Sent."}</h2>
      {review.ended ? <p className="note">{`You sent it at ${hourOf(review.ended)}. Nothing is lost.`}</p> : null}
      <Box tone={agent.tone} icon={agent.tone === "ok" ? "check" : "triangle-alert"} title={agent.title} text={agent.text} />
      <Box tone={github.tone} icon={github.tone === "ok" ? "check" : github.tone === "danger" ? "circle-x" : "triangle-alert"} title={github.title} text={github.text}>
        {stuck && count ? <ul className="outlist">{review.comments.filter((one) => one.kind === "line").map((one) => <Out key={one.id} draft={one} />)}</ul> : null}
      </Box>
      {review.github.url ? <a className="note" href={review.github.url} rel="noopener noreferrer" target="_blank">Open the review on GitHub<Icon name="external-link" size="s13" /></a> : null}
      {stuck ? (
        <>
          <p className="note">{`The comments stay with this review on ${pull} until GitHub has them. If GitHub refused the token, sign in again with gh auth login on the runner, then post again.`}</p>
          {retryNote ? <p className="note fail" role="status">{retryNote}</p> : null}
          {foot ? null : <PostAgain review={review} onRetry={onRetry} retrying={retrying} />}
        </>
      ) : null}
    </div>
  );
});

/**
 * The end of the review. `review` is the comments read, `ask` the task's open ask, `drafts` the
 * drafts the page shows, `head` the commit on screen, `writing` whether a comment is being written,
 * `screenOf(id)` a screenshot's name, `pr` the pull request, `sender` from `useReviewSend`, and
 * `onBack` goes back to `backTo`, "description" or "diff", `top` the task's head, which stays above, and `strip` the undo strip, which sits over the foot.
 */
/** The end gives its heading the focus once it opens, unless the person is typing in a field. */
export function useHeadingFocus(list) {
  useEffect(() => {
    if (document.activeElement?.closest?.("input, textarea, select, [contenteditable]")) return;
    const heading = list.current?.querySelector("h2");
    if (!heading) return;
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
  }, [list]);
}

export const ReviewEnd = memo(function ReviewEnd({ review, ask, drafts, head, writing, screenOf, pr, sender, onOpen, onBack, writes, readNote, ending, onEnding, onCarried, top = null, strip = null, backTo = "description" }) {
  // The summary and the written answer live in the page, so they outlive the end and an Undo.
  const summing = ending.summary != null;
  const summary = ending.summary ?? "";
  const text = ending.answer;
  const setSummary = (value) => onEnding((now) => ({ ...now, summary: value }));
  const setText = (value) => onEnding((now) => ({ ...now, answer: typeof value === "function" ? value(now.answer) : value }));
  const [armed, setArmed] = useState(null);
  const list = useRef(null);
  useHeadingFocus(list);
  const foot = useRef(null);
  const answerField = useRef(null);
  const summaryField = useRef(null);
  const [retry, setRetry] = useState({ busy: false, note: null });
  const out = outgoing(drafts);
  const pinNumbers = new Map([...pinsOf(drafts).values()].flat().map((pin) => [pin.key, pin.number]));
  const words = countWords(out);
  const login = review?.login;
  const pull = review?.repo ? `${review.repo}#${review.pull_request}` : pr ? `${pr.repo}#${pr.number}` : "the pull request";
  const latest = review?.sent?.[0] ?? null;
  const stuck = latest && latest.outcome === "applied" && (latest.github.state === "failed" || latest.github.state === "unsure");
  const waits = ask && review?.waits?.ask === ask.id ? ask : null;
  // While the page looks for a send whose reply dropped, nothing else sends: a second answer would
  // race the first.
  // A review names the commit it read: until the first fetch shows one, nothing sends.
  const off = !head || Boolean(sender.pending) || sender.busy || sender.looking;
  const armedTimer = useRef(0);
  useEffect(() => () => clearTimeout(armedTimer.current), []);
  // What a tap answers: the ask's revision and options, the drafts and their words, and the head.
  // Options newly drawn take no tap for 600 ms, and a change disarms an armed option.
  // An answer box that opens moves the controls below it: that counts as a change too.
  const shown = JSON.stringify([waits ? optionsShown(waits, false) : null, drafts.map((one) => [one.id, one.body]), head, text != null]);
  const takes = useShownGuard(shown);
  // An option armed on what no longer shows is not armed.
  const armedNow = armed?.shown === shown ? armed : null;

  // The words stay until the review applies: the page clears them once the sent list has its call.
  // The page keeps what this send carried: once it applies, a field clears only while it still
  // holds those words.
  const go = (answer, hold) => {
    const call = crypto.randomUUID();
    onCarried({ call, summary, answer: answer?.text != null ? text : null, ask: waits?.id ?? null });
    sender.send({ fields: { head, drafts, summary, answer }, hold, call });
  };
  const choose = (option, written = false) => {
    if (off) return;
    const answer = { ask: waits.id, revision: waits.revision, ...(written ? { text: option } : { option }), run: !written && runsCommand(waits, option) };
    if (holdable(waits, written ? null : option)) return go(answer, HOLD_MS);
    // An answer that cannot be undone takes a second tap, and goes with no hold.
    const pressed = press(armedNow, waits, option, clock());
    if (pressed.arm) {
      setArmed({ ...pressed.arm, shown });
      clearTimeout(armedTimer.current);
      armedTimer.current = setTimeout(() => setArmed(null), 4000);
    }
    if (pressed.send) {
      setArmed(null);
      go(answer, null);
    }
    return undefined;
  };
  const retryPost = async () => {
    setRetry({ busy: true, note: null });
    const failed = await writes.retry(latest.call);
    setRetry({ busy: false, note: failed ? `Could not post again: ${failed.words}` : null });
  };

  // "Rebase and resolve conflicts" writes its line into the answer, which the person still sends.
  const prefill = (line) => {
    setText((now) => appendLine(now ?? "", line));
    requestAnimationFrame(() => {
      const field = answerField.current;
      field?.focus();
      field?.setSelectionRange(field.value.length, field.value.length);
    });
  };
  const goesWith = words === "no comment" ? "" : ` with ${words}`;
  const nothing = !drafts.length && !waits;
  return (
    <>
      <div className="rvsidescroll rvend" ref={list}>
        {top}
        {onBack ? <button type="button" className="ghost back rvendback" aria-keyshortcuts={backTo === "description" ? "D" : undefined} onClick={onBack}><Icon name="chevron-left" size="s15" />{`The ${backTo}`}</button> : null}
        {stuck && !drafts.length ? <SentReview review={latest} pull={pull} onRetry={retryPost} retrying={retry.busy} retryNote={retry.note} foot /> : (
          <>
            <h2>{waits ? "What your answer sends" : "What your review sends"}</h2>
            {/* A wide screen's head above holds the question; a phone's end says it itself. */}
            {waits && !top ? <p className="rvendq">{waits.question ?? waits.title}</p> : null}
            {readNote ? <p className="note fail" role="status">{readNote}</p> : null}
            {stuck ? <p className="note warn" role="status">{`Your last review did not reach GitHub: ${githubWords(latest.github, 0).text} It stays below, after this one.`}</p> : null}
            {pr?.state === "merged" || pr?.state === "closed" ? <p className="note">{`${pull} is ${pr.state}. Comments still reach the agent, and GitHub shows them on the ${pr.state} pull request.`}</p> : null}
            {nothing ? <p className="note">No drafts yet. Pick lines in the diff, or a point on a screenshot, to write one.</p> : null}
            {out.code.length || summary.trim() ? (
              <Box icon="workflow" title={`To GitHub: one review with ${!out.code.length ? "its summary" : out.code.length === 1 ? "1 comment" : `${out.code.length} comments`}`} text={`On ${pull}, posted as ${login ?? "the runner's gh login, which gh did not name"}${login ? ", the login this Priory uses" : ""}.`}>
                {out.code.length ? <ul className="outlist">{out.code.map((draft) => <Out key={draft.id} draft={draft} onOpen={onOpen} />)}</ul> : null}
              </Box>
            ) : null}
            {drafts.length ? (
              <Box icon="bot" title="To the agent" text={out.code.length ? `The ${out.code.length === 1 ? "comment" : `${out.code.length} comments`} above, with their lines${out.shots.length ? `, and ${out.shots.length === 1 ? "this note" : "these notes"}, for the agent only:` : "."}` : `${out.shots.length === 1 ? "This note" : "These notes"} on screenshots, for the agent only:`}>
                {out.shots.length ? <ul className="outlist">{out.shots.map((draft) => <Out key={draft.id} draft={draft} number={pinNumbers.get(draft.id)} screen={screenOf(draft.evidence)} />)}</ul> : null}
              </Box>
            ) : null}
            {writing ? <p className="note warn">A comment you are writing is not a draft yet: save it to send it.</p> : null}
            {drafts.length || waits ? (summing || summary ? (
              <label className="outsummary" data-sends={summary.trim() ? "" : undefined}><span>Summary, optional<small>GitHub shows it as the review's text, and the agent reads it first.</small></span><textarea className="field" rows={2} value={summary} ref={summaryField} onChange={(event) => setSummary(event.target.value)} /></label>
            ) : (
              <p className="outsummary"><button type="button" className="ghost" onClick={() => {
                setSummary("");
                requestAnimationFrame(() => summaryField.current?.focus());
              }}><Icon name="plus" size="s15" />Add a summary</button><small>GitHub shows it as the review's text, and the agent reads it first.</small></p>
            )) : null}
            {waits && drafts.length ? <p className="note">Sent without an answer, the comments wait on the ask, and the agent reads them with your answer.</p> : null}
            <p className="note">Not sent: which files you viewed. That stays on this device.</p>
            {stuck ? <SentReview review={latest} pull={pull} onRetry={retryPost} retrying={retry.busy} retryNote={retry.note} /> : null}
          </>
        )}
        <MoreBelow scroller={list} foot={foot} sends={`${Boolean(summary.trim())}${Boolean(text?.trim())}`} />
      </div>
      {strip}
      <div className="rvacts rvendacts" ref={foot}>
        {head ? null : <p className="note" role="status">Sending waits for the diff: the first fetch from GitHub still runs.</p>}
        {waits ? (
          <>
            {(waits.options ?? []).map((option, index) => {
              const once = holdable(waits, option);
              const isArmed = armedNow?.text === option;
              const recommended = option === waits.recommendation;
              return <AskOption key={option} option={option} index={index} off={off} armed={isArmed} recommended={recommended} runs={runsCommand(waits, option)}
                label={<span>{isArmed ? `Tap again: ${option}${goesWith}` : `${option}${goesWith}`}<small>{`${recommended ? "Recommended. " : ""}${once ? "5 s to undo." : `It cannot be undone. ${isArmed ? "Tap again to send." : "Tap twice."}${words === "no comment" ? "" : ` The ${words} still go.`}`}`}</small></span>}
                onPress={(event) => takes(event) && choose(option)} />;
            })}
            {waits.takes_text !== false && pr?.state === "open" ? (
              <Rebase pull={pr} repo={pr.repo} onPrefill={prefill} />
            ) : null}
            {text != null ? (
              <div className="outwrite" data-sends={text.trim() ? "" : undefined} {...SEND_SCOPE_PROPS}>
                {ending.revision != null && ending.revision !== waits.revision ? <p className="note warn" role="status">{`You wrote this answer for revision ${ending.revision}. The question changed since: read revision ${waits.revision} before you send it.`}</p> : null}
                <label htmlFor="rvanswer">Your answer<small>{`It goes to the agent only, with ${words === "no comment" ? "your review" : `the ${words}`}. GitHub gets the comments and the summary, not this answer.`}</small></label>
                <textarea id="rvanswer" className="field" rows={2} ref={answerField} value={text} onKeyDown={sendKey} onChange={(event) => setText(event.target.value)} />
                <button type="button" className="btn primary" {...SEND_KEY} disabled={off || !text.trim()} onClick={(event) => takes(event) && choose(text.trim(), true)}>{`Send the answer${goesWith}`}<SendKbd /></button>
              </div>
            ) : null}
            <p className="outmore">
              {/* Once the answer box opens, this button keeps its room, so nothing slides under a second tap. */}
              {waits.takes_text !== false ? <button type="button" className={`ghost${text == null ? "" : " kept"}`} disabled={text != null} aria-hidden={text == null ? undefined : "true"} tabIndex={text == null ? undefined : -1} onClick={() => setText("")}>Write an answer</button> : null}
              {drafts.length ? <button type="button" className="ghost" disabled={off} onClick={(event) => takes(event) && go(null, HOLD_MS)}>{`Send ${words}, answer later`}</button> : null}
              <a className="ghost" href={`/asks/${encodeURIComponent(waits.id)}`}>Open the ask</a>
            </p>
          </>
        ) : drafts.length ? (
          <>
            <button type="button" className="btn primary" disabled={off} onClick={(event) => takes(event) && go(null, HOLD_MS)}>{`Send ${words}`}</button>
            <p className="note">No ask waits: the agent reads them at its next turn. 5 s to undo.</p>
          </>
        ) : stuck ? <PostAgain review={latest} onRetry={retryPost} retrying={retry.busy} />
          : onBack ? <button type="button" className="btn" onClick={onBack}>{`Back to the ${backTo}`}</button> : null}
      </div>
    </>
  );
});
