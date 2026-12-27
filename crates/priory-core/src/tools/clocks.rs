//! How long a checks gate's checks have been undecided at the head they run on
//! (docs/daemon/waits.md#checks-that-stay-pending).

use super::*;

/// How many `ci_timeout`s a gate's checks may stay undecided in all, across heads, before a person
/// is asked, so a worker or bot that pushes again and again cannot put the ask off for ever.
pub(super) const SPENT_BOUND: u32 = 3;

/// When the clock of gate `?1` started: its `since`, or when the gate was stored.
const SINCE: &str = "coalesce(since, (SELECT created FROM waits WHERE id = ?1))";

/// Records whether gate `wait`'s checks at `head` are green, and keeps its clock: checks that turn
/// undecided start it, at a new head or after green, and green stops it.
pub(super) fn set_green(
    tx: &Transaction,
    wait: i64,
    green: bool,
    head: &str,
) -> rusqlite::Result<()> {
    let elapsed =
        format!("CAST(round((julianday('now') - julianday({SINCE})) * 86400) AS INTEGER)");
    // A gate with no clock yet, as one stored before the clock, runs from when it was stored,
    // unless it was green.
    tx.execute(
        "INSERT OR IGNORE INTO gate_clocks (wait, head, decided)
         SELECT id, ?2, green IS 1 FROM waits WHERE id = ?1",
        params![wait, head],
    )?;
    tx.execute(
        "UPDATE waits SET green = ?2 WHERE id = ?1",
        params![wait, green],
    )?;
    if green {
        let stop = format!(
            "UPDATE gate_clocks SET spent_s = spent_s + {elapsed}, decided = 1
             WHERE wait = ?1 AND NOT decided"
        );
        return tx.execute(&stop, [wait]).map(drop);
    }
    let start = format!(
        "UPDATE gate_clocks SET spent_s = spent_s + CASE WHEN decided THEN 0 ELSE {elapsed} END,
           since = {NOW}, head = ?2, decided = 0
         WHERE wait = ?1 AND (decided OR head IS NOT ?2)"
    );
    tx.execute(&start, params![wait, head]).map(drop)
}

/// A gate whose checks stayed undecided past the timeout.
pub(super) struct Overdue {
    pub(super) wait: i64,
    pub(super) task: i64,
    pub(super) resource: String,
    /// The commit the gate's result pinned, if any.
    pub(super) commit: Option<String>,
    /// The head the checks are undecided at: the clock's, else the pinned commit.
    pub(super) head: Option<String>,
    /// How long they have been undecided at that head.
    pub(super) pending: std::time::Duration,
    /// How long they were undecided at earlier heads.
    pub(super) spent: std::time::Duration,
}

/// The open, not green gates of tasks still going whose checks have been undecided for `timeout`
/// at their head, or for `SPENT_BOUND` timeouts in all. A gate with no clock counts from when it
/// was stored.
pub(super) fn overdue(
    tx: &Transaction,
    timeout: std::time::Duration,
    wait: Option<i64>,
) -> rusqlite::Result<Vec<Overdue>> {
    let since = "coalesce(gate_clocks.since, waits.created)";
    tx.prepare(&format!(
        "SELECT * FROM (
           SELECT waits.id, waits.task, waits.resource, waits.head_sha,
             coalesce(gate_clocks.head, waits.head_sha),
             CAST(round((julianday('now') - julianday({since})) * 86400) AS INTEGER) AS pending,
             coalesce(gate_clocks.spent_s, 0) AS spent
           FROM waits JOIN tasks ON tasks.id = waits.task
           LEFT JOIN gate_clocks ON gate_clocks.wait = waits.id
           WHERE waits.daemon AND waits.kind = 'checks' AND waits.fired IS NULL
             AND waits.withdrawn IS NULL AND waits.green IS NOT 1
             AND waits.id NOT IN (SELECT wait FROM parked_gates)
             AND tasks.state NOT IN ('done', 'failed', 'dropped')
             AND gate_clocks.decided IS NOT 1 AND (?2 IS NULL OR waits.id = ?2))
         WHERE pending >= ?1 OR pending + spent >= ?1 * {SPENT_BOUND}
         ORDER BY id"
    ))?
    .query_map(params![timeout.as_secs() as i64, wait], |row| {
        let seconds = |at| {
            row.get::<_, i64>(at)
                .map(|seconds| std::time::Duration::from_secs(seconds.max(0) as u64))
        };
        Ok(Overdue {
            wait: row.get(0)?,
            task: row.get(1)?,
            resource: row.get(2)?,
            commit: row.get(3)?,
            head: row.get(4)?,
            pending: seconds(5)?,
            spent: seconds(6)?,
        })
    })?
    .collect()
}

/// `duration` to the minute, such as `2m`, `1h` or `1h 5m`, or in seconds under a minute.
pub(super) fn span(duration: std::time::Duration) -> String {
    let minutes = duration.as_secs() / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => format!("{}s", duration.as_secs()),
        (0, minutes) => format!("{minutes}m"),
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h {minutes}m"),
    }
}
