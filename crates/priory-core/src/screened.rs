//! A comment whose pull request feedback trigger runs a `pre` script: its request, not the comment,
//! reopens a done task, so a script that exits 3 holds the task on its ask before any run starts,
//! and one that exits 1 reopens nothing.

use herdr_bus::Message;
use priory_factory::factory::Factory;
use rusqlite::{OptionalExtension, Transaction};

/// Whether `message`, a source event, names a pull request feedback trigger with a `pre` script.
pub(crate) fn screened(message: &Message, factory: &Factory) -> bool {
    message.data["triggers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|name| factory.triggers.get(name.as_str()?))
        .any(|trigger| {
            trigger.value.pre.is_some()
                && priory_factory::rules::FEEDBACK.contains(&trigger.value.on.as_str())
        })
}

/// The done task that the screened source event of `request` reopens, and that event's inbox
/// entry.
pub(crate) fn reopenable(
    tx: &Transaction,
    request: &Message,
    factory: &Factory,
) -> rusqlite::Result<Option<(i64, i64)>> {
    let Some((seq, source)) = source(tx, request)? else {
        return Ok(None);
    };
    if !screened(&source, factory) {
        return Ok(None);
    }
    Ok(crate::tools::reopenable(tx, &source)?.map(|task| (task, seq)))
}

/// The inbox entry and message of the event `request` was built from.
fn source(tx: &Transaction, request: &Message) -> rusqlite::Result<Option<(i64, Message)>> {
    let Some(id) = request.data["source"].as_str() else {
        return Ok(None);
    };
    let row = tx
        .query_row(
            "SELECT seq, type, time, data FROM inbox WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((seq, kind, time, data)) = row else {
        return Ok(None);
    };
    let (Ok(id), Ok(time), Ok(data)) = (id.parse(), time.parse(), serde_json::from_str(&data))
    else {
        return Ok(None);
    };
    Ok(Some((seq, Message::new(kind, data).id(id).time(time))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::Trace;
    use rusqlite::Connection;
    use serde_json::json;

    const KEY: &str = "github:owner/repo#7";
    const QUESTION: &str = "Is this a duplicate of #12?";
    const WORKFLOW: &str = "start = \"s\"\n\n[[steps]]\nid = \"s\"\ndecides = \"model\"\n\
        agent = \"implementer\"\nprompt = \"Implement it.\"\neffect = \"reversible\"\n\
        next = { passed = \"done\", failed = \"stop\" }\n";

    /// A factory with the pull request comment trigger `comments`, which runs `pre` when `pre`,
    /// in a folder of its own.
    fn factory(name: &str, pre: bool) -> Factory {
        let thread = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
        let dir = std::env::temp_dir().join(format!(
            "priory-screened-{}-{name}-{thread}",
            std::process::id()
        ));
        let mut trigger =
            "source = \"github\"\nrepo = \"owner/repo\"\non = \"pull_request.comment\"\n\
            workflow = \"w\"\nkey = \"pull_request.number\"\n"
                .to_owned();
        if pre {
            trigger.push_str("\n[pre]\nargv = [\"scripts/pre\"]\n");
        }
        for (path, text) in [
            ("factory.toml", "name = \"demo\"\n"),
            ("triggers/comments.toml", trigger.as_str()),
            ("workflows/w.toml", WORKFLOW),
            (
                "agents/implementer/agent.md",
                "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\n",
            ),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let factory = priory_factory::factory::load(&dir).0;
        assert!(factory.triggers.contains_key("comments"), "{dir:?}");
        factory
    }

    /// A state with task 1, done, which owns the pull request `KEY`.
    fn done() -> Connection {
        let db = crate::state::memory();
        db.execute_batch(&format!(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, changed)
               VALUES (1, '{KEY}', 'w', 's', 'done', 'comments', 'github',
                 '2026-01-01T00:00:00Z');
             INSERT INTO owns (task, resource) VALUES (1, '{KEY}');"
        ))
        .unwrap();
        db
    }

    fn comment() -> Message {
        Message::new(
            "github.pull_request.comment",
            json!({ "repo": "owner/repo", "pull_request": 7, "actor": "ana", "body": "Again?",
                    "url": "u", "open": true, "triggers": ["comments"] }),
        )
        .subject(KEY)
        .time("2026-01-02T00:00:00Z".parse().unwrap())
    }

    /// The task request trigger `comments` builds from `comment`, which its script decided.
    fn request(comment: &Message, asked: Option<&str>) -> Message {
        let mut pre = json!({ "script": "scripts/pre" });
        if let Some(question) = asked {
            pre["asked"] = json!(question);
        }
        Message::new(
            "factory.task.requested",
            json!({ "key": KEY, "workflow": "w", "trigger": "comments", "repo": "owner/repo",
                    "source": comment.id.to_string(), "pre": pre }),
        )
        .subject(KEY)
        .time("2026-01-02T00:00:01Z".parse().unwrap())
    }

    fn routed(db: &mut Connection, factory: &Factory, message: &Message) {
        let trace = Trace {
            factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        crate::state::handle(db, message, &trace, None).unwrap();
    }

    /// Task 1's state and reason, its tasks counted, and its open asks' questions.
    fn task(db: &Connection) -> (String, Option<String>, i64, Vec<String>) {
        let (state, reason) = db
            .query_row("SELECT state, reason FROM tasks WHERE id = 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        let tasks = db
            .query_row("SELECT count(*) FROM tasks", [], |row| row.get(0))
            .unwrap();
        let asks = db
            .prepare("SELECT question FROM asks WHERE task = 1 AND answer IS NULL")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        (state, reason, tasks, asks)
    }

    #[test]
    fn a_comment_whose_script_asks_reopens_its_done_task_held_on_the_ask() {
        let factory = factory("asks", true);
        let mut db = done();
        let comment = comment();

        routed(&mut db, &factory, &comment);
        assert_eq!(task(&db).0, "done", "the comment alone reopened the task");
        routed(&mut db, &factory, &request(&comment, Some(QUESTION)));

        let (state, reason, tasks, asks) = task(&db);
        assert_eq!(state, "held");
        assert_eq!(
            reason.as_deref(),
            Some(
                "held: asked by scripts/pre: Is this a duplicate of #12?, until a person answers whether to start it"
            )
        );
        assert_eq!(tasks, 1);
        assert_eq!(asks, [QUESTION]);
        let generation: i64 = db
            .query_row("SELECT generation FROM tasks WHERE id = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(generation, 2);
        let outcome: String = db
            .query_row(
                "SELECT outcome FROM inbox WHERE id = ?1 AND task = 1",
                [comment.id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(outcome, "reopened");
    }

    #[test]
    fn a_comment_whose_script_asks_keeps_a_parked_task_held_on_the_ask() {
        let factory = factory("parked", true);
        let mut db = done();
        db.execute_batch(
            "UPDATE tasks SET state = 'held', reason = 'held: parked' WHERE id = 1;
             INSERT INTO holds (task, reason, kind, resume) VALUES (1, 'parked', 'parked', 'queued');",
        )
        .unwrap();
        let comment = comment();

        routed(&mut db, &factory, &comment);
        routed(&mut db, &factory, &request(&comment, Some(QUESTION)));

        let (state, _, tasks, asks) = task(&db);
        assert_eq!(state, "held");
        assert_eq!(tasks, 1);
        assert_eq!(asks, [QUESTION]);
        let parked: Option<String> = db
            .query_row("SELECT met FROM holds WHERE kind = 'parked'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(parked.is_some(), "the trigger met the park");
    }

    #[test]
    fn a_comment_whose_script_passes_reopens_its_done_task_through_the_request() {
        let factory = factory("passes", true);
        let mut db = done();
        let comment = comment();

        routed(&mut db, &factory, &comment);
        routed(&mut db, &factory, &request(&comment, None));

        let (state, _, tasks, asks) = task(&db);
        assert_ne!(state, "done");
        assert_ne!(state, "held");
        assert_eq!(tasks, 1);
        assert!(asks.is_empty());
    }

    #[test]
    fn a_comment_whose_script_drops_its_request_reopens_nothing() {
        let factory = factory("drops", true);
        let mut db = done();
        let comment = comment();
        let request = request(&comment, None);
        let dropped = Message::new(
            priory_intake::pre::DROPPED,
            json!({ "trigger": "comments", "source": comment.id.to_string(), "key": KEY,
                    "script": "scripts/pre", "exit": 1, "reason": "not for us",
                    "seconds": 0.1 }),
        )
        .id(request.id)
        .time(request.time)
        .subject(KEY);

        routed(&mut db, &factory, &comment);
        routed(&mut db, &factory, &dropped);

        let (state, _, tasks, asks) = task(&db);
        assert_eq!(state, "done");
        assert_eq!(tasks, 1);
        assert!(asks.is_empty());
        let reached: Option<i64> = db
            .query_row(
                "SELECT task FROM inbox WHERE id = ?1",
                [dropped.id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(reached, None);
    }

    #[test]
    fn a_comment_whose_trigger_runs_no_script_reopens_its_done_task_itself() {
        let factory = factory("plain", false);
        let mut db = done();

        routed(&mut db, &factory, &comment());

        assert_ne!(task(&db).0, "done");
    }
}
