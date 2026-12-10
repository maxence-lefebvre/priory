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
/// own close, so the gate's judge decides from it, stacks included. Its branches and head come
/// from the newest event on the pull request, and its id from the gate, so a second read adds
/// nothing.
pub(crate) fn close(db: &Connection, gate: i64, state: &str) -> rusqlite::Result<Option<Message>> {
    let merged = match state {
        "MERGED" => true,
        "CLOSED" => false,
        _ => return Ok(None),
    };
    let resource: Option<String> = db
        .query_row(
            "SELECT resource FROM waits WHERE id = ?1 AND daemon
               AND fired IS NULL AND withdrawn IS NULL",
            [gate],
            |row| row.get(0),
        )
        .optional()?;
    let Some((repo, number)) = resource.as_deref().and_then(|resource| {
        let (repo, number) = resource.strip_prefix("github:")?.rsplit_once('#')?;
        Some((repo.to_owned(), number.parse::<u64>().ok()?))
    }) else {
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
        "time": jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
        "baseline": false,
        "triggers": [],
    });
    for field in ["head_branch", "head_sha", "head_repo", "base_branch"] {
        if let Some(value) = newest.get(field) {
            data[field] = value.clone();
        }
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
