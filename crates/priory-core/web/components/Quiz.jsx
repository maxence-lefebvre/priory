// The guide's quiz (DESIGN.md, Review): a reading aid that blocks nothing. Its keys, 1 to 4, Enter and
// S, act only while the quiz holds the focus, so no key of it ever answers the ask.
import { memo, useState } from "react";
import { createPortal } from "react-dom";
import { marked } from "../diffs.js";
import { visible } from "../md.js";
import { failureWords } from "../session.js";
import { Icon } from "./Icon.jsx";
import { Markdown } from "./Md.jsx";

const short = (sha) => String(sha ?? "").slice(0, 7);
const at = (cite) => (!cite?.range ? "" : cite.range.start === cite.range.end ? `line ${cite.range.start}` : `lines ${cite.range.start} to ${cite.range.end}`);
const citeName = (cite) => (cite ? marked(cite.file?.path ?? cite.name).text : "");

/**
 * `questions` of the guide, `answers` the server's by question id, `cited` each question's lines as
 * placed on the diff on screen, `score` from guide.js. `onAnswer(id, option)` resolves with the
 * server's grade, `onCite(cite)` shows a question's lines, `onSkip` leaves the quiz. `foot`, an
 * element of the page's foot, holds the quiz's buttons, so none of them is ever under the fold.
 * React carries a key on them to the quiz's own handler through the portal.
 */
