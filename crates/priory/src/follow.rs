//! `priory attach TASK --read-only --follow`: one read-only view of a task across its runs.

use priory_core::state;
use priory_runtime::runtime;
use std::process::Command;
use std::time::Duration;

/// How often the view checks for the task's next run or its end.
const CHECK: Duration = Duration::from_secs(1);

/// How long a run whose client exited may stay live before the view counts it as a detach.
const DETACH: u32 = 2;

/// Prints the command that follows `task`, after checking the task exists.
pub(crate) fn print(task: i64) -> Result<(), String> {
    state::task_state(&state::open()?, task)?;
    let exe = std::env::current_exe().map_err(|error| format!("this executable: {error}"))?;
    let exe = super::shell_word(&exe.to_string_lossy());
    println!("{exe} attach {task} --read-only --follow");
    Ok(())
}

/// Attaches read-only to each run of `task` in turn, and returns once the task ends or a person
/// detaches. Between runs it prints what the task waits on. It wakes nothing.
pub(crate) fn follow(task: i64) -> Result<(), String> {
    let db = state::open()?;
    // Whether `run` is still live `DETACH` checks after its client exited: the person left it.
    let still_live = |run: i64| {
        (0..DETACH).all(|_| {
            std::thread::sleep(CHECK);
            state::live_run(&db, &state::Attach::Run(run)).is_ok()
        })
    };
    let mut said = None;
    loop {
        let now = state::task_state(&db, task)?;
        if matches!(now.as_str(), "done" | "failed" | "dropped") {
            println!("task {task} {now}");
            return Ok(());
        }
        let live = state::live_run(&db, &state::Attach::Task(task)).ok();
        let view = live.and_then(|run| {
            runtime::attach(&run.tmux, &run.session, true).map(|command| (run.id, command))
        });
        if let Some((run, command)) = view {
            said = None;
            let status = Command::new(&command[0])
                .args(&command[1..])
                .status()
                .map_err(|error| format!("{}: {error}", command[0]))?;
            if !still_live(run) {
                continue;
            }
            if status.success() {
                return Ok(());
            }
            return Err(format!("{} exited with {status}", command[0]));
        }
        let line = waiting(task, &now, state::sleeps_on(&db, task)?);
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
