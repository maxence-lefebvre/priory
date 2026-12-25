import { Mark } from "./Mark.jsx";

const KINDS = ["you", "agent", "room", "world", "done", "stopped", "auto"];

export default {
  title: "Turn/Mark",
  component: Mark,
  render: () => (
    <ul style={{ listStyle: "none", margin: 0, padding: 16, display: "grid", gap: 12 }}>
      {KINDS.map((kind) => <li key={kind} style={{ display: "flex", gap: 12, alignItems: "center" }}><Mark kind={kind} /><span>{kind}</span></li>)}
      <li style={{ display: "flex", gap: 12, alignItems: "center" }}><Mark kind="auto" label="Autopilot answered" /><span>auto, named for autopilot</span></li>
    </ul>
  ),
};

/** Every shape, each with its name for screen readers. Under reduced motion the agent's arc stands still. */
export const Every = {};
