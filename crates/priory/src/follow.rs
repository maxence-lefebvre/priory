//! `priory attach TASK --read-only --follow`: one read-only view of a task across its runs.

use priory_core::{listing, state};
use priory_runtime::runtime;
use std::process::Command;
use std::time::Duration;

/// How often the view checks for the task's next run or its end.
const CHECK: Duration = Duration::from_secs(1);

/// Prints the command that follows `task`, after checking the task exists. The command sets the
/// state file, Priory home and tmux folder this process uses, since a view host starts it in a
/// person's login environment, not the daemon's.
pub(crate) fn print(task: i64) -> Result<(), String> {
    state::task_state(&state::read_only()?, task)?;
    let db = state::path()?;
    let db = std::fs::canonicalize(&db).map_err(|error| format!("{}: {error}", db.display()))?;
    let exe = std::env::current_exe().map_err(|error| format!("this executable: {error}"))?;
    let set = |name: &str, path: &std::path::Path| {
        format!("{name}={}", super::shell_word(&path.to_string_lossy()))
    };
    println!(
        "env -u TMUX {} {} {} {} attach {task} --read-only --follow",
        set("PRIORY_DB", &db),
        set(
            "PRIORY_HOME",
            &std::path::absolute(runtime::home()).map_err(|error| error.to_string())?
        ),
        set("TMUX_TMPDIR", &runtime::tmux_tmpdir()?),
        super::shell_word(&exe.to_string_lossy()),
    );
    Ok(())
}

/// Attaches read-only to each run of `task` in turn, and returns once the task ends or a person
/// detaches. Between runs it prints what the task waits on. It wakes nothing.
pub(crate) fn follow(task: i64) -> Result<(), String> {
    let db = state::read_only()?;
    let mut said = None;
    loop {
        let now = state::task_state(&db, task)?;
        if matches!(now.as_str(), "done" | "failed" | "dropped") {
            println!("task {task} {now}");
            return Ok(());
        }
        let live = state::live_run(&db, &state::Attach::Task(task)).ok();
        let view = live.and_then(|run| {
            runtime::attach(&run.tmux, &run.session, true).map(|command| (run, command))
        });
        if let Some((run, command)) = view {
            said = None;
            let status = Command::new(&command[0])
                .args(&command[1..])
                .status()
                .map_err(|error| format!("{}: {error}", command[0]))?;
            // A detach leaves the session's pane running; a run that ended or was killed does not,
            // even before the daemon writes its end.
            let detached = runtime::pane(&run.tmux, &run.session).live().is_some()
                && state::live_run(&db, &state::Attach::Run(run.id)).is_ok();
            if !detached {
                continue;
            }
            if status.success() {
                return Ok(());
            }
            return Err(format!("{} exited with {status}", command[0]));
        }
        let line =
            listing::visible(&waiting(task, &now, state::sleeps_on(&db, task)?)).into_owned();
        if said.as_ref() != Some(&line) {
            println!("{line}");
            said = Some(line);
        }
        std::thread::sleep(CHECK);
    }
}
/// The status line of `task` in state `now`, which sleeps `on` those asks and waits, with no run.
fn waiting(task: i64, now: &str, on: Vec<String>) -> String {
    if now == "asleep" && !on.is_empty() {
        format!(
            "task {task} asleep: waits on {}; reattaches when its next run starts",
            on.join(", ")
        )
    } else {
        format!("task {task} is {now}; reattaches when its next run starts")
    }
}