export const Quiz = memo(function Quiz({ questions, answers, first, cited, score, head, stepOf, onAnswer, onCite, onSkip, onRetake, wide, foot = null }) {
  const firstOpen = questions.findIndex((question) => !answers?.[question.id]);
  const [index, setIndex] = useState(firstOpen < 0 ? questions.length : firstOpen);
  const [picked, setPicked] = useState(null);
  const [graded, setGraded] = useState(null);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState(null);
  const question = questions[index];
  const cite = cited[index];
  const move = (next) => {
    setIndex(next);
    setPicked(null);
    setGraded(null);
    setError(null);
  };
  const check = async () => {
    if (picked == null || sending) return;
    setSending(true);
    setError(null);
    try {
      const reply = await onAnswer(question.id, picked);
      setGraded({ option: picked, ...reply });
      if (!reply.right && cite?.file && wide) onCite(cite);
    } catch (failed) {
      setError(`Not checked: ${failureWords(failed)}.`);
    } finally {
      setSending(false);
    }
  };
  const again = () => {
    onRetake();
    move(0);
  };
  const enter = () => {
    if (!graded) return check();
    if (graded.right) return move(index + 1);
    setGraded(null);
    setPicked(null);
    return undefined;
  };
  const acts = (buttons) => (foot ? createPortal(buttons, foot) : <div className="gdacts">{buttons}</div>);
  const onKeyDown = (event) => {
    if (event.metaKey || event.ctrlKey || event.altKey || event.target.closest?.("a, input, textarea")) return;
    const number = Number(event.key);
    if (question && !graded && Number.isInteger(number) && number >= 1 && number <= question.options.length) setPicked(number - 1);
    // Enter on an option checks it: the button's own click would only pick it again.
    else if (event.key === "Enter" && question && (event.target.closest?.("button") === null || event.target.closest?.(".qzopt"))) enter();
    else if ((event.key === "s" || event.key === "S") && question) onSkip();
    else if ((event.key === "r" || event.key === "R") && !question) again();
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  if (!question) {
    return (
      // oxlint-disable-next-line jsx-a11y/no-noninteractive-element-interactions -- the quiz's keys act only while it holds the focus
      <section className="qz" aria-labelledby="qz-title" tabIndex={-1} onKeyDown={onKeyDown}>
        <p className="gdof">Quiz, done</p>
        <h2 id="qz-title">{`${score.right} of ${score.total} right at the first try`}</h2>
        <p>{`The pass mark is ${score.pass}, so this ${score.passed ? "passes" : "does not pass"}. It changes nothing: your answer was never waiting on it.`}</p>
        <ol className="qzdone">{questions.map((one, n) => {
          const right = one.id in first ? first[one.id] : answers?.[one.id]?.right;
          return (
            <li key={one.id} className={right ? undefined : "no"}>
              <Icon name={right ? "check" : "x"} size="s15" />
              <div><b>{`${n + 1}. ${right ? "Right" : answers?.[one.id] ? "Wrong at first" : "Not answered"}`}</b><Markdown text={one.question} strict blocks={false} />
                {cited[n]?.file ? <button type="button" className="linkish mono" onClick={() => onCite(cited[n])}>{`${citeName(cited[n])}:${cited[n].range?.start ?? ""}`}</button> : null}</div>
            </li>
          );
        })}</ol>
        <p className="gdnote">{`The score belongs to commit ${short(head)} and this guide. A push or a new guide resets it. It stays on this machine.`}</p>
        {acts(<button type="button" className="btn secondary" onClick={again}>Take it again <kbd>R</kbd></button>)}
      </section>
    );
  }
  const wrong = graded && !graded.right;
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-element-interactions -- the quiz's keys act only while it holds the focus
    <section className="qz" aria-labelledby="qz-title" tabIndex={-1} onKeyDown={onKeyDown}>
      <p className="gdof">{`Quiz, question ${index + 1} of ${questions.length}`}</p>
      <p className="gdnote">A reading aid. It never blocks your answer or a merge.</p>
      <h2 id="qz-title"><Markdown text={question.question} strict blocks={false} inline /></h2>
      <div className="qzopts" role="radiogroup" aria-labelledby="qz-title">
        {question.options.map((option, n) => {
          const no = wrong && graded.option === n;
          const yes = graded?.right && graded.option === n;
          return (
            <button key={n} type="button" role="radio" aria-checked={picked === n} disabled={Boolean(graded)} className={`qzopt${no ? " no" : ""}${yes ? " yes" : ""}`} onClick={() => setPicked(n)}>
              <span className="qzradio" aria-hidden="true">{no ? <Icon name="x" size="s15" /> : yes ? <Icon name="check" size="s15" /> : null}</span>
              {/* Plain text: a tap meant to pick must never follow a link out of the page. */}
              <span className="qztext">{visible(String(option))}</span>
              {no ? <span className="qzword">Not this one</span> : yes ? <span className="qzword">Right</span> : <kbd aria-hidden="true">{n + 1}</kbd>}
            </button>
          );
        })}
      </div>
      {graded ? (
        <div className={`qzwhy${wrong ? " no" : ""}`} role="status">
          {wrong && cite?.file ? <p><b>{`The answer is on ${at(cite)} of `}<span className="mono">{citeName(cite)}</span>{stepOf(cite) ? `, in step ${stepOf(cite)}` : ""}{". "}</b>{wide ? "The diff moved to it." : <button type="button" className="linkish" onClick={() => onCite(cite)}>Show the line</button>}</p> : null}
          {wrong && cite?.unplaced ? <p>A push moved the lines that show the answer, and where they sit now could not be read.</p> : null}
          {graded.right ? <p><b>Right.</b></p> : null}
          {graded.why ? <Markdown text={String(graded.why)} strict blocks={false} /> : null}
        </div>
      ) : null}
      {error ? <p className="note fail" role="alert">{error}</p> : null}
      {acts(<>
        {!graded ? <button type="button" className="btn primary" disabled={picked == null || sending} onClick={check}>{sending ? <><span className="busy" aria-hidden="true" />Checking</> : <>Check <kbd>Enter</kbd></>}</button>
          : graded.right ? <button type="button" className="btn primary" onClick={() => move(index + 1)}>{index + 1 < questions.length ? "Next question" : "See the score"} <kbd>Enter</kbd></button>
          : <button type="button" className="btn primary" onClick={enter}>Try again <kbd>Enter</kbd></button>}
        {wrong ? <button type="button" className="btn secondary" onClick={() => move(index + 1)}>{index + 1 < questions.length ? "Next question" : "See the score"}</button> : null}
        <button type="button" className="btn secondary" onClick={onSkip}>Skip <kbd>S</kbd></button>
      </>)}
    </section>
  );
});
