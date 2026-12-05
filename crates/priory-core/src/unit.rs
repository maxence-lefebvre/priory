//! The daemon's own systemd user unit, checked once at start: a stop of a unit whose `KillMode`
//! is `control-group` or `mixed` kills every process left in its cgroup, the tmux server among them.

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
    let Some(own) = cgroup::path_of("self") else {
        return Vec::new();
    };
    let Some(unit) = cgroup::user_service(&own) else {
        return Vec::new();
    };
    // `process` and `none` signal only the daemon; `control-group` and `mixed` kill the whole cgroup.
    // An empty mode is a unit systemd could not load, whose mode says nothing.
    let Some(mode) = slice::kill_mode(&unit)
        .ok()
        .filter(|mode| !matches!(mode.as_str(), "process" | "none" | ""))
    else {
        return Vec::new();
    };
    let mut warnings = vec![format!(
        "the daemon's unit {unit} has KillMode={mode}, so a stop of it kills every process left in its cgroup: set KillMode=process"
    )];
    if let Some(pid) = runtime::server_pid()
        && cgroup::path_of(&pid).is_some_and(|server| server == own)
    {
        warnings.push(format!(
            "the tmux server {pid} runs in the cgroup of {unit}, so a stop of it ends every run"
        ));
    }
    warnings
}

/// What a stop of the daemon's unit would kill, while it holds.
pub(crate) fn banner(home: &Path) -> Option<String> {
    sweep::banner(home, UNIT)
}
