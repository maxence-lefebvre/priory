use super::*;

/// Pauses admissions with `reason`: no queued task starts until `unpause`, or until `until`, an RFC
/// 3339 UTC time to the second. A second pause keeps the first one's start and takes the new
/// reason and end.
pub fn pause(
    db: &Connection,
    reason: Option<&str>,
    until: Option<&str>,
) -> rusqlite::Result<String> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    lift_ended(&tx)?;
    tx.execute(
        &format!(
            "INSERT INTO pause (id, reason, since) VALUES (1, ?1, {NOW})
             ON CONFLICT (id) DO UPDATE SET reason = ?1"
        ),
        [reason],
    )?;
    match until {
        Some(until) => tx.execute(
            "INSERT INTO pause_ends (id, since, until) SELECT 1, since, ?1 FROM pause WHERE true
             ON CONFLICT (id) DO UPDATE SET since = excluded.since, until = ?1",
            [until],
        )?,
        None => tx.execute("DELETE FROM pause_ends", [])?,
    };
    tx.commit()?;
    Ok(match until {
        Some(until) => {
            format!(
                "priory is paused until {until}: no queued task starts before then or `priory unpause`"
            )
        }
        None => "priory is paused: no queued task starts until `priory unpause`".to_owned(),
    })
}

/// Ends the pause, so queued tasks start again.
pub fn unpause(db: &Connection) -> rusqlite::Result<String> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    lift_ended(&tx)?;
    tx.execute("DELETE FROM pause_ends", [])?;
    let deleted = tx.execute("DELETE FROM pause", [])?;
    tx.commit()?;
    Ok(match deleted {
        0 => "priory was not paused".to_owned(),
        _ => "priory is unpaused".to_owned(),
    })
}

/// The time a pause's end is compared with: `PRIORY_NOW` when set, so a test can stand at any time.
fn pause_clock() -> String {
    priory_intake::intake::now()
        .unwrap_or_else(|_| priory_runtime::clock::wall())
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// The pause if it still holds at `?1`: one without an end, or one whose end is later.
const HOLDING: &str =
    "FROM pause LEFT JOIN pause_ends USING (id, since) WHERE until IS NULL OR until > ?1";

/// Deletes a pause whose end has passed, and logs that it ended. Readers skip such a pause anyway,
/// so this only tidies the row.
pub(crate) fn lift_pause(db: &Connection) -> rusqlite::Result<()> {
    let ended: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM pause_ends WHERE until <= ?1)",
        [pause_clock()],
        |row| row.get(0),
    )?;
    if !ended {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    lift_ended(&tx)?;
    tx.commit()
}

/// Deletes a pause whose end has passed, inside a transaction that a `pause` or `unpause` shares.
fn lift_ended(db: &Transaction) -> rusqlite::Result<()> {
    let ended: Option<(String, String)> = db
        .query_row(
            "DELETE FROM pause_ends WHERE until <= ?1 RETURNING until, since",
            [pause_clock()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((until, since)) = ended
        && db.execute("DELETE FROM pause WHERE since = ?1", [&since])? > 0
    {
        eprintln!("priory: the pause ended at {until}");
    }
    Ok(())
}

/// Whether a pause holds admissions now.
pub(crate) fn is_paused(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        &format!("SELECT EXISTS (SELECT 1 {HOLDING})"),
        [pause_clock()],
        |row| row.get(0),
    )
}

/// Marks `task` ready again after a lifted hold, a revive or a reopen, so a pause holds it until its
/// next run. A task left asleep is not marked: an event that wakes it later is no restart.
pub(crate) fn restart(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM restarted WHERE task = ?1", [task])?;
    tx.execute(
        "INSERT INTO restarted (task, after)
         SELECT ?1, coalesce((SELECT max(id) FROM runs WHERE task = ?1), 0)
         FROM tasks WHERE id = ?1 AND state IN ('ready', 'running')",
        [task],
    )
    .map(drop)
}

/// Why a queued task waits while admissions are paused:
/// `waits: priory is paused[ until <end>][: <reason>]`.
pub(crate) fn paused(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &format!(
            "SELECT 'waits: priory is paused' || coalesce(' until ' || until, '')
               || coalesce(': ' || reason, '') {HOLDING}"
        ),
        [pause_clock()],
        |row| row.get(0),
    )
    .optional()
}

