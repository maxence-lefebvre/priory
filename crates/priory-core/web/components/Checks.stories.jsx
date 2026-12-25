import { Checks } from "./Checks.jsx";

const run = (name, conclusion) => ({ name, conclusion });
const passed = ["changes", "lint", "build", "docs", "postgres", "live-upgrade", "test (1)", "test (2)", "test (3)"].map((name) => run(name, "success"));

export default {
  title: "Checks",
  component: Checks,
  render: (args) => <div style={{ padding: 16, maxWidth: 720 }}><Checks {...args} /></div>,
};

/** A cancel that no run replaced, with nothing failed: the rows say cancelled and the note asks for a rerun. */
export const Cancelled = { args: { checks: [...passed, run("test (4)", "cancelled"), run("check", "cancelled"), run("deploy", "skipped")] } };

/** A real failure beside cancelled siblings stays first, with no rerun note. */
export const FailedBesideCancelled = { args: { checks: [...passed, run("test (5)", "failure"), run("test (6)", "cancelled"), run("test (7)", "cancelled")] } };

/** A failure alone, as before. */
export const Failed = { args: { checks: [...passed, run("test (4)", "failure"), run("check", "failure")] } };
