// The ladder (DESIGN.md, Ladder): a task's workflow or a runbook as one list of steps, each rung a
// 26 px arch with its state in words, so colour never says it alone.
import { Fragment, memo } from "react";
import { Icon } from "./Icon.jsx";

const GLYPH = { done: "check", running: "play", yours: "hand", stopped: "octagon-alert", held: "pause", waiting: "hourglass", skipped: "minus", dropped: "x" };

/**
 * One step as ladder.js builds it, numbered `number` until a state draws its glyph. `children` draw
 * under its head and `tools` at its head's end. The current rung is marked as the current step.
 */
export const Rung = memo(function Rung({ rung, number, className, tools, children }) {
  return (
    <li className={`rung${className ? ` ${className}` : ""}`} data-state={rung.state} aria-current={rung.current ? "step" : undefined}>
      <span className="rnode" aria-hidden="true">{GLYPH[rung.state] ? <Icon name={GLYPH[rung.state]} size="s15" /> : number}</span>
      <div className="rgbody">
        <div className="rghead">
          <span className="rtitle">{rung.title}</span>
          {rung.lock ? <Icon name="lock" size="s13" label="irreversible" /> : null}
          <span className="rword">{rung.word}</span>
          {rung.facts?.length ? <small className="rfacts">{rung.facts.map((fact, index) => <Fragment key={index}>{index ? " · " : null}<span>{fact}</span></Fragment>)}</small> : null}
          {tools}
        </div>
        {rung.note ? <p className="rnote">{rung.note}</p> : null}
        {children}
      </div>
    </li>
  );
});

/** A list of rungs with nothing beside them, as a task's workflow draws. */
export const Ladder = memo(function Ladder({ label, rungs }) {
  return <ol className="ladder" aria-label={label}>{rungs.map((rung, index) => <Rung key={rung.id} rung={rung} number={index + 1} />)}</ol>;
});

/** One 6 px part per rung, in its state's colour; the words beside it say the same. */
export const Segments = memo(function Segments({ rungs }) {
  return <span className="segments" aria-hidden="true">{rungs.map((rung, index) => <i key={index} data-state={rung.state} />)}</span>;
});
