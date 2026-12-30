// The parts every list of turns shares (DESIGN.md, Turn marks): the sentence, the group header and the key.
import { Fragment, memo } from "react";
import { hits, keyParts, taskLabel } from "../tasks.js";

/** The words a turn's sentence starts with, by party, as docs/design/whose-turn.md names them. */
const PARTY_WORDS = { stopped: "Stopped", you: "Waits on you", agent: "An agent works", room: "Waits for room", world: "Waits on the world", nobody: "Done" };

const DROPPED = /^dropped(:? |$)/;

/** "Waits on you: which cluster?": the party's words, then the reason in the daemon's own words. */
export const TurnSentence = memo(function TurnSentence({ party, why }) {
  // An ended task's reason starts with "done" or "dropped", which the words then say, as in "dropped
  // by a person". A dropped task is nobody's turn, but it is not done.
  const dropped = party === "nobody" && DROPPED.test(why ?? "");
  const words = dropped ? "Dropped" : PARTY_WORDS[party];
  const rest = why?.replace(dropped ? DROPPED : /^done(: |$)/, "");
  return <p className="turn"><span className="party">{rest ? `${words}:` : words}</span>{rest ? ` ${rest}` : null}</p>;
});

/** A group of rows: its title and a count, or a short note such as "4, drag to reorder". */
export const GroupHeader = /* @__PURE__ */ memo(function GroupHeader({ title, count }) {
  return <h2 className="gh">{title}{count == null ? null : <span className="count">{count}</span>}</h2>;
});

/** `text` from `from` to `end`, each run of the places in `found` in bold. */
export function marked(text, found, from = 0, end = text.length) {
  const parts = [];
  for (let to = from; from < end; from = to) {
    while (to < end && found.has(to) === found.has(from)) to += 1;
    parts.push(found.has(from) ? <b key={from} className="hit">{text.slice(from, to)}</b> : text.slice(from, to));
  }
  return parts;
}

/** A key in mono: its name in full ink, its scheme, team and date quieter, each part whole on a line. `query` marks what a search found. */
export const Key = /* @__PURE__ */ memo(function Key({ value, query }) {
  const label = taskLabel(value);
  const found = new Set(query ? hits(query, label) : null);
  let end = 0;
  return (
    <span className="key">{keyParts(value).map(({ text, quiet }, at) => {
      const from = end;
      end += text.length;
      return <Fragment key={at}>{at ? <wbr /> : null}<span className={quiet ? "quiet" : undefined}>{marked(label, found, from, end)}</span></Fragment>;
    })}</span>
  );
});
