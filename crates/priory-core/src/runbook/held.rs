//! The runner that holds each open standalone runbook, and the pull requests it puts on its watch
//! list (docs/intake/watches.md).

use rusqlite::Connection;
use std::collections::BTreeSet;
use std::ops::Bound;

/// How many days after its close the intake still reads a runbook's pull request.
const CLOSED_DAYS: f64 = 7.0;

/// The runner that holds a runbook first opened from runner `recorded`, given the runner files
/// `runners`: `recorded` while its file is there, else the next by name after it, else the first
/// by name. Under two runner files, `me` holds every runbook.
pub fn holder<'a>(recorded: Option<&str>, runners: &'a BTreeSet<String>, me: &'a str) -> &'a str {
    // Under two runner files, a machine goes by its hostname, which no file needs to match.
    if runners.len() < 2 {
        return me;
    }
    if let Some(kept) = recorded.and_then(|runner| runners.get(runner)) {
        return kept;
    }
    let next = recorded.and_then(|runner| {
        runners
            .range::<str, _>((Bound::Excluded(runner), Bound::Unbounded))
            .next()
    });
    next.or_else(|| runners.first()).map_or(me, String::as_str)
}

/// The pull requests of each open standalone runbook that `me` holds, each with the time its step
/// was written and its rank: 1 while it is open, 3 for 7 days after it merged or closed, so the
/// intake still reads its reviews and checks. A closed runbook watches nothing.
pub fn watches(
    db: &Connection,
    me: &str,
    runners: &BTreeSet<String>,
) -> rusqlite::Result<Vec<(String, String, u8)>> {
    let rows = db
        .prepare(
            "SELECT runbook_holders.runner, pull.pull_request, steps.written,
               (SELECT julianday('now') - julianday(max(inbox.time)) FROM inbox
                WHERE inbox.type = 'github.pull_request.closed'
                AND 'github:' || json_extract(inbox.data, '$.repo') || '#'
                  || json_extract(inbox.data, '$.pull_request') = +pull.pull_request)
             FROM runbooks
             JOIN runbook_pull_requests AS pull ON pull.batch = runbooks.key
             JOIN runbook_steps AS steps ON steps.batch = pull.batch AND steps.id = pull.id
             LEFT JOIN runbook_holders ON runbook_holders.key = runbooks.key
             WHERE runbooks.closed IS NULL
             ORDER BY runbooks.opened, runbooks.key, steps.written, pull.id",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<f64>>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut seen = BTreeSet::new();
    Ok(rows
        .into_iter()
        .filter(|(runner, ..)| holder(runner.as_deref(), runners, me) == me)
        .filter_map(|(_, pull, written, closed)| match closed {
            None => Some((pull, written, 1)),
            Some(days) if days < CLOSED_DAYS => Some((pull, written, 3)),
            Some(_) => None,
        })
        .filter(|(pull, ..)| seen.insert(pull.clone()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runbook::fold;
    use herdr_bus::Message;
    use priory_factory::factory::Factory;
    use serde_json::{Value, json};
    use uuid::Uuid;

    fn names(runners: &[&str]) -> BTreeSet<String> {
        runners.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_opening_runner_holds_a_runbook_until_its_file_leaves_then_the_next_by_name_does() {
        let all = names(&["a", "b", "c"]);
        assert_eq!(holder(Some("b"), &all, "a"), "b");
        assert_eq!(holder(Some("b"), &names(&["a", "c"]), "a"), "c");
        assert_eq!(holder(Some("b"), &names(&["a"]), "a"), "a");
        assert_eq!(holder(Some("c"), &names(&["a", "b"]), "a"), "a");
        assert_eq!(holder(None, &all, "c"), "a");
        assert_eq!(holder(Some("b"), &BTreeSet::new(), "solo"), "solo");
        assert_eq!(holder(Some("b"), &names(&["b"]), "host"), "host");
        assert_eq!(holder(None, &names(&["b"]), "host"), "host");
    }

    /// A folder removed when the test ends.
    struct Folder(std::path::PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A factory of the runner files `runners`.
    fn factory(runners: &[&str]) -> (Factory, Folder) {
        let dir = Folder(std::env::temp_dir().join(format!("priory-held-{}", Uuid::new_v4())));
        std::fs::create_dir_all(dir.0.join("runners")).unwrap();
        std::fs::write(dir.0.join("factory.toml"), "name = \"held\"\n").unwrap();
        for runner in runners {
            let file = dir.0.join("runners").join(format!("{runner}.toml"));
            std::fs::write(file, "platform = { os = \"linux\" }\n").unwrap();
        }
        let (factory, problems) = priory_factory::factory::load(&dir.0);
        assert!(problems.is_empty(), "{problems:?}");
        (factory, dir)
    }

    /// Folds runbook message `kind` on `runbook:review`, by ana from `runner`.
    fn fold_one(
        db: &mut Connection,
        factory: &Factory,
        kind: &str,
        runner: Option<&str>,
        mut data: Value,
    ) {
        data["runbook"] = json!("runbook:review");
        data["by"] = json!("ana");
        data["runner"] = json!(runner);
        let message = Message::new(kind, data).subject("runbook:review");
        let tx = db.transaction().unwrap();
        fold::handle(&tx, factory, &message).unwrap().unwrap();
        tx.commit().unwrap();
    }

    fn pull(number: u64) -> Value {
        json!({ "kind": "pull_request", "pull_request": format!("github:o/n#{number}") })
    }

    /// Opens `runbook:review` from runner `b` with pull requests o/n#1 and o/n#2.
    fn opened(db: &mut Connection, factory: &Factory) {
        fold_one(
            db,
            factory,
            "priory.runbook.opened",
            Some("b"),
            json!({ "title": "Review", "steps": [pull(1), pull(2)] }),
        );
    }

    fn closed(db: &Connection, number: u64, ago: &str) {
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (?1, 'github.pull_request.closed', ?2,
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?3), ?4, '[]', 'kept')",
            rusqlite::params![
                Uuid::new_v4().to_string(),
                format!("o/n#{number}"),
                ago,
                json!({ "repo": "o/n", "pull_request": number, "merged": true }).to_string()
            ],
        )
        .unwrap();
    }

    fn listed(db: &Connection, me: &str, runners: &[&str]) -> Vec<(String, u8)> {
        watches(db, me, &names(runners))
            .unwrap()
            .into_iter()
            .map(|(pull, _, rank)| (pull, rank))
            .collect()
    }

    #[test]
    fn only_the_holder_lists_a_runbooks_pull_requests_and_the_next_runner_takes_them_over() {
        let (factory, _dir) = factory(&["a", "b", "c"]);
        let db = &mut crate::state::memory();
        opened(db, &factory);
        let both = vec![
            ("github:o/n#1".to_owned(), 1),
            ("github:o/n#2".to_owned(), 1),
        ];

        assert_eq!(listed(db, "b", &["a", "b", "c"]), both);
        assert_eq!(listed(db, "a", &["a", "b", "c"]), []);
        assert_eq!(listed(db, "c", &["a", "b", "c"]), []);
        assert_eq!(listed(db, "c", &["a", "c"]), both);
        assert_eq!(listed(db, "a", &["a", "c"]), []);
    }

    #[test]
    fn a_merge_reads_the_pull_request_for_7_days_and_a_close_of_the_runbook_drops_every_one() {
        let (factory, _dir) = factory(&["a", "b"]);
        let db = &mut crate::state::memory();
        opened(db, &factory);
        closed(db, 1, "-6 days");

        assert_eq!(
            listed(db, "b", &["a", "b"]),
            [
                ("github:o/n#1".to_owned(), 3),
                ("github:o/n#2".to_owned(), 1)
            ]
        );

        closed(db, 2, "-8 days");
        assert_eq!(
            listed(db, "b", &["a", "b"]),
            [("github:o/n#1".to_owned(), 3)]
        );

        fold_one(db, &factory, "priory.runbook.closed", None, json!({}));
        assert_eq!(listed(db, "b", &["a", "b"]), []);
    }

    #[test]
    fn a_runbook_from_a_view_only_machine_is_held_by_the_first_runner_by_name() {
        let (factory, _dir) = factory(&["a", "b"]);
        let db = &mut crate::state::memory();
        fold_one(
            db,
            &factory,
            "priory.runbook.opened",
            None,
            json!({ "title": "Review", "steps": [pull(1)] }),
        );

        assert_eq!(
            listed(db, "a", &["a", "b"]),
            [("github:o/n#1".to_owned(), 1)]
        );
        assert_eq!(listed(db, "b", &["a", "b"]), []);
    }

    /// The resources of the newest `priory.watch.posted` runner `me` posts, as runner files
    /// `runners` say, on a fresh start.
    fn posted(db: &mut Connection, me: &str, runners: &[&str]) -> Vec<String> {
        let mut posted = crate::watches::Posted::default();
        crate::watches::post(
            db,
            me,
            &names(runners),
            priory_runtime::clock::wall(),
            &mut posted,
        )
        .unwrap();
        let message: String = db
            .query_row(
                "SELECT message FROM sends ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let message: Value = serde_json::from_str(&message).unwrap();
        message["data"]["watches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|watch| watch["resource"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn of_two_runners_only_the_holder_posts_the_pull_requests_and_a_task_keeps_its_own_past_the_close()
     {
        let (factory, _dir) = factory(&["a", "b"]);
        let [a, b] = &mut [crate::state::memory(), crate::state::memory()];
        opened(a, &factory);
        opened(b, &factory);
        let both = ["github:o/n#1", "github:o/n#2"];

        assert_eq!(posted(a, "a", &["a", "b"]), Vec::<String>::new());
        assert_eq!(posted(b, "b", &["a", "b"]), both);
        assert_eq!(posted(a, "a", &["a"]), both);

        a.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('cli:7', 'w', 'implement', 'running', 't', 's');
             INSERT INTO subscriptions (task, resource, created)
               VALUES (1, 'github:o/n#1', '2026-12-01T10:00:00Z');",
        )
        .unwrap();
        fold_one(a, &factory, "priory.runbook.closed", None, json!({}));

        assert_eq!(posted(a, "a", &["a"]), ["github:o/n#1"]);
    }

    #[test]
    fn a_factory_of_one_runner_file_posts_by_its_hostname_and_holds_every_runbook() {
        let (factory, _dir) = factory(&["b", "c"]);
        let db = &mut crate::state::memory();
        opened(db, &factory);

        assert_eq!(
            posted(db, "host", &["other"]),
            ["github:o/n#1", "github:o/n#2"]
        );
    }

    #[test]
    fn a_start_after_an_older_release_gives_its_runbooks_their_holder() {
        let (factory, _dir) = factory(&["a", "b"]);
        let db = &mut crate::state::memory();
        opened(db, &factory);
        db.execute_batch("DELETE FROM runbook_holders; UPDATE runbook_backfill SET fold = 2;")
            .unwrap();
        assert_eq!(listed(db, "b", &["a", "b"]), []);

        fold::replay(db, &factory).unwrap();

        assert_eq!(listed(db, "b", &["a", "b"]).len(), 2);
    }

    #[test]
    fn a_merged_pull_request_of_an_open_runbook_has_its_merge_commit_read() {
        let (factory, _dir) = factory(&["a", "b"]);
        let db = &mut crate::state::memory();
        opened(db, &factory);
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES ('merge-1', 'github.pull_request.closed', 'o/n#1', '2026-12-01T10:00:00Z', ?1,
               '[]', 'kept')",
            [
                json!({ "repo": "o/n", "pull_request": 1, "merged": true, "head_branch": "fix",
                "base_branch": "main", "merge_commit": "abc" })
                .to_string(),
            ],
        )
        .unwrap();
        let merges = |db: &Connection| crate::state::merges(db, "2026-11-30T00:00:00Z").unwrap();

        assert_eq!(
            merges(db)
                .iter()
                .map(|m| m.commit.as_str())
                .collect::<Vec<_>>(),
            ["abc"]
        );

        fold_one(db, &factory, "priory.runbook.closed", None, json!({}));
        assert!(merges(db).is_empty());
    }

    #[test]
    fn a_step_in_a_repository_the_intake_cannot_read_says_so_with_the_error() {
        let (factory, _dir) = factory(&["a", "b"]);
        let db = &mut crate::state::memory();
        opened(db, &factory);
        let step = |db: &Connection, at: usize| {
            crate::runbook::show(db, "runbook:review").unwrap()["steps"][at].clone()
        };
        assert_eq!(step(db, 0)["status"], "not seen yet");

        db.execute(
            "INSERT INTO intake_repos (host, repo, polled, error, failing_since)
             VALUES ('h', 'o/n', '2026-12-01T10:00:00Z', 'gh: Not Found (HTTP 404)',
               '2026-12-01T10:00:00Z')",
            [],
        )
        .unwrap();

        assert_eq!(step(db, 0)["status"], "repository read failing");
        assert_eq!(step(db, 0)["error"], "gh: Not Found (HTTP 404)");
        closed(db, 2, "-1 days");
        assert_eq!(step(db, 1)["status"], "merged");
        assert!(step(db, 1).get("error").is_none());
    }
}
