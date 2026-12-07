//! The audit sample: one ask in `[auto_answer] audit` that the daemon would answer by its task's
//! `auto_answer` level goes to a person instead, with its confidence hidden until they answer.

use priory_factory::factory::Factory;
use rusqlite::Transaction;

/// Whether the next eligible ask is the sample: the eligible asks before it, answered by `auto` or
/// audited, number one less than a multiple of the factory's `audit`. A count, not a draw, so the
/// sample never depends on what the ask says.
pub(crate) fn samples(tx: &Transaction, factory: &Factory) -> rusqlite::Result<bool> {
    let before: i64 = tx.query_row(
        "SELECT (SELECT count(*) FROM asks WHERE answered_by = ?1) + (SELECT count(*) FROM audits)",
        [crate::tools::AUTO],
        |row| row.get(0),
    )?;
    Ok((before + 1) % i64::from(factory.audit()) == 0)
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
