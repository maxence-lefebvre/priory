// A pull request's checks in the PR section (DESIGN.md, Pull request summary).
import { memo, useState } from "react";
import { STATES } from "../icons.js";
import { checkState, checkSum, stateWords } from "../stack.js";
import { Tile } from "./Icon.jsx";

const CheckRows = ({ checks }) => (checks.length ? <ol className="hist pair">{checks.map((check) => (
  <li key={check.name}><Tile state={checkState(check.conclusion)} size="sm" /><span>{check.name}</span><span>{check.conclusion ? stateWords(check.conclusion) : "running"}</span></li>
))}</ol> : null);

// The checks summed up in one line: the failing and running ones open under it, the rest behind Show.
export const Checks = memo(function Checks({ checks }) {
  const [shown, setShown] = useState(false);
  const sum = checkSum(checks);
  if (!sum) return null;
  const toggle = sum.folded.length ? <button type="button" className="ghost" aria-expanded={shown} onClick={() => setShown(!shown)}>{sum.open.length ? `${shown ? "Hide" : "Show"} ${sum.show}` : shown ? "Hide" : "Show"}</button> : null;
  return (
    <div className="checks">
      <p className="sum"><Tile state={sum.state} size="sm" /><b className={`t-${STATES[sum.state][0]}`}>{sum.head}</b>{sum.rest ? <span>{sum.rest}</span> : null}{sum.open.length ? null : toggle}</p>
      <CheckRows checks={sum.open} />
      {sum.open.length ? toggle : null}
      {shown ? <CheckRows checks={sum.folded} /> : null}
    </div>
  );
});
