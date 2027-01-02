use crate::room::{self, Share};
use crate::route::{self, Decision};
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::explain;
use priory_factory::factory::{Decider, Effect, Factory, Fair, Loaded, Session, Workflow};
use priory_factory::lanes::{Lanes, Subject};
use priory_intake::intake::{CHECKED, CLOSED_FEEDBACK_DAYS, ISSUE_CLOSED, PR_CLOSED as CLOSED};
use priory_runtime::room::Room;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::BTreeMap;
use std::io::Write;
use std::time::Duration;

pub(crate) const VERSION: i64 = 284;

/// Keeps the `starts` rows of tasks that have not ended. A row of an ended task stays only while
/// a process keeps its worktree folder, so that a revive judges the folder again: it makes nothing,
/// and holds no slot, session, room or upgrade.
pub(crate) const LIVE_START: &str =
    "starts.task IN (SELECT id FROM tasks WHERE state NOT IN ('done', 'failed', 'dropped'))";

/// Three triggers per table that bump the revision in the same transaction as each row change.
macro_rules! bumps {
    ($($table:literal),*) => {
        concat!($(
            "CREATE TRIGGER IF NOT EXISTS revision_", $table, "_insert AFTER INSERT ON ", $table,
            " BEGIN UPDATE revision SET value = value + 1; END;\n",
            "CREATE TRIGGER IF NOT EXISTS revision_", $table, "_update AFTER UPDATE ON ", $table,
            " BEGIN UPDATE revision SET value = value + 1; END;\n",
            "CREATE TRIGGER IF NOT EXISTS revision_", $table, "_delete AFTER DELETE ON ", $table,
            " BEGIN UPDATE revision SET value = value + 1; END;\n",
        )*)
    };
}

/// Three triggers per table that count each row change in `table_revisions`, in the same
/// transaction, so a body kept by its tables knows when one of them changed.
macro_rules! counts {
    ($($table:literal),*) => {
        concat!($(
            "CREATE TRIGGER IF NOT EXISTS count_", $table, "_insert AFTER INSERT ON ", $table,
            " BEGIN INSERT INTO table_revisions VALUES ('", $table,
            "', 1) ON CONFLICT DO UPDATE SET value = value + 1; END;\n",
            "CREATE TRIGGER IF NOT EXISTS count_", $table, "_update AFTER UPDATE ON ", $table,
            " BEGIN INSERT INTO table_revisions VALUES ('", $table,
            "', 1) ON CONFLICT DO UPDATE SET value = value + 1; END;\n",
            "CREATE TRIGGER IF NOT EXISTS count_", $table, "_delete AFTER DELETE ON ", $table,
            " BEGIN INSERT INTO table_revisions VALUES ('", $table,
            "', 1) ON CONFLICT DO UPDATE SET value = value + 1; END;\n",
        )*)
    };
}

mod admission;
mod answers;
mod checkpoint;
mod delivery;
mod dialogs;
mod drained;
mod keys;
mod live;
mod moves;
mod open;
mod order;
mod pause;
mod routing;
mod runs;
mod schema_v1;
mod schema_v141;
mod schema_v197;
mod schema_v198;
mod schema_v252;
mod schema_v257;
mod schema_v261;
mod schema_v50;
mod schema_v99;
mod unpasted;
mod versions;

pub(crate) use admission::*;
pub(crate) use answers::*;
pub(crate) use checkpoint::timed as checkpoints_timed;
pub use delivery::*;
pub(crate) use dialogs::*;
pub(crate) use drained::*;
pub use keys::*;
pub use live::*;
pub use moves::*;
pub use open::*;
pub use order::*;
pub use pause::*;
pub(crate) use routing::*;
pub(crate) use runs::*;
use schema_v1::*;
use schema_v50::*;
use schema_v99::*;
use schema_v141::*;
use schema_v197::*;
use schema_v198::*;
use schema_v252::*;
use schema_v257::*;
use schema_v261::*;
pub(crate) use unpasted::*;
use versions::*;

#[cfg(test)]
mod lost_session_tests;
#[cfg(test)]
mod move_line_tests;

#[cfg(test)]
mod push_kinds;

#[cfg(test)]
mod autopilot_times;

#[cfg(test)]
mod listing_indexes;

#[cfg(test)]
mod pass_indexes;

#[cfg(test)]
mod inbox_lookups;

#[cfg(test)]
mod promises;

#[cfg(test)]
mod ready_within;

#[cfg(test)]
mod migrations;

#[cfg(test)]
mod consult_steps;

#[cfg(test)]
mod undelegable_steps;

#[cfg(test)]
mod probe_heads;
