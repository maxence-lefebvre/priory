// The seconds left to a second tap, as a ring that empties (DESIGN.md, Motion). Under reduced motion it stays full.
import { memo, useState } from "react";

// The ring starts where the arming tap left it, and a redraw never restarts it.
export const Countdown = memo(function Countdown({ at }) {
  const [delay] = useState(() => `-${Date.now() - at}ms`);
  return (
    <svg className="drain" viewBox="0 0 24 24" aria-hidden="true">
      <circle className="track" cx="12" cy="12" r="9" />
      <circle cx="12" cy="12" r="9" pathLength="100" style={{ animationDelay: delay }} />
    </svg>
  );
});
