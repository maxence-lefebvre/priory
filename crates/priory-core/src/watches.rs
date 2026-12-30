//! What this runner's intake would watch, posted on the log so an intake on another machine polls
//! for it.

use crate::shared::tables::{self, Marks, Used};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_intake::intake::WATCH_POSTED;
use rusqlite::Connection;
use serde_json::json;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// How long a changed list waits after the last posting, so a busy runner posts a few times a
/// minute at most.
const SETTLE: Duration = Duration::from_secs(30);
/// How often an unchanged list is posted again: an intake forgets a posting 7 days old.
const AGAIN: Duration = Duration::from_secs(24 * 60 * 60);
/// How long computed lists stand while the tables they read count the same. Their time windows
/// only drop entries, so a late compute costs the intake an extra poll at most.
const RECOMPUTE: Duration = Duration::from_secs(60);

/// A watched resource, the time the intake reads it from, its rank, whether only a runbook's
/// pull request step names it, and whether it is a wait or hold on a pull request no active task works on.
type Watched = ((String, String, u8), bool, bool);

/// The watch list and the pull requests active tasks work on, as `state::watched` and
/// `state::worked` give them.
type Lists = (Vec<(String, String, u8)>, BTreeSet<String>);

/// Lists as computed, with the tables they read at that time, and when.
struct Computed {
    lists: Lists,
    used: Used,
    at: Instant,
}

/// The watches this daemon last posted, and when, and the lists they came from.
#[derive(Default)]
pub(crate) struct Posted {
    last: Option<(Vec<Watched>, Instant)>,
    computed: Option<Computed>,
}

#[cfg(test)]
impl Posted {
    /// Moves the last posting `SETTLE` back, as a pass that long after it sees it.
    pub(crate) fn settled(&mut self) {
        if let Some((_, at)) = &mut self.last {
            *at = at.checked_sub(SETTLE).expect("the clock runs past SETTLE");
        }
    }
}

/// The lists, computed again only when a table they read changed or `RECOMPUTE` passed.
fn lists(db: &Connection, computed: &mut Option<Computed>) -> rusqlite::Result<Lists> {
    // Read before the lists, so a write in between makes the next pass compute again.
    let marks = Marks::read(db)?;
    if let Some(kept) = computed
        .as_ref()
        .filter(|kept| priory_runtime::clock::since(kept.at) < RECOMPUTE && marks.stand(&kept.used))
    {
        return Ok(kept.lists.clone());
    }
    let (lists, read) = tables::recorded(db, || -> rusqlite::Result<Lists> {
        Ok((crate::state::watched(db)?, crate::state::worked(db)?))
    });
    let lists = lists?;
    let used = match read {
        Some(mut read) => {
            // An event only drops a branch from the list, and a close that adds a pull request
            // writes its closed subscription in the same transaction.
            read.remove("inbox");
            marks.used(db, &read)?
        }
        None => None,
    };
    *computed = used.map(|used| Computed {
        lists: lists.clone(),
        used,
        at: priory_runtime::clock::instant(),
    });
    Ok(lists)
}

/// Queues this runner's watches as `priory.watch.posted` on the first call after a start, when
/// they changed at least `SETTLE` after the last posting, and every `AGAIN`. `runners` names the
/// runner files, which say who holds each runbook.
pub(crate) fn post(
    db: &mut Connection,
    runner: &str,
    runners: &BTreeSet<String>,
    now: Timestamp,
    posted: &mut Posted,
) -> rusqlite::Result<()> {
    if posted
        .last
        .as_ref()
        .is_some_and(|(_, at)| priory_runtime::clock::since(*at) < SETTLE)
    {
        return Ok(());
    }
    let held = crate::runbook::held::watches(db, runner, runners)?;
    let (watched, worked) = lists(db, &mut posted.computed)?;
    let watches: Vec<Watched> = (watched.into_iter())
        .map(|watch| {
            let pull = watch.0.starts_with("github:") && watch.0.contains('#');
            let only_waits = pull && watch.2 == 0 && !worked.contains(&watch.0);
            (watch, false, only_waits)
        })
        .chain(held.into_iter().map(|watch| (watch, true, false)))
        .collect();
    let last = posted
        .last
        .as_ref()
        .map(|(last, at)| (last.as_slice(), priory_runtime::clock::since(*at)));
    if !due(last, &watches) {
        return Ok(());
    }
    let listed: Vec<_> = watches
        .iter()
        .map(|((resource, since, rank), runbook, only_waits)| {
            let mut watch = json!({ "resource": resource, "since": since, "rank": rank });
            if *runbook {
                watch["runbook"] = json!(true);
            }
            if *only_waits {
                watch["only_waits"] = json!(true);
            }
            watch
        })
        .collect();
    let data = json!({ "runner": runner, "watches": listed });
    let tx = db.transaction()?;
    let message = Message::new(WATCH_POSTED, data).subject(runner).time(now);
    crate::runners::send(&tx, &message)?;
    tx.commit()?;
    posted.last = Some((watches, priory_runtime::clock::instant()));
    Ok(())
}

