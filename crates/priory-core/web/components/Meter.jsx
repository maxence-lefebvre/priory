// The meter (DESIGN.md, Meter): a 6 px bar for a share or a budget, whose words say the same.
import { memo } from "react";

/** `share` runs from 0 to 1; `label` names what it measures, and `text` says its value in words. */
export const Meter = memo(function Meter({ share, label, text }) {
  const percent = Math.round(Math.min(1, Math.max(0, share)) * 1000) / 10;
  return (
    <span className="meter" role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} aria-valuetext={text}>
      <i style={{ width: `${percent}%` }} />
    </span>
  );
});
