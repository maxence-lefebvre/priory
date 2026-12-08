//! The deletes of `priory log compact`, which reach journal messages that every reader has read,
//! and no other message.

use std::path::PathBuf;
use std::time::Duration;

use herdr_bus::{Bus, Seq};
use rusqlite::{TransactionBehavior, params};

use super::{Compact, Result};
use crate::intake::{JOURNAL_APPENDED, JOURNAL_PRUNED, JOURNAL_PUT};

/// The only message types a compaction deletes.
pub const JOURNAL_TYPES: [&str; 3] = [JOURNAL_APPENDED, JOURNAL_PUT, JOURNAL_PRUNED];

/// The herdr-bus schema version whose tables `HerdrBus` deletes from.
const SCHEMA: i64 = 2;

/// A herdr-bus file, which offers no delete of its own, so a compaction writes it directly.
pub struct HerdrBus(pub PathBuf);

impl Compact for HerdrBus {
    fn cursors(&self, output: &str) -> Result<Vec<(String, Seq)>> {
        let bus = Bus::open(&self.0)?;
        // herdr-bus names a consumer `name@bus-id`; a file copied from another machine keeps its id.
        Ok(bus
            .connections()?
            .into_iter()
            .filter(|connection| connection.output == output || connection.output == herdr_bus::TAP)
            .map(|connection| {
                let name = connection.consumer.split('@').next().unwrap_or_default();
                (name.to_owned(), connection.cursor)
            })
            .collect())
    }

    fn delete_journal(&self, output: &str, seqs: &[Seq]) -> Result<usize> {
        // Opening it as a bus first migrates it, or refuses a newer file.
        drop(Bus::open(&self.0)?);
        let mut sql = rusqlite::Connection::open(&self.0)?;
        sql.busy_timeout(Duration::from_secs(5))?;
        let tx = sql.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version != SCHEMA {
            return Err(format!(
                "{} is herdr-bus schema {version}, and priory log compact knows only {SCHEMA}",
                self.0.display()
            )
            .into());
        }
        let delete = format!(
            "DELETE FROM messages WHERE output = ?1 AND seq = ?2 AND type IN ('{}')
               AND seq <= (SELECT min(cursor) FROM connections WHERE output IN (?1, '{}'))
               AND seq NOT IN (SELECT seq FROM requests)",
            JOURNAL_TYPES.join("', '"),
            herdr_bus::TAP
        );
        let mut deleted = 0;
        for seq in seqs {
            deleted += tx.execute(&delete, params![output, seq.0])?;
        }
        tx.commit()?;
        Ok(deleted)
    }

    fn retire(&self, consumer: &str, output: &str) -> Result<bool> {
        let bus = Bus::open(&self.0)?;
        let mut retired = false;
        for connection in bus.connections()? {
            let name = connection.consumer.split('@').next().unwrap_or_default();
            if name == consumer && connection.output == output {
                bus.disconnect(connection.id)?;
                retired = true;
            }
        }
        Ok(retired)
    }
}
