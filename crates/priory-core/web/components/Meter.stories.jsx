import { Meter } from "./Meter.jsx";

const SHARES = [[0, "No cost yet"], [0.12, "12% of this week's cost"], [0.65, "65% of this week's cost"], [1, "All of this week's cost"]];

export default {
  title: "Meter",
  component: Meter,
  render: () => (
    <ul style={{ listStyle: "none", margin: 0, padding: 16, display: "grid", gap: 12 }}>
      {SHARES.map(([share, text]) => <li key={share} style={{ display: "flex", gap: 12, alignItems: "center" }}><Meter share={share} label="Build" text={text} /><span>{text}</span></li>)}
    </ul>
  ),
};

/** Empty, a part and full, each with its value in words beside it and for screen readers. */
export const Shares = {};
