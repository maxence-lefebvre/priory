// Whose turn it is, as a 16 px shape with a name (DESIGN.md, Turn marks): the silhouette says it before the colour does.
import { memo } from "react";

const SHAPES = {
  you: { name: "Yours", draw: <circle cx="8" cy="8" r="6.25" /> },
  agent: { name: "An agent works", draw: <circle cx="8" cy="8" r="5.5" pathLength="100" strokeDasharray="70 30" /> },
  room: { name: "Waits for room", draw: <circle cx="8" cy="8" r="5.25" /> },
  world: { name: "Waits on the world", draw: <path d="M4.5 2.75h7M4.5 13.25h7M5.5 2.75v1.6L8 8l2.5-3.65v-1.6M5.5 13.25v-1.6L8 8l2.5 3.65v1.6" /> },
  done: { name: "Done", draw: <path d="m3.25 8.5 3.1 3.1 6.4-6.9" /> },
  stopped: { name: "Stopped", draw: <><rect x="2" y="2" width="12" height="12" rx="3" /><path d="M5 8h6" /></> },
  auto: { name: "Answered for you", draw: <path d="m3.5 4.5 3.5 3.5-3.5 3.5M8.5 4.5 12 8l-3.5 3.5" /> },
};

/** The mark of each party of a turn; `nobody` is a task that ended. */
export const PARTY_MARK = { you: "you", agent: "agent", room: "room", world: "world", nobody: "done" };

/** `kind` is a key of SHAPES. `label` replaces its name, as "Autopilot answered" names the double chevron. */
export const Mark = memo(function Mark({ kind, label }) {
  const shape = SHAPES[kind];
  return <svg className={`mk ${kind}`} viewBox="0 0 16 16" role="img" aria-label={label ?? shape.name}>{shape.draw}</svg>;
});
