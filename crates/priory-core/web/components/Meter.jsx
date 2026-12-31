// The meter (DESIGN.md, Meter): a 6 px bar for a share or a budget, whose words say the same. A plan
// usage meter adds the cap line, the hatch past it where new runs wait, the pace tick and a state.
import { memo } from "react";

const clamp = (value) => Math.round(Math.min(100, Math.max(0, value)) * 10) / 10;

/**
 * `share` runs from 0 to 1, or is null with no reading; `label` names what it measures, and `text`
 * says its value in words. `cap` and `pace` are percents, `state` the usage state that colours the
 * fill, and `size` `gauge` (the top bar's) or `big` (the detail's). A `hidden` meter is drawn only:
 * the words beside it say it to a screen reader.
 */
export const Meter = memo(function Meter({ share, label, text, cap = null, pace = null, state = null, size = null, hidden = false }) {
  const kind = ["meter", size, state ? `m-${state}` : null].filter(Boolean).join(" ");
  const named = hidden ? { "aria-hidden": "true" } : null;
  if (share == null) return <span className={`${kind} m-none`} {...(named ?? { role: "img", "aria-label": `${label}: ${text}` })} />;
  const percent = clamp(share * 100);
  return (
    <span className={kind} {...(named ?? { role: "meter", "aria-label": label, "aria-valuemin": 0, "aria-valuemax": 100, "aria-valuenow": percent, "aria-valuetext": text })}>
      <i style={{ width: `${percent}%` }} />
      {cap != null ? <><span className="hatch" style={{ left: `${clamp(cap)}%` }} /><span className="cap" style={{ left: `${clamp(cap)}%` }} /></> : null}
      {pace != null ? <span className="pace" style={{ left: `${clamp(pace)}%` }} /> : null}
    </span>
  );
});
