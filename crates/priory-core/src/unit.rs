//! The daemon's own systemd user unit, checked once at start: a stop of a unit with
//! `KillMode=control-group` kills every process left in its cgroup, the tmux server among them.

use crate::sweep;
use priory_runtime::{cgroup, runtime, slice};
use std::path::Path;

/// In `<home>`: why a stop of the daemon's unit would end live runs.
const UNIT: &str = "unit.json";

/// Says in the log and on the desk what a stop of the daemon's unit would kill, or takes an
/// earlier warning off the desk once it no longer holds.
pub(crate) fn check(home: &Path) {
    let warnings = warnings();
    if warnings.is_empty() {
        sweep::clear(home, UNIT);
        return;
    }
    sweep::note(home, UNIT, warnings.join("; "), true);
}

fn warnings() -> Vec<String> {
    let mut warnings = Vec::new();
    let Some(own) = cgroup::path_of("self") else {
        return warnings;
    };
    let Some(unit) = cgroup::user_service(&own) else {
        return warnings;
    };
    if slice::kill_mode(&unit).is_ok_and(|mode| mode == "control-group") {
        warnings.push(format!(
            "the daemon's unit {unit} has KillMode=control-group, so a stop of it kills every process left in its cgroup: set KillMode=process"
        ));
    }
    if let Some(pid) = runtime::server_pid()
        && cgroup::path_of(&pid).is_some_and(|server| server == own)
    {
        warnings.push(format!(
            "the tmux server {pid} runs in the cgroup of the daemon's unit {unit}, so a stop of it can end every run: restart the server while no run is live"
        ));
    }
    warnings
}

/// What a stop of the daemon's unit would kill, while it holds.
pub(crate) fn banner(home: &Path) -> Option<String> {
    sweep::banner(home, UNIT)
}
