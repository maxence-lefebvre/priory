use super::*;
use priory_runtime::runtime::Tagged;

/// Every pane Priory tagged, read in one tmux call, or none when the daemon is stopping or tmux
/// gave no answer. Then the start ends no run and kills no session: the tick decides once tmux answers.
pub(super) fn listed() -> Option<Vec<Tagged>> {
    if runtime::stopping() {
        return None;
    }
    runtime::tagged()
        .inspect_err(|error| {
            eprintln!(
                "priory daemon: tmux gave no answer at the start, so it ends no run and stops no kept process: {error}"
            );
        })
        .ok()
}

/// Kills the tmux session of each run that ended, since a crash between ending a run and killing its
/// session leaves its agent running.
pub(super) fn kill_ended(db: &Connection, panes: Option<&[Tagged]>) -> Result<(), Error> {
    let Some(panes) = panes else {
        return Ok(());
    };
    let ended = state::ended_sessions(db)?;
    for pane in panes {
        // Each kill is a tmux call, so a stop leaves the rest to the next start.
        if runtime::stopping() {
            break;
        }
        if ended.contains(&(pane.tmux.clone(), pane.session.clone())) {
            runtime::kill(&pane.tmux);
        }
    }
    Ok(())
}

/// Ends each live run whose pane is gone, as after a reboot or a killed tmux server, and stops each
/// kept process whose pane is gone or that started with another kit.
pub(super) fn end_gone(
    db: &mut Connection,
    trace: &Trace,
    kit: crate::kit::Current<'_>,
    panes: Option<&[Tagged]>,
) -> Result<(), Error> {
    let Some(panes) = panes else {
        return Ok(());
    };
    let live = |tmux: &str, session: &str| {
        panes
            .iter()
            .any(|pane| pane.live && pane.tmux == tmux && pane.session == session)
    };
    for run in state::live(db)? {
        if runtime::stopping() {
            return Ok(());
        }
        if run.harness.as_deref() == Some(crate::cloud::HARNESS) || live(&run.tmux, &run.session) {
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
