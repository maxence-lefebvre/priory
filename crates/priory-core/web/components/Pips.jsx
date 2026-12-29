// How sure an agent is of its recommendation (DESIGN.md, Desk): three pips, filled to its level,
// alone in a row and with their word in the reader. A state is never said by the pips alone.
import { memo } from "react";
import { pipsOf } from "../desk.js";

/** The pips of `confidence`, and with `word` its word after them; nothing when the agent stated none. */
export const Pips = memo(function Pips({ confidence, word = false }) {
  const filled = pipsOf(confidence);
  if (!filled) return null;
  const said = `${confidence[0].toUpperCase()}${confidence.slice(1)} confidence`;
  const pips = <span className="pips" role="img" aria-label={said} title={said}>{[1, 2, 3].map((n) => <i key={n} className={n <= filled ? "on" : undefined} />)}</span>;
  return word ? <span className="conf">{pips}<span aria-hidden="true">{said}</span></span> : pips;
});
