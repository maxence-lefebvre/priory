// A queue jam's parts (DESIGN.md, Desk): what holds the room, as the daemon lists it.
import { memo } from "react";
import { clock } from "../times.js";
import { Key } from "./Turn.jsx";

/** What a holder holds and since when, such as "grant since 14:02" or "sweeper's run since 13:40". */
const held = (holder) => {
  const what = holder.holds === "grant" ? "grant" : `${holder.is ? `${holder.is}'s ` : ""}run`;
  const since = holder.since ? ` since ${clock(holder.since)}` : "";
  return `${what}${since}${holder.marked ? ", stops at its next turn end" : ""}`;
};

/** Who holds it: the task's key and title, or the daemon's name for it, such as "a person". */
const Who = ({ holder }) => {
  if (holder.holds === "runs") return <span>{`${holder.count} runs promise ${holder.memory}`}</span>;
  const named = holder.name ?? "a task";
  const name = holder.key ? <Key value={holder.key} /> : <span>{named[0].toUpperCase() + named.slice(1)}</span>;
  return <span>{name}{holder.title ? ` ${holder.title}` : null} <span className="quiet">{held(holder)}</span></span>;
};

/** A jam's holders, one a line, largest first, each with the memory it holds; none draws nothing. */
export const Holders = memo(function Holders({ holders }) {
  if (!holders?.length) return null;
  return <ul className="holders" aria-label="What holds the room">{holders.map((holder, at) => <li key={at}><Who holder={holder} /><span className="num">{holder.memory}</span></li>)}</ul>;
});