/// Whether `watches` go out, given the last posting and how long ago it was: on start, when they
/// changed `SETTLE` after it, and every `AGAIN`.
fn due(last: Option<(&[Watched], Duration)>, watches: &[Watched]) -> bool {
    last.is_none_or(|(posted, ago)| ago >= SETTLE && (posted != watches || ago >= AGAIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_posts_at_once_and_a_second_pass_within_the_settle_time_posts_nothing() {
        let db = &mut crate::state::memory();
        let mut posted = Posted::default();
        let queued = |db: &Connection| -> i64 {
            db.query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
                .unwrap()
        };

        let runners = BTreeSet::new();
        post(
            db,
            "a",
            &runners,
            priory_runtime::clock::wall(),
            &mut posted,
        )
        .unwrap();
        post(
            db,
            "a",
            &runners,
            priory_runtime::clock::wall(),
            &mut posted,
        )
        .unwrap();

        assert_eq!(queued(db), 1);
    }

    thread_local! {
        static LIST_READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// How often `post` runs the watch list's query.
    fn list_reads(db: &mut Connection, posted: &mut Posted) -> u32 {
        fn count(event: rusqlite::trace::TraceEvent<'_>) {
            if let rusqlite::trace::TraceEvent::Stmt(_, sql) = event
                && sql.contains("closed_subscriptions.rowid")
            {
                LIST_READS.set(LIST_READS.get() + 1);
            }
        }
        LIST_READS.set(0);
        db.trace_v2(
            rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
            Some(count),
        );
        post(
            db,
            "a",
            &BTreeSet::new(),
            priory_runtime::clock::wall(),
            posted,
        )
        .unwrap();
        db.trace_v2(rusqlite::trace::TraceEventCodes::empty(), None);
        LIST_READS.get()
    }

    #[test]
    fn an_unchanged_state_is_read_once_and_a_new_wait_on_the_next_pass_past_the_settle_time() {
        let db = &mut crate::state::memory();
        let mut posted = Posted::default();
        let first = list_reads(db, &mut posted);
        posted.settled();
        let unchanged = list_reads(db, &mut posted);
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'github:o/n#1', 'w', 's', 'asleep', 't', 's');
             INSERT INTO waits (task, run, kind, resource) VALUES (1, 1, 'pull_request', 'github:o/n#5');",
        )
        .unwrap();
        posted.settled();
        let after_the_wait = list_reads(db, &mut posted);
        let sent: String = db
            .query_row(
                "SELECT message FROM sends ORDER BY rowid DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();

        assert_eq!((first, unchanged, after_the_wait), (1, 0, 1));
        assert!(sent.contains("github:o/n#5"), "{sent}");
    }

    #[test]
    fn a_change_waits_for_the_settle_time_and_an_unchanged_list_for_a_day() {
        let one = [(
            (
                "github:o/n#1".to_owned(),
                "2026-11-26T10:00:00Z".to_owned(),
                0,
            ),
            false,
            false,
        )];
        let second = Duration::from_secs(1);

        assert!(due(None, &one));
        assert!(!due(Some((&[], SETTLE - second)), &one));
        assert!(due(Some((&[], SETTLE)), &one));
        assert!(!due(Some((&one, AGAIN - second)), &one));
        assert!(due(Some((&one, AGAIN)), &one));
    }

    #[test]
    fn a_closed_pull_request_of_a_task_done_6_days_ago_is_watched_last_and_one_done_8_days_ago_is_not()
     {
        let db = crate::state::memory();
        for (task, days) in [(1, 6), (2, 8)] {
            db.execute(
                "INSERT INTO tasks (key, workflow, step, state, trigger, source)
                 VALUES (?1, 'w', 'done', 'done', 't', 's')",
                [format!("github:o/n#{task}")],
            )
            .unwrap();
            db.execute(
                "UPDATE tasks SET changed = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?2) WHERE id = ?1",
                rusqlite::params![task, format!("-{days} days")],
            )
            .unwrap();
            let pull = 10 + task;
            db.execute(
                "INSERT INTO closed_subscriptions (task, resource, created)
                 VALUES (?1, ?2, '2026-11-26T10:00:00Z')",
                rusqlite::params![task, format!("github:o/n#{pull}")],
            )
            .unwrap();
            db.execute(
                "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
                 VALUES (?1, 'github.pull_request.closed', ?2, '2026-11-26T10:00:00Z', ?3, '[]', 'kept')",
                rusqlite::params![
                    format!("close-{task}"),
                    format!("o/n#{pull}"),
                    json!({ "repo": "o/n", "pull_request": pull, "merged": true }).to_string()
                ],
            )
            .unwrap();
        }
        // An issue's close ends its subscriptions too, but the intake reads no review on an issue.
        db.execute(
            "INSERT INTO closed_subscriptions (task, resource, created)
             VALUES (1, 'github:o/n#30', '2026-11-26T10:00:00Z')",
            [],
        )
        .unwrap();

        let closed: Vec<_> = crate::state::watched(&db)
            .unwrap()
            .into_iter()
            .filter(|(_, _, rank)| *rank == 3)
            .collect();

        assert_eq!(
            closed,
            [(
                "github:o/n#11".to_owned(),
                "2026-11-26T10:00:00Z".to_owned(),
                3
            )]
        );
    }

    /// Task 1 on github:o/n#1, done at `done`, whose merged pull request github:o/n#11 closed.
    fn done_with_a_merged_pull(db: &rusqlite::Connection, done: &str) {
        db.execute_batch(&format!(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('github:o/n#1', 'w', 'done', 'done', 't', 's');
             UPDATE tasks SET changed = {done} WHERE id = 1;
             INSERT INTO closed_subscriptions (task, resource, created)
               VALUES (1, 'github:o/n#11', '2026-11-01T09:00:00Z');
             INSERT INTO inbox (id, type, subject, time, data, links, outcome)
               VALUES ('close', 'github.pull_request.closed', 'o/n#11', '2026-11-01T09:00:00Z',
                 '{{\"repo\":\"o/n\",\"pull_request\":11,\"merged\":true}}', '[]', 'kept');"
        ))
        .unwrap();
    }

    fn watches_closed(db: &rusqlite::Connection) -> bool {
        crate::state::watched(db)
            .unwrap()
            .iter()
            .any(|(resource, _, rank)| resource == "github:o/n#11" && *rank == 3)
    }

    #[test]
    fn a_closed_pull_request_stays_watched_past_7_days_so_feedback_written_before_then_is_read() {
        let db = crate::state::memory();
        done_with_a_merged_pull(
            &db,
            "strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-7 days', '-1 hours')",
        );

        assert!(watches_closed(&db));
    }

    #[test]
    fn feedback_on_a_merged_pull_request_reopens_its_task_only_when_written_under_7_days_after_done()
     {
        let mut db = crate::state::memory();
        done_with_a_merged_pull(&db, "'2026-11-01T10:00:00.000Z'");
        let comment = |at: &str| {
            herdr_bus::Message::new(
                priory_intake::intake::COMMENTED,
                json!({ "repo": "o/n", "pull_request": 11, "pull_state": "merged" }),
            )
            .time(at.parse().unwrap())
        };
        let tx = db.transaction().unwrap();

        let reopened = ["2026-11-08T09:59:59Z", "2026-11-08T10:00:00Z"]
            .map(|at| crate::tools::reopenable(&tx, &comment(at)).unwrap());

        assert_eq!(reopened, [Some(1), None]);
    }

    #[test]
    fn a_linear_pool_item_is_watched_from_its_entry_so_a_label_edit_reaches_its_zone() {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO pool_items (pool, key, id, request, zone, entered)
             VALUES ('backlog', 'linear:ENG-5', 'r-1', '{}', 'red', '2026-12-01T10:00:00Z'),
               ('errors', 'sentry:42', 'r-2', '{}', 'red', '2026-12-01T10:00:00Z');",
        )
        .unwrap();

        assert_eq!(
            crate::state::watched(&db).unwrap(),
            [(
                "linear:ENG-5".to_owned(),
                "2026-12-01T10:00:00Z".to_owned(),
                2
            )]
        );
    }
}