/// The socket line of `POST /api/seen`: `{"seen": {"person": ..., "at": ...}}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenLine {
    pub seen: Visit,
}

/// How long a person stays away before their next look starts a new visit.
pub const NEW_VISIT: std::time::Duration = std::time::Duration::from_secs(3600);

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visit {
    pub person: String,
    pub at: jiff::Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<i64>,
    /// Whether a person was behind the look: a key or pointer input in the last minutes, or a page
    /// that just came into view. Only such a look moves History's line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
}

/// Records that `person` looked at the desk at `at`, so its Since you looked starts there, or at
/// task `task`, which clears that task's changed mark. A time no later than the visit changes
/// nothing, so a stale client cannot move it back and a repeat bumps no revision. Whole seconds,
/// as inbox times are: the desk lists events from the visit's second on, so an event in that
/// second shows again rather than never.
///
/// An active look, one with a person behind it ([`Visit::active`]), that comes [`NEW_VISIT`] or more after the
/// one before it starts a new visit: the time of that earlier look becomes the line History's Since
/// I looked counts from. A look inside it leaves the line, so every device and tab counts from the
/// same line until the person is away again. A look with no person behind it, such as a Desk left
/// on screen all night, neither moves nor measures the line. `at` is now at most, so a clock ahead
/// cannot freeze the line.
pub fn seen(db: &Connection, visit: &Visit) -> rusqlite::Result<String> {
    let (person, at) = (
        &visit.person,
        visit
            .at
            .min(priory_runtime::clock::wall())
            .strftime("%Y-%m-%dT%H:%M:%SZ")
            .to_string(),
    );
    let Some(task) = visit.task else {
        let tx = db.unchecked_transaction()?;
        if visit.active {
            tx.execute(
                "INSERT INTO visit_lines (person, line, looked) VALUES (?1, NULL, ?2)
                 ON CONFLICT (person) DO UPDATE SET
                   line = CASE WHEN unixepoch(excluded.looked) - unixepoch(looked) >= ?3
                     THEN looked ELSE line END,
                   looked = max(looked, excluded.looked)",
                params![person, at, NEW_VISIT.as_secs() as i64],
            )?;
        }
        tx.execute(
            "INSERT INTO visits (person, seen) VALUES (?1, ?2)
             ON CONFLICT (person) DO UPDATE SET seen = excluded.seen WHERE excluded.seen > seen",
            [person, &at],
        )?;
        tx.commit()?;
        return Ok(format!("{person} looked at {at}"));
    };
    db.execute(
        "INSERT INTO task_visits (person, task, seen) VALUES (?1, ?2, ?3)
         ON CONFLICT (person, task) DO UPDATE SET seen = excluded.seen WHERE excluded.seen > seen",
        params![person, task, at],
    )?;
    Ok(format!("{person} looked at task {task} at {at}"))
}

/// The desk's line while admissions are paused, `paused since <since>[ until <end>][: <reason>]`,
/// and the pause's end.
pub fn pause_banner(db: &Connection) -> rusqlite::Result<Option<(String, Option<String>)>> {
    db.query_row(
        &format!(
            "SELECT 'paused since ' || since || coalesce(' until ' || until, '')
               || coalesce(': ' || reason, ''), until {HOLDING}"
        ),
        [pause_clock()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// The task whose live run holds `agent`'s shared session, which runs one turn at a time.
pub(super) fn serving(db: &Connection, agent: &str) -> rusqlite::Result<Option<i64>> {
    db.query_row(
        // A start whose worktree a thread makes holds the session as its run will.
        &format!(
            "SELECT task FROM runs WHERE agent = ?1 AND ended IS NULL
             UNION ALL SELECT task FROM starts WHERE agent = ?1 AND {} LIMIT 1",
            super::LIVE_START
        ),
        [agent],
        |row| row.get(0),
    )
    .optional()
}
