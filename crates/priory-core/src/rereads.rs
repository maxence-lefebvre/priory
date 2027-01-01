//! Which open pull request waits the daemon reads again, so a close event the intake lost while
//! the daemon runs cannot leave a wait open for good (docs/daemon/waits.md#waits).

use std::time::Duration;

use herdr_bus::Message;
use priory_intake::intake::PR_CLOSED;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// How long a wait ages after its last read before the daemon reads it again, in seconds.
pub(crate) const AFTER: i64 = 30 * 60;

/// How many reads one sweep starts at most.
pub(crate) const PER_SWEEP: usize = 5;

/// How often the daemon sweeps the open waits for stale ones.
pub(crate) const EVERY: Duration = Duration::from_secs(60);

/// An open pull request wait the daemon has read before.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Read {
    pub(crate) wait: i64,
    /// The wait's age now, in seconds.
    pub(crate) age: i64,
    /// The wait's age when its last read started, in seconds.
    pub(crate) read_at: i64,
    /// Whether a read of it still runs.
    pub(crate) running: bool,
}

/// The waits to read again: those with no read running that aged `AFTER` since their last read,
/// stalest first, at most `PER_SWEEP`.
pub(crate) fn due(reads: &[Read]) -> Vec<i64> {
    let mut stale: Vec<_> = reads
        .iter()
        .filter(|read| !read.running && read.age - read.read_at >= AFTER)
        .collect();
    stale.sort_by_key(|read| (std::cmp::Reverse(read.age - read.read_at), read.wait));
    stale
        .into_iter()
        .take(PER_SWEEP)
        .map(|read| read.wait)
        .collect()
}

