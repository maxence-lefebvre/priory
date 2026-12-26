// The parts every list of turns shares (DESIGN.md, Turn marks): the sentence, the group header and the key.
import { Fragment, memo } from "react";
import { keyParts } from "../tasks.js";

/** The words a turn's sentence starts with, by party, as docs/design/whose-turn.md names them. */
export const PARTY_WORDS = { you: "Waits on you", agent: "An agent works", room: "Waits for room", world: "Waits on the world", nobody: "Done" };

/** "Waits on you: which cluster?": the party's words, then the reason in the daemon's own words. */
export const TurnSentence = memo(function TurnSentence({ party, why }) {
  // A done task's reason starts with "done", which the party's words already say.
  const rest = why?.replace(/^done(: |$)/, "");
  return <p className="turn"><span className="party">{rest ? `${PARTY_WORDS[party]}:` : PARTY_WORDS[party]}</span>{rest ? ` ${rest}` : null}</p>;
});

/** A group of rows: its title and a count, or a short note such as "4, drag to reorder". */
export const GroupHeader = /* @__PURE__ */ memo(function GroupHeader({ title, count }) {
  return <h2 className="gh">{title}{count == null ? null : <span className="count">{count}</span>}</h2>;
});

/** A key in mono: its name in full ink, its scheme, team and date quieter, each part whole on a line. */
export const Key = /* @__PURE__ */ memo(function Key({ value }) {
  return (
    <span className="key">{keyParts(value).map(({ text, quiet }, at) => (
      <Fragment key={at}>{at ? <wbr /> : null}<span className={quiet ? "quiet" : undefined}>{text}</span></Fragment>
    ))}</span>
  );
});
