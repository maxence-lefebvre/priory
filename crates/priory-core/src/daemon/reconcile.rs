use super::*;
use priory_runtime::runtime::Tagged;

/// Runs the start's pane checks on every pane Priory tagged, read in one tmux call. Returns false,
/// and checks nothing, when the daemon is stopping or tmux gave no answer: each tick asks again, and
/// checks no pane of its own until these ran.
pub(super) fn check(
    db: &mut Connection,
    trace: &Trace,
    kit: crate::kit::Current<'_>,
) -> Result<bool, Error> {
    if runtime::stopping() {
        return Ok(false);
    }
    let panes = match runtime::tagged() {
        Ok(panes) => panes,
        Err(error) => {
            eprintln!(
                "priory daemon: tmux gave no answer to the start's pane checks, so the daemon ends no run and stops no kept process until it does: {error}"
            );
            return Ok(false);
        }
    };
    kill_ended(db, &panes)?;
    end_gone(db, trace, kit, &panes)?;
    Ok(true)
}

/// Kills the tmux session of each run or idle compaction that ended, read in one tmux call, as a
/// start's `new-session` that got no answer may make after it failed. Returns false when tmux gave
/// no answer or the sweep did not finish.
pub(super) fn sweep(db: &Connection) -> Result<bool, Error> {
    match runtime::tagged() {
        Ok(panes) => kill_ended(db, &panes),
        Err(_) => Ok(false),
    }
}

/// Kills the tmux session of each run or idle compaction that ended, since a crash between ending
/// it and killing its session leaves its agent running. Returns false when a stop or a kill that
/// got no answer left the rest to a later call.
fn kill_ended(db: &Connection, panes: &[Tagged]) -> Result<bool, Error> {
    let ended = state::ended_sessions(db)?;
    for pane in panes {
        // Each kill is a tmux call, so a stop leaves the rest to the next start.
        if runtime::stopping() {
            return Ok(false);
        }
        if ended.contains(&(pane.tmux.clone(), pane.session.clone()))
            && !runtime::killed(&pane.tmux)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Ends each live run whose pane is gone, as after a reboot or a killed tmux server, and stops each
/// kept process whose pane is gone or that started with another kit. A ready run whose pane is
/// listed dead had an agent that quit while its server ran on: unless its result, ask or wait
/// settles it, the tick ends it as an exit.
fn end_gone(
    db: &mut Connection,
    trace: &Trace,
    kit: crate::kit::Current<'_>,
    panes: &[Tagged],
) -> Result<(), Error> {
    let listed = |tmux: &str, session: &str, live: bool| {
        panes
            .iter()
            .any(|pane| (pane.live || !live) && pane.tmux == tmux && pane.session == session)
    };
    let live = |tmux: &str, session: &str| listed(tmux, session, true);
    for run in state::live(db)? {
        if runtime::stopping() {
            return Ok(());
        }
        if run.harness.as_deref() == Some(crate::cloud::HARNESS) || live(&run.tmux, &run.session) {
            continue;
        }
        // An agent that quit after its SessionStart, while its server ran on, settles here or exits
        // on the tick; one that never started is lost, as its start never ran.
        if run.ready && listed(&run.tmux, &run.session, false) {
            if tools::gone(db, &run.session, trace)? {
                runtime::kill(&run.tmux);
            }
            continue;
        }
        runtime::kill(&run.tmux);
        if !tools::gone(db, &run.session, trace)? {
            tools::lost(db, trace, &run.session, &run.tmux)?;
        }
    }
    for held in crate::kept::all(db)? {
        if runtime::stopping() {
            return Ok(());
        }
        let reason = match live(&held.tmux, &held.session) {
            false => crate::kept::Stop::Pane,
            true if kept_kit(db, trace.factory, kit, &held)? => continue,
            true => crate::kept::Stop::Kit,
        };
        if let Some(tmux) = crate::kept::stop(db, trace, held.task, reason, None)? {
            runtime::kill(&tmux);
        }
    }
    Ok(())
}