/// The close of the pull request of the daemon's open checks gate `gate`, which the intake lost,
/// when `state`, its read on GitHub, is `MERGED` or `CLOSED`. The daemon records it as the intake's
/// own close, so the gate's judge decides from it, stacks included. Its branch and base come from
/// the gate's task's stack, which a restack keeps current, else from the newest pull request event
/// on it, since a check run event lacks a title and can name an old head; its head from that event. Its id comes from the gate, so a second read adds nothing.
pub(crate) fn close(db: &Connection, gate: i64, state: &str) -> rusqlite::Result<Option<Message>> {
    let merged = match state {
        "MERGED" => true,
        "CLOSED" => false,
        _ => return Ok(None),
    };
    let found: Option<(String, Option<String>, Option<String>)> = db
        .query_row(
            "SELECT waits.resource, pull_requests.branch, pull_requests.base FROM waits
             LEFT JOIN pull_requests
               ON pull_requests.task = waits.task AND pull_requests.resource = waits.resource
             WHERE waits.id = ?1 AND waits.daemon AND waits.fired IS NULL
               AND waits.withdrawn IS NULL",
            [gate],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((resource, branch, base)) = found else {
        return Ok(None);
    };
    let Some((repo, number)) = resource
        .strip_prefix("github:")
        .and_then(|resource| resource.rsplit_once('#'))
        .and_then(|(repo, number)| Some((repo.to_owned(), number.parse::<u64>().ok()?)))
    else {
        return Ok(None);
    };
    let newest: Value = db
        .query_row(
            "SELECT data FROM inbox WHERE type LIKE 'github.pull_request%'
               AND json_extract(data, '$.repo') = ?1 AND json_extract(data, '$.pull_request') = ?2
               AND json_extract(data, '$.head_branch') IS NOT NULL
             ORDER BY seq DESC LIMIT 1",
            params![repo, number as i64],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default();
    let mut data = json!({
        "repo": repo,
        "pull_request": number,
        "url": format!("https://github.com/{repo}/pull/{number}"),
        "title": newest["title"].as_str().unwrap_or_default(),
        "body": "",
        "merged": merged,
        "merge_commit": null,
        "actor": null,
        "github_id": null,
        "reread": true,
        "time": priory_runtime::clock::wall().strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
        "baseline": false,
        "triggers": [],
    });
    for field in ["head_branch", "head_sha", "head_repo", "base_branch"] {
        if let Some(value) = newest.get(field) {
            data[field] = value.clone();
        }
    }
    if let (Some(branch), Some(base)) = (branch, base) {
        data["head_branch"] = json!(branch);
        data["base_branch"] = json!(base);
    }
    let id = uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_OID,
        format!("priory reread {gate} {state}").as_bytes(),
    );
    Ok(Some(
        Message::new(PR_CLOSED, data)
            .id(id)
            .subject(format!("{repo}#{number}")),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Task 1 asleep on its checks gate 1 on `github:owner/repo#7`, which a restack moved onto
    /// `main`, while the newest intake event on it still names the deleted base `priory/0`.
    fn restacked_gate() -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, changed)
               VALUES (1, 'cli:a', 'w', 's', 'asleep', 'cli', 'a', '2026-01-01T00:00:00Z');
             INSERT INTO pull_requests (task, resource, branch, base)
               VALUES (1, 'github:owner/repo#7', 'priory/1', 'main');
             INSERT INTO runs (id, task, step, tmux, session, ended)
               VALUES (1, 1, 's', 't', 's', '2026-01-01T00:00:00Z');
             INSERT INTO results (run, task, step, outcome, summary, commit_sha)
               VALUES (1, 1, 's', 'done', 'x', 'abc');
             INSERT INTO waits (task, run, kind, resource, head_sha, daemon)
               VALUES (1, 1, 'checks', 'github:owner/repo#7', 'abc', 1);
             INSERT INTO inbox (id, type, subject, time, data, links, task, outcome)
               VALUES ('m', 'github.pull_request.opened', 's', '2026-01-01T00:00:00Z',
                 json_object('repo', 'owner/repo', 'pull_request', 7, 'head_branch', 'priory/1',
                   'base_branch', 'priory/0', 'head_sha', 'abc'), '[]', 1, 'kept');",
        )
        .unwrap();
        db
    }

    #[test]
    fn a_recorded_close_names_the_base_a_restack_moved_the_pull_request_onto() {
        let db = restacked_gate();

        let close = close(&db, 1, "MERGED").unwrap().unwrap();

        assert_eq!(close.data["base_branch"], "main");
        assert_eq!(close.data["head_branch"], "priory/1");
        assert_eq!(close.data["head_sha"], "abc");
        assert_eq!(close.data["merged"], true);
    }

    #[test]
    fn a_second_read_of_the_same_gate_records_no_second_close() {
        let mut db = restacked_gate();
        let factory = priory_factory::factory::Factory::default();
        let trace = crate::trace::Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let first = close(&db, 1, "CLOSED").unwrap().unwrap();
        let second = close(&db, 1, "CLOSED").unwrap().unwrap();

        crate::state::handle(&mut db, &first, &trace, None).unwrap();
        crate::state::handle(&mut db, &second, &trace, None).unwrap();

        let closes: i64 = db
            .query_row(
                "SELECT count(*) FROM inbox WHERE type = ?1",
                [PR_CLOSED],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(closes, 1);
    }

    #[test]
    fn a_read_after_the_recorded_close_fired_the_gate_records_nothing() {
        let mut db = restacked_gate();
        // The pull request the task opened, which routes its close to the task.
        db.execute(
            "INSERT INTO owns (task, resource) VALUES (1, 'github:owner/repo#7')",
            [],
        )
        .unwrap();
        let factory = priory_factory::factory::Factory::default();
        let trace = crate::trace::Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let first = close(&db, 1, "CLOSED").unwrap().unwrap();
        crate::state::handle(&mut db, &first, &trace, None).unwrap();
        let fired: Option<String> = db
            .query_row("SELECT fired FROM waits WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        assert!(fired.is_some(), "the recorded close left the gate open");

        assert!(close(&db, 1, "CLOSED").unwrap().is_none());
    }

    #[test]
    fn a_close_with_no_stack_takes_its_head_from_the_newest_pull_request_event() {
        let db = restacked_gate();
        // A check run re-run late on an old commit, newer than every pull request event.
        db.execute_batch(
            "DELETE FROM pull_requests;
             INSERT INTO inbox (id, type, subject, time, data, links, task, outcome)
               VALUES ('c', 'github.check_run.completed', 's', '2026-01-02T00:00:00Z',
                 json_object('repo', 'owner/repo', 'pull_request', 7, 'head_branch', 'priory/1',
                   'base_branch', 'main', 'head_sha', 'old'), '[]', 1, 'kept');",
        )
        .unwrap();

        let close = close(&db, 1, "MERGED").unwrap().unwrap();

        assert_eq!(close.data["head_sha"], "abc");
        assert_eq!(close.data["base_branch"], "priory/0");
    }

    fn read(wait: i64, age: i64, read_at: i64) -> Read {
        Read {
            wait,
            age,
            read_at,
            running: false,
        }
    }

    #[test]
    fn a_wait_read_less_than_the_bound_ago_is_not_due() {
        assert_eq!(due(&[read(1, AFTER - 1, 0)]), Vec::<i64>::new());
        assert_eq!(due(&[read(1, 2 * AFTER, AFTER + 1)]), Vec::<i64>::new());
    }

    #[test]
    fn a_wait_read_the_bound_ago_is_due() {
        assert_eq!(due(&[read(1, AFTER, 0)]), [1]);
    }

    #[test]
    fn a_wait_whose_read_still_runs_is_not_due() {
        let running = Read {
            running: true,
            ..read(1, 3 * AFTER, 0)
        };
        assert_eq!(due(&[running]), Vec::<i64>::new());
    }

    #[test]
    fn one_sweep_takes_the_stalest_up_to_its_bound() {
        let reads: Vec<_> = (1..=7).map(|wait| read(wait, AFTER + wait, 0)).collect();
        assert_eq!(due(&reads), [7, 6, 5, 4, 3]);
    }
}
