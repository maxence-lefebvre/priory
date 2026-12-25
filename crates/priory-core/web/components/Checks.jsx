// A pull request's checks in the PR section (DESIGN.md, Pull request summary).
import { memo, useState } from "react";
import { STATES } from "../icons.js";
import { checkState, checkSum, checkWord } from "../stack.js";
import { Tile } from "./Icon.jsx";

// A row reads its state as the sum line does: "failed", "cancelled", "running", "passed" or "skipped",
// and "timed out" for a check that ran out of time.
const CheckRows = ({ checks }) => (checks.length ? <ol className="hist pair">{checks.map((check, at) => (
  <li key={`${check.name}-${at}`}><Tile state={checkState(check.conclusion)} size="sm" /><span>{check.name}</span><span>{checkWord(check)}</span></li>
))}</ol> : null);

// The checks summed up in one line: the failing and running ones open under it, the rest behind Show.
// `ended` says whether no check still runs at the head, which the note on cancelled checks waits for.
export const Checks = memo(function Checks({ checks, ended = true }) {
  const [shown, setShown] = useState(false);
  const sum = checkSum(checks, ended);
  if (!sum) return null;
  const toggle = sum.folded.length ? <button type="button" className="ghost" aria-expanded={shown} aria-label={`${shown ? "Hide" : "Show"} ${sum.show}`} onClick={() => setShown(!shown)}>{sum.open.length ? `${shown ? "Hide" : "Show"} ${sum.show}` : shown ? "Hide" : "Show"}</button> : null;
  return (
    <div className="pr-checks">
      <p className="sum"><Tile state={sum.state} size="sm" /><b className={`t-${STATES[sum.state][0]}`}>{sum.head}</b>{sum.rest ? <span>{sum.rest}</span> : null}{sum.open.length ? null : toggle}</p>
      <CheckRows checks={sum.open} />
      {sum.note ? <p className="note warn">{sum.note}</p> : null}
      {sum.open.length ? toggle : null}
      {shown ? <CheckRows checks={sum.folded} /> : null}
    </div>
  );
});
