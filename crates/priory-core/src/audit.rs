//! The audit sample: one ask in `[auto_answer] audit` that the daemon would answer by its task's
//! `auto_answer` level goes to a person instead, with its confidence hidden until they answer.

use rusqlite::{OptionalExtension, Transaction, params};

/// Whether the next eligible ask of `task` is the sample. The eligible asks of each trigger and
/// level run in blocks of `one_in`, the factory's `audit`, and each block samples the one ask at a position
/// drawn when the block starts. So each trigger gets one sample in N, whatever the others ask, and
/// neither the ask's text nor a listing tells which ask it will be.
pub(crate) fn samples(tx: &Transaction, one_in: u32, task: i64) -> rusqlite::Result<bool> {
    let (trigger, level): (String, String) = tx.query_row(
        "SELECT trigger, coalesce(auto_answer, '') FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let one_in = i64::from(one_in);
    let block: Option<(i64, i64)> = tx
        .query_row(
            "SELECT seen, pick FROM audit_blocks WHERE trigger = ?1 AND level = ?2",
            [&trigger, &level],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    // A block ends after N asks, and a changed N starts a new one.
    let (seen, pick) = match block {
        Some((seen, pick)) if seen < one_in && pick < one_in => (seen, pick),
        _ => (0, draw(one_in)),
    };
    tx.execute(
        "INSERT INTO audit_blocks (trigger, level, seen, pick) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (trigger, level) DO UPDATE SET seen = excluded.seen, pick = excluded.pick",
        params![trigger, level, seen + 1, pick],
    )?;
    Ok(seen == pick)
}

/// A position in a block of `one_in`, from the operating system's random source.
fn draw(one_in: i64) -> i64 {
    let random = uuid::Uuid::new_v4().as_u128() % one_in.unsigned_abs() as u128;
    i64::try_from(random).expect("a position below an i64 fits one")
}

/// Marks `ask` as the audit sample.
pub(crate) fn mark(tx: &Transaction, ask: i64) -> rusqlite::Result<()> {
    tx.execute("INSERT OR IGNORE INTO audits (ask) VALUES (?1)", [ask])
        .map(drop)
}

/// Whether `ask` is an audit sample.
pub(crate) fn of(tx: &Transaction, ask: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM audits WHERE ask = ?1)",
        [ask],
        |row| row.get(0),
    )
}

/// The SQL that reads `asks.<column>`, null while the ask is an open audit sample.
pub(crate) fn hidden(column: &str) -> String {
    format!(
        "CASE WHEN asks.answer IS NULL AND EXISTS (SELECT 1 FROM audits WHERE audits.ask = asks.id)
           THEN NULL ELSE asks.{column} END"
    )
}

/// The SQL that reads whether the ask is an audit sample: false until it is answered, so an open
/// sample lists as any ordinary ask.
pub(crate) const ANSWERED_SAMPLE: &str = "(asks.answer IS NOT NULL
   AND EXISTS (SELECT 1 FROM audits WHERE audits.ask = asks.id))";

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples `task` once and says whether it was the sample.
    fn sample(db: &mut rusqlite::Connection, one_in: u32, task: i64) -> bool {
        let tx = db.transaction().unwrap();
        let sampled = samples(&tx, one_in, task).unwrap();
        tx.commit().unwrap();
        sampled
    }

    #[test]
    fn each_trigger_gets_one_sample_per_block_whatever_the_other_asks() {
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source, auto_answer)
               VALUES ('a', 'w', 's', 'running', 'busy', 'e', 'high'),
                      ('b', 'w', 's', 'running', 'quiet', 'e', 'high');",
        )
        .unwrap();
        let mut positions = std::collections::BTreeSet::new();
        for _ in 0..64 {
            // Three asks of the busy trigger come between each two of the quiet one.
            let mut busy = Vec::new();
            let mut quiet = Vec::new();
            for _ in 0..2 {
                busy.extend((0..3).map(|_| sample(&mut db, 2, 1)));
                quiet.push(sample(&mut db, 2, 2));
            }
            assert_eq!(quiet.iter().filter(|&&sampled| sampled).count(), 1);
            assert_eq!(busy.iter().filter(|&&sampled| sampled).count(), 3);
            positions.insert(quiet.iter().position(|&sampled| sampled));
        }
        assert_eq!(positions.len(), 2, "the sample's place in a block is drawn");
    }
}
