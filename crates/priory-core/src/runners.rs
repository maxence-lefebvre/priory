//! Which runner owns each task: claims, holds and leases read from the shared log.

use crate::trace::Trace;
use herdr_bus::Message;
use jiff::SignedDuration;
use priory_factory::factory::Factory;
use priory_intake::intake::{self, REPORT_POSTED, TASK_POSTED};
use rusqlite::{Connection, OptionalExtension, Transaction};
use uuid::Uuid;

pub(crate) mod abbots;
mod acts;
mod asks;
mod carried;
mod claims;
mod costs;
pub(crate) mod details;
mod drops;
mod leases;
#[cfg(test)]
mod lookups;
mod messages;
pub(crate) mod moves;
mod named;
mod outbox;
mod ownership;
pub mod pictures;
mod posts;
mod remote;
pub(crate) mod reports;
mod requests;
pub(crate) mod screens;
mod settled;
pub(crate) mod stories;
pub mod wants;

pub use named::{Named, named};
pub(crate) use posts::{remote_runs, remote_tasks_in};
pub(crate) use remote::request_title;

pub use acts::*;
pub use asks::*;
pub(crate) use claims::*;
pub use drops::*;
pub(crate) use leases::*;
pub(crate) use messages::*;
pub(crate) use outbox::*;
pub(crate) use ownership::*;
pub use remote::*;
pub(crate) use requests::*;
pub(crate) use settled::served;

/// How long a runner's lease lasts past its last alive message.
pub(crate) const LEASE: SignedDuration = SignedDuration::from_mins(30);

/// A longer pause between two diocese heartbeats means the log was down.
pub(crate) const GAP: SignedDuration = SignedDuration::from_mins(3);

/// A diocese silent this long while runners reach the log is gone, and leases run as without one.
const GONE: SignedDuration = SignedDuration::from_hours(1);

const IDS: Uuid = Uuid::from_u128(0x7b1f_c2d4_9e3a_4c55_8a10_3f6e_2d9b_41c7);

type Error = Box<dyn std::error::Error>;

/// This machine's runner, when the factory has several, so that they own tasks through the log.
pub(crate) fn runner(factory: &Factory, host: Option<&str>) -> Result<Option<String>, String> {
    if factory.runners.len() < 2 {
        return Ok(None);
    }
    match host {
        Some(host) if factory.runners.contains_key(host) => Ok(Some(host.to_owned())),
        host => Err(format!(
            "this machine, `{}`, has no runner file in runners/, and the factory has several runners",
            host.unwrap_or("?")
        )),
    }
}

/// The consumer a daemon reads the log as: each runner reads all of it.
pub(crate) fn consumer(runner: Option<&str>) -> String {
    runner.map_or_else(|| "priory".to_owned(), |runner| format!("priory.{runner}"))
}

/// The name a view-only machine goes by: its hostname, which no runner file may name, since a
/// view-only machine owns nothing. Refused in a factory of one runner, which posts no ask.
pub(crate) fn viewer(factory: &Factory, host: Option<&str>) -> Result<String, String> {
    if factory.runners.len() < 2 {
        return Err(
            "--view-only needs a factory of several runners: with one, its daemon serves \
             every task and posts no ask"
                .to_owned(),
        );
    }
    match host {
        Some(host) if factory.runners.contains_key(host) => Err(format!(
            "this machine, `{host}`, has a runner file in runners/: run `priory daemon` without \
             --view-only"
        )),
        Some(host) => Ok(host.to_owned()),
        None => Ok("view".to_owned()),
    }
}

/// The consumer a view-only machine reads the log as, apart from every runner's.
pub(crate) fn view_consumer(viewer: &str) -> String {
    format!("priory.view.{viewer}")
}

/// The consumer the daemon of this state file reads the log as: a view-only daemon's own, or its
/// runner's.
pub(crate) fn local_consumer(db: &Connection) -> rusqlite::Result<(String, bool)> {
    let me = me(db)?;
    let viewing = db
        .query_row("SELECT 1 FROM view_only", [], |_| Ok(()))
        .optional()?
        .is_some();
    Ok(match (me, viewing) {
        (Some(viewer), true) => (view_consumer(&viewer), true),
        (me, _) => (consumer(me.as_deref()), false),
    })
}

