//! What a `--once` beside a live daemon of the same state file leaves to that daemon.

use super::*;

/// Records that the daemon holding its lock under `home` serves the factory in `factory.dir`.
pub(super) fn record(db: &Connection, factory: &Factory, home: &Path) -> Result<(), Error> {
    db.execute(
        "INSERT INTO daemon_factory (id, folder, home) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET folder = excluded.folder, home = excluded.home
           WHERE folder IS NOT excluded.folder OR home IS NOT excluded.home",
        [folder(&factory.dir), folder(home)],
    )?;
    Ok(())
}

/// Whether a live daemon serves this state file: the one its last daemon recorded, or else one of
/// `home`. Refuses a factory other than that daemon's, before `--once` writes anything.
pub(super) fn live(db: &Connection, factory: &Factory, home: &Path) -> Result<bool, Error> {
    let recorded: Option<(String, String)> = db
        .query_row(
            "SELECT folder, home FROM daemon_factory WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((serves, its_home)) = recorded else {
        return Ok(runtime::daemon_locked(home));
    };
    if !runtime::daemon_locked(Path::new(&its_home)) {
        return Ok(false);
    }
    let given = folder(&factory.dir);
    if given != serves {
        let db = state::path()?;
        return Err(format!(
            "a daemon runs on the state file {} (PRIORY_DB) with the factory in {serves}, \
             not {given}: --once changed nothing. Unset PRIORY_DB, or name a state file of this \
             factory's own",
            db.display()
        )
        .into());
    }
    Ok(true)
}

/// The writes a daemon makes from its factory before it routes, which a `--once` beside a live
/// daemon leaves to that daemon.
pub(super) fn settings(
    db: &mut Connection,
    factory: &Factory,
    trace: &Trace,
    embedder: Option<&str>,
) -> Result<(), Error> {
    tools::backfill_endings(db, &factory.workflows)?;
    state::bands(db, &factory.bands(), factory.age())?;
    state::fairness(db, factory.fair(), &factory.lanes().weights())?;
    state::pattern_least(db, factory.pattern_least())?;
    state::irreversible_asks(db, &factory.workflows)?;
    state::undelegable_asks(db, &factory.workflows)?;
    state::written_steps(db, &factory.workflows)?;
    state::step_stages(db, &factory.workflows)?;
    state::wake_bands(db, &factory.workflows)?;
    search::configure(db, embedder)?;
    runners::name(db, trace.runner.as_deref(), false)?;
    crate::runbook::fold::replay(db, factory)?;
    Ok(())
}

fn folder(path: &Path) -> String {
    std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_owned())
        .display()
        .to_string()
}