/// Records `message` on a view-only machine named `viewer`: it keeps the runners' claims, holds,
/// leases, posts, submissions and memory candidates as a runner does, and claims, routes and
/// applies nothing. A task request of a key no runner holds is `unaccepted` until a claim wins it,
/// and any other source event `ignored`. A message `consumer` read from the log and handled
/// already changes nothing.
pub(crate) fn view(
    db: &mut Connection,
    consumer: Option<&str>,
    message: &Message,
    viewer: &str,
    trace: &Trace,
) -> Result<(), Error> {
    // A view-only machine places no task, so a want would only cost it a write.
    if message.kind == intake::RUNNER_WANTED {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if let Some(consumer) = consumer
        && !crate::state::drains(&tx, consumer, message)?
    {
        return Ok(());
    }
    viewed(&tx, message, viewer, trace)?;
    tx.commit()?;
    Ok(())
}

fn viewed(tx: &Transaction, message: &Message, viewer: &str, trace: &Trace) -> Result<(), Error> {
    if message.kind == intake::WATCH_POSTED {
        posted(tx, message, trace)?;
        return Ok(());
    }
    if message.kind == TASK_POSTED {
        stories::mirror(tx, message, trace)?;
        return Ok(());
    }
    if message.kind == REPORT_POSTED {
        reports::mirror(tx, &message.data, None, trace.factory)?;
        return Ok(());
    }
    if message.kind == intake::PICTURE_WANTED {
        let consumer = view_consumer(viewer);
        pictures::wanted(tx, &message.data, None, &consumer, trace.factory)?;
        return Ok(());
    }
    if message.kind == intake::PICTURE_SENT {
        pictures::received(tx, &message.data, None, trace.factory)?;
        return Ok(());
    }
    if message.kind == intake::DETAIL_WANTED || message.kind == intake::SCREEN_WANTED {
        return Ok(());
    }
    if message.kind == intake::SCREEN_SENT {
        let consumer = view_consumer(viewer);
        screens::received(tx, &message.data, None, &consumer, trace.factory)?;
        return Ok(());
    }
    if message.kind == intake::DETAIL_SENT {
        let consumer = view_consumer(viewer);
        details::received(tx, &message.data, None, &consumer, trace.factory)?;
        return Ok(());
    }
    if message.kind == intake::ABBOT_STATUS {
        abbots::mirror(tx, &message.data, None, trace.factory)?;
        return Ok(());
    }
    let seen = tx
        .query_row(
            "SELECT 1 FROM inbox WHERE id = ?1",
            [message.id.to_string()],
            |_| Ok(()),
        )
        .optional()?;
    if seen.is_some() {
        return Ok(());
    }
    let outcome = if crate::route::outsider(message) {
        Some("outsider")
    } else if crate::memories::handle(tx, message)?.is_some()
        || crate::journals::handle(tx, message)?.is_some()
        || crate::autopilot::handle(tx, message, true)?.is_some()
        || crate::person_claims::handle(tx, message)?.is_some()
        || crate::runbook::fold::handle(tx, trace.factory, message)?.is_some()
        || crate::count::handle(tx, trace.factory, message)?.is_some()
        || crate::post::heard(tx, message, trace.factory)?
        || handle(tx, message, viewer, trace, None)?.is_some()
    {
        None
    } else {
        crate::state::renamed(tx, message, crate::route::resources(message).first())?;
        if message.kind == "linear.issue.updated" {
            settle(tx, viewer, trace, None)?;
        }
        Some("ignored")
    };
    if let Some(outcome) = outcome {
        crate::state::record(tx, message, None, outcome, None)?;
    }
    Ok(())
}

/// Records which runner this state file belongs to, or that the factory has one runner only.
pub(crate) fn name(db: &Connection, me: Option<&str>, viewing: bool) -> rusqlite::Result<()> {
    match viewing {
        true => db.execute("INSERT OR IGNORE INTO view_only (id) VALUES (1)", [])?,
        false => db.execute("DELETE FROM view_only", [])?,
    };
    match me {
        Some(me) => db.execute(
            "INSERT INTO runner (id, name) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name WHERE name IS NOT excluded.name",
            [me],
        )?,
        None => db.execute("DELETE FROM runner", [])?,
    };
    Ok(())
}

/// On a view-only machine's start: applies the settles and runbook messages its older build
/// ignored, and sends nothing.
pub(crate) fn replay_ignored(
    db: &mut Connection,
    viewer: &str,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    settled::replay(&tx, viewer)?;
    reports::replay(&tx, None, factory)?;
    abbots::replay(&tx, None, factory)?;
    crate::runbook::fold::replay_in(&tx, factory)?;
    tx.commit()
}

/// The runner this state file belongs to, in a factory of several.
pub fn me(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT name FROM runner WHERE id = 1", [], |row| row.get(0))
        .optional()
}

#[cfg(test)]
mod tests {
    use super::*;
    use herdr_bus::{Output, Seq, Stored};
    use priory_intake::log::Delivery;
    use std::cell::RefCell;

    use crate::trace::Trace;
    use herdr_bus::Message;
    use jiff::{SignedDuration, Timestamp};
    use priory_factory::factory::Factory;

    use priory_intake::intake::TASK_CLAIMED as CLAIMED;
    use priory_intake::log::Log;
    use rusqlite::Connection;
    use serde_json::json;

    use uuid::Uuid;

    /// A log that only takes publishes, in order.
    #[derive(Default)]
    pub(super) struct Published(pub(super) RefCell<Vec<Message>>);

    impl Log for Published {
        fn declare(&self, _: &Output) -> priory_intake::log::Result<()> {
            Ok(())
        }
        fn publish(&self, _: &str, message: &Message) -> priory_intake::log::Result<Seq> {
            self.0.borrow_mut().push(message.clone());
            Ok(Seq(self.0.borrow().len() as i64))
        }
        fn message(&self, _: Seq) -> priory_intake::log::Result<Stored> {
            unimplemented!()
        }
        fn messages(
            &self,
            _: &str,
            _: Option<Seq>,
            _: usize,
        ) -> priory_intake::log::Result<Vec<Stored>> {
            unimplemented!()
        }
        fn read(&self, _: &str, _: &str, _: usize) -> priory_intake::log::Result<Vec<Delivery>> {
            unimplemented!()
        }
        fn ack(&self, _: &str, _: &Delivery) -> priory_intake::log::Result<()> {
            unimplemented!()
        }
        fn backlog(&self, _: &str) -> priory_intake::log::Result<Vec<(String, u64)>> {
            unimplemented!()
        }
    }

    pub(super) const T0: &str = "2026-11-21T10:00:00Z";

    pub(super) fn at(minutes: i64) -> Timestamp {
        T0.parse::<Timestamp>().unwrap() + SignedDuration::from_mins(minutes)
    }

    /// Runners `a` and `b`, each with its state file, reading one log in order. The factory has a
    /// comment trigger, `feedback`.
    pub(super) struct Pair {
        pub(super) dbs: [Connection; 2],
        pub(super) factories: [Factory; 2],
        /// Every message put on the log, in order, for a machine that reads it later.
        pub(super) log: Vec<Message>,
        dir: std::path::PathBuf,
    }

    const RUNNERS: [&str; 2] = ["a", "b"];

    impl Pair {
        fn new() -> Pair {
            Pair::with("")
        }

        /// A pair whose comment trigger runs a `pre` script.
        fn screened() -> Pair {
            Pair::with("\n[pre]\nargv = [\"scripts/pre\"]\n")
        }

        /// A pair whose comment trigger ends with `extra`.
        fn with(extra: &str) -> Pair {
            let trigger = feedback(extra);
            let files = [
                ("runners/b.toml", "platform = { os = \"linux\" }\n"),
                ("triggers/feedback.toml", trigger.as_str()),
            ];
            Pair::split(&files, &files)
        }

        /// A pair whose runners each read their own copy of the factory: its `factory.toml` and
        /// `runners/a.toml`, then `a`'s or `b`'s files over them.
        pub(super) fn split(a: &[(&str, &str)], b: &[(&str, &str)]) -> Pair {
            let dir = std::env::temp_dir().join(format!("priory-feedback-{}", Uuid::new_v4()));
            let factories = [("a", a), ("b", b)].map(|(runner, files)| {
                let base = [
                    ("factory.toml", "name = \"feedback\"\n"),
                    ("runners/a.toml", "platform = { os = \"linux\" }\n"),
                ];
                for (path, text) in base.iter().chain(files) {
                    let file = dir.join(runner).join(path);
                    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                    std::fs::write(file, text).unwrap();
                }
                let (factory, problems) = priory_factory::factory::load(&dir.join(runner));
                assert!(problems.is_empty(), "{problems:?}");
                factory
            });
            let dbs = [crate::state::memory(), crate::state::memory()];
            Pair {
                dbs,
                factories,
                log: Vec::new(),
                dir,
            }
        }

        /// Puts `message` on the log: each runner reads it, then what each queued, `first`'s first.
        pub(super) fn publish(&mut self, message: Message, first: usize) {
            let mut log = vec![message];
            while !log.is_empty() {
                for message in std::mem::take(&mut log) {
                    self.log.push(message.clone());
                    for ((db, factory), runner) in
                        self.dbs.iter_mut().zip(&self.factories).zip(RUNNERS)
                    {
                        let trace = Trace {
                            factory,
                            revision: None,
                            machine: None,
                            runner: Some(runner.to_owned()),
                            usage: |_, _| None,
                        };
                        crate::state::handle(db, &message, &trace, None).unwrap();
                    }
                }
                for index in [first, 1 - first] {
                    let published = Published::default();
                    flush(&self.dbs[index], &published).unwrap();
                    log.extend(published.0.into_inner());
                }
            }
        }

        fn request(&mut self, key: &str, trigger: &str, source: &str, first: usize) {
            let data = json!({ "workflow": "implement", "key": key, "trigger": trigger, "source": source });
            self.publish(Message::new(TASK_REQUESTED, data), first);
        }

        /// A person's comment on pull request #3 and the task request the comment trigger makes.
        fn comment(&mut self, first: usize) {
            let data = json!({
                "repo": "owner/name", "pull_request": 3, "head_branch": "fix", "open": true,
                "author": "sam", "commenter": "sam", "url": "https://github.com/owner/name/pull/3#c1",
            });
            let comment = Message::new(COMMENTED, data);
            let id = comment.id.to_string();
            self.publish(comment, first);
            self.request(PULL_REQUEST, "feedback", &id, first);
        }

        /// Each runner's tasks keyed `key`.
        pub(super) fn keyed(&self, key: &str) -> [i64; 2] {
            self.dbs.each_ref().map(|db| {
                db.query_row("SELECT count(*) FROM tasks WHERE key = ?1", [key], |row| {
                    row.get(0)
                })
                .unwrap()
            })
        }

        /// The outcome and task of the newest task request on each runner.
        fn requested(&self) -> [(String, Option<i64>); 2] {
            self.dbs.each_ref().map(|db| {
                db.query_row(
                    "SELECT outcome, task FROM inbox WHERE type = ?1 ORDER BY seq DESC LIMIT 1",
                    [TASK_REQUESTED],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap()
            })
        }
    }

    /// A comment trigger, `feedback`, that ends with `extra`.
    pub(super) fn feedback(extra: &str) -> String {
        format!(
            "source = \"github\"\nrepo = \"owner/name\"\non = \"pull_request.comment\"\n\
             filter = {{ author = \"sam\" }}\nworkflow = \"implement\"\n{extra}"
        )
    }

    impl Drop for Pair {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    pub(super) const PULL_REQUEST: &str = "github:owner/name#3";

    pub(super) const TASK_REQUESTED: &str = "factory.task.requested";

    pub(super) const COMMENTED: &str = "github.pull_request.comment";

    #[test]
    fn a_comment_on_a_pull_request_a_task_on_another_runner_owns_reaches_that_task() {
        let mut pair = Pair::new();
        pair.request("cli:7", "cli", "", 1);
        assert_eq!(pair.keyed("cli:7"), [0, 1]);
        pair.dbs[1]
            .execute(
                "INSERT INTO subscriptions (task, resource) SELECT id, ?1 FROM tasks",
                [PULL_REQUEST],
            )
            .unwrap();
        post_watches(&mut pair, 1);

        // `a` reads the comment first, as it would claim first.
        pair.comment(0);

        assert_eq!(pair.keyed(PULL_REQUEST), [0, 0]);
        let [(on_a, _), (on_b, task)] = pair.requested();
        assert_eq!((on_a.as_str(), on_b.as_str()), ("elsewhere", "coalesced"));
        let owner: i64 = pair.dbs[1]
            .query_row("SELECT id FROM tasks WHERE key = 'cli:7'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(task, Some(owner));
        let claims: i64 = pair.dbs[0]
            .query_row(
                "SELECT count(*) FROM inbox WHERE type = ?1 AND subject = ?2",
                [CLAIMED, PULL_REQUEST],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(claims, 0);
    }

    /// Posts runner `index`'s watches on the log.
    fn post_watches(pair: &mut Pair, index: usize) {
        crate::watches::post(
            &mut pair.dbs[index],
            RUNNERS[index],
            &std::collections::BTreeSet::new(),
            priory_runtime::clock::wall(),
            &mut crate::watches::Posted::default(),
        )
        .unwrap();
        let published = Published::default();
        flush(&pair.dbs[index], &published).unwrap();
        for message in published.0.into_inner() {
            pair.publish(message, index);
        }
    }

    /// The tasks a comment on pull request #3 starts, `a` reading it first, while a task of each
    /// runner in `waiting` has an open wait of `kind` on it.
    fn started_beside_waits(kind: &str, waiting: &[usize]) -> i64 {
        let mut pair = Pair::new();
        for &index in waiting {
            let key = format!("cli:{index}");
            pair.request(&key, "cli", "", index);
            pair.dbs[index]
                .execute_batch(&format!(
                    "INSERT INTO owns (task, resource) SELECT id, '{PULL_REQUEST}' FROM tasks WHERE key = '{key}';
                     INSERT INTO runs (id, task, step, agent, tmux, session)
                       SELECT 1, id, 's', 'a', 'priory-1', 's' FROM tasks WHERE key = '{key}';
                     INSERT INTO waits (run, task, kind, resource)
                       SELECT 1, id, '{kind}', '{PULL_REQUEST}' FROM tasks WHERE key = '{key}';"
                ))
                .unwrap();
        }
        for &index in waiting {
            post_watches(&mut pair, index);
        }

        pair.comment(0);

        pair.keyed(PULL_REQUEST).iter().sum()
    }

    #[test]
    fn a_comment_starts_one_task_when_tasks_on_both_runners_only_wait_for_the_merge() {
        assert_eq!(started_beside_waits("pull_request", &[0, 1]), 1);
    }

    #[test]
    fn a_comment_that_reopens_a_done_task_that_only_waited_starts_no_task_on_another_runner() {
        let mut pair = Pair::new();
        pair.request("cli:0", "cli", "", 0);
        pair.dbs[0]
            .execute_batch(&format!(
                "INSERT INTO owns (task, resource) SELECT id, '{PULL_REQUEST}' FROM tasks;
                 INSERT INTO runs (id, task, step, agent, tmux, session)
                   SELECT 1, id, 's', 'a', 'priory-1', 's' FROM tasks;
                 INSERT INTO waits (run, task, kind, resource, fired)
                   SELECT 1, id, 'pull_request', '{PULL_REQUEST}', 1 FROM tasks;
                 UPDATE tasks SET state = 'done',
                   changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 minute');"
            ))
            .unwrap();
        post_watches(&mut pair, 0);

        // `b` reads the comment first, as it would claim first.
        pair.comment(1);

        assert_eq!(pair.keyed(PULL_REQUEST), [0, 0]);
        assert_eq!(pair.requested()[1].0, "elsewhere");
    }

    #[test]
    fn a_comment_starts_no_task_when_a_task_on_another_runner_waits_on_the_checks() {
        assert_eq!(started_beside_waits("checks", &[1]), 0);
    }

    #[test]
    fn a_comment_on_a_pull_request_no_task_owns_starts_one_task_on_either_runner() {
        for first in [0, 1] {
            let mut pair = Pair::new();

            pair.comment(first);

            let mut keyed = [0, 0];
            keyed[first] = 1;
            assert_eq!(pair.keyed(PULL_REQUEST), keyed);
        }
    }

    #[test]
    fn a_screened_comment_reopens_the_done_task_on_its_own_runner_instead_of_claiming() {
        let mut pair = Pair::screened();
        pair.dbs[1]
            .execute_batch(&format!(
                "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, changed)
                   VALUES (1, '{PULL_REQUEST}', 'implement', 's', 'done', 'feedback', 'github',
                     '2026-01-01T00:00:00Z');
                 INSERT INTO owns (task, resource) VALUES (1, '{PULL_REQUEST}');"
            ))
            .unwrap();
        for db in &pair.dbs {
            db.execute(
                "INSERT INTO claims (key, runner, request, hold) VALUES (?1, 'b', 'r', 'ended')",
                [PULL_REQUEST],
            )
            .unwrap();
        }
        let data = json!({
            "repo": "owner/name", "pull_request": 3, "head_branch": "fix", "open": true,
            "author": "sam", "commenter": "sam", "url": "https://github.com/owner/name/pull/3#c1",
            "triggers": ["feedback"],
        });
        let comment = Message::new(COMMENTED, data).subject(PULL_REQUEST);
        let source = comment.id.to_string();
        // `a`, with no fresh posting from `b`, flushes its claim first.
        pair.publish(comment, 0);
        let request = json!({ "workflow": "implement", "key": PULL_REQUEST, "trigger": "feedback",
            "source": source, "pre": { "script": "scripts/pre" } });
        pair.publish(
            Message::new(TASK_REQUESTED, request).subject(PULL_REQUEST),
            0,
        );

        let state: String = pair.dbs[1]
            .query_row("SELECT state FROM tasks WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        assert_ne!(state, "done");
        let [_, (on_b, task)] = pair.requested();
        assert_eq!((on_b.as_str(), task), ("reopened", Some(1)));
        let claims: i64 = pair.dbs[1]
            .query_row(
                "SELECT count(*) FROM inbox WHERE type = ?1 AND json_extract(data, '$.runner') = 'b'",
                [CLAIMED],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(claims, 0, "b claimed the pull request its done task owns");
    }
}
