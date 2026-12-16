//! Notes a task run sends a person with `notify`: a report on the desk and one notification, which
//! never blocks the run.

use crate::listing::task_page;
use crate::post::REPORT;
use crate::tools::Call;
use herdr_bus::Message;
use jiff::{SignedDuration, Timestamp};
use priory_intake::intake::NOTIFY_POSTED;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

/// The inbox subject of a note, which `priory post` refuses.
pub(crate) const SOURCE: &str = "notify";

/// The longest title, in characters, as a notification carries it.
const TITLE_MAX: usize = 120;

/// The shortest gap between two notes of one task.
const EVERY: SignedDuration = SignedDuration::from_mins(10);

/// The longest desk line, as a posted report's.
const LINE_MAX: usize = 500;

const AT: &str = "%Y-%m-%dT%H:%M:%SZ";

/// Stores the note of the run of `call.session` at `now`, which queues its notification, and sends
/// it on the log when this daemon is `runner`. Refuses a second note of the task within `EVERY`.
pub(crate) fn tool(
    db: &mut Connection,
    call: &Call,
    runner: Option<&str>,
    now: Timestamp,
) -> rusqlite::Result<Result<String, String>> {
    let (title, text) = match read(&call.arguments) {
        Ok(note) => note,
        Err(refused) => return Ok(Err(refused)),
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(run) = crate::tools::live_run(&tx, &call.session)? else {
        return Ok(Err(format!("no live run has session {}", call.session)));
    };
    let last: Option<String> = tx.query_row(
        "SELECT max(time) FROM inbox WHERE type = ?1 AND subject = ?2 AND data ->> '$.task' = ?3",
        params![REPORT, SOURCE, run.task],
        |row| row.get(0),
    )?;
    let at = now.strftime(AT).to_string();
    if let Some(last) = last {
        let next = last
            .parse::<Timestamp>()
            .map_or(now, |last| last + EVERY)
            .strftime(AT)
            .to_string();
        if next > at {
            return Ok(Err(format!(
                "this task sent a note at {last}: send the next one after {next}, or call ask if a person must decide now"
            )));
        }
    }
    let data = json!({ "line": line(&title, text.as_deref()), "title": title, "text": text, "task": run.task });
    let seq = store(&tx, &at, &data)?;
    if let Some(me) = runner {
        let key: String =
            tx.query_row("SELECT key FROM tasks WHERE id = ?1", [run.task], |row| {
                row.get(0)
            })?;
        let posted = crate::runners::stamped(
            NOTIFY_POSTED,
            json!({ "runner": me, "key": key, "title": title, "text": text }),
            &format!("notify/{me}/{seq}"),
        )
        .subject(me);
        crate::runners::send(&tx, &posted)?;
    }
    tx.commit()?;
    Ok(Ok(format!(
        "noted as inbox {seq}; a person gets one notification. It does not end your turn."
    )))
}

/// The title and text of a call's arguments: a title of one line, at most `TITLE_MAX` characters.
fn read(arguments: &Value) -> Result<(String, Option<String>), String> {
    if let Some(name) = arguments.as_object().and_then(|fields| {
        fields
            .keys()
            .find(|name| !["title", "text"].contains(&name.as_str()))
    }) {
        return Err(format!("notify takes title and text, not {name}"));
    }
    let title = arguments["title"]
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .ok_or("title must be a non-empty string")?;
    if title.contains(['\n', '\r']) {
        return Err("title must be one line".into());
    }
    let count = title.chars().count();
    if count > TITLE_MAX {
        return Err(format!(
            "title has {count} characters, past the {TITLE_MAX} a notification shows: shorten it and put the rest in text"
        ));
    }
    let text = match &arguments["text"] {
        Value::Null => None,
        Value::String(text) => Some(text.trim().to_owned()).filter(|text| !text.is_empty()),
        _ => return Err("text must be a string".into()),
    };
    Ok((title.to_owned(), text))
}

/// The desk line of a note: its title, then its text on the same line.
fn line(title: &str, text: Option<&str>) -> String {
    let line = match text {
        Some(text) => format!(
            "{title}: {}",
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        ),
        None => title.to_owned(),
    };
    line.chars().take(LINE_MAX).collect()
}

/// Stores a note and queues its notification while a browser subscribes.
fn store(tx: &Transaction, at: &str, data: &Value) -> rusqlite::Result<i64> {
    tx.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES (lower(hex(randomblob(16))), ?1, ?2, ?3, ?4, '[]', 'report')",
        params![REPORT, SOURCE, at, data.to_string()],
    )?;
    let seq = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO push_queue (kind, item, state) SELECT 'alarm', ?1, 'notify'
         WHERE EXISTS (SELECT 1 FROM push_subscriptions)",
        [seq],
    )?;
    Ok(seq)
}

/// Keeps another runner's note as a report on this view-only machine's desk, which queues its
/// notification here.
pub(crate) fn mirror(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(key), Some(title)) = (
        data["runner"].as_str(),
        data["key"].as_str(),
        data["title"].as_str(),
    ) else {
        return Ok(());
    };
    let title: String = title.chars().take(TITLE_MAX).collect();
    let text = data["text"].as_str();
    let line = line(&format!("task {key} on {runner}: {title}"), text);
    let at = message.time.strftime(AT).to_string();
    let data = json!({ "line": line, "title": title, "text": text, "runner": runner, "key": key });
    store(tx, &at, &data)?;
    Ok(())
}

/// The title and path of the notification of note `seq`, or none once a person read it. While a
/// diocese sends notifications, a runner sends none for its own notes: the diocese sends them.
pub(crate) fn notice(
    db: &Connection,
    seq: i64,
    diocese_pushes: impl FnOnce() -> rusqlite::Result<bool>,
) -> rusqlite::Result<Option<(String, String)>> {
    let note = db
        .query_row(
            "SELECT data ->> '$.title', data ->> '$.task', data ->> '$.runner' FROM inbox
             WHERE seq = ?1 AND type = ?2 AND subject = ?3 AND read IS NULL",
            params![seq, REPORT, SOURCE],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((title, task, runner)) = note else {
        return Ok(None);
    };
    if runner.is_none() && diocese_pushes()? {
        eprintln!(
            "priory daemon: the diocese sends the notification of note {seq}, not this runner"
        );
        return Ok(None);
    }
    Ok(Some((
        title,
        task.map_or_else(|| "/".to_owned(), task_page),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Call;

    const NOW: &str = "2026-12-16T10:00:00Z";

    /// A state with one subscription and one running task whose run has session `s`.
    fn setup() -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO push_subscriptions (endpoint, p256dh, auth)
               VALUES ('https://fcm.googleapis.com/fcm/send/one', 'k', 'a');
             INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:a', 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
             INSERT INTO runs (task, step, agent, tmux, session, harness)
             VALUES (1, 'implement', 'implementer', 'priory-1', 's', 'claude-code');",
        )
        .unwrap();
        db
    }

    fn notify(db: &mut Connection, arguments: Value, now: &str) -> Result<String, String> {
        let call = Call {
            tool: "notify".into(),
            session: "s".into(),
            arguments,
        };
        tool(db, &call, None, now.parse().unwrap()).unwrap()
    }

    fn queued(db: &Connection) -> Vec<(i64, String)> {
        db.prepare("SELECT item, state FROM push_queue ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn desk_reports(db: &Connection) -> Vec<Value> {
        let items = crate::listing::rows(db, &crate::listing::desk_items(), []).unwrap();
        items
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "report")
            .cloned()
            .collect()
    }

    #[test]
    fn a_note_shows_on_the_desk_with_its_task_and_queues_one_notification_without_its_text() {
        let mut db = setup();

        let reply = notify(
            &mut db,
            json!({ "title": "PR 7 is green", "text": "secret detail" }),
            NOW,
        );

        assert!(reply.unwrap().contains("does not end your turn"));
        let reports = desk_reports(&db);
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert_eq!(reports[0]["task"], 1);
        assert_eq!(reports[0]["title"], "PR 7 is green");
        assert_eq!(reports[0]["priority"], "info");
        let seq = reports[0]["id"].as_i64().unwrap();
        assert_eq!(queued(&db), [(seq, "notify".to_owned())]);
        assert_eq!(
            notice(&db, seq, || Ok(false)).unwrap(),
            Some(("PR 7 is green".to_owned(), "/tasks/1".to_owned()))
        );
        db.execute(
            "UPDATE inbox SET read = ?1 WHERE seq = ?2",
            params![NOW, seq],
        )
        .unwrap();
        assert!(desk_reports(&db).is_empty());
        assert_eq!(notice(&db, seq, || Ok(false)).unwrap(), None);
    }

    #[test]
    fn a_second_note_within_10_minutes_is_refused_and_one_after_goes_out() {
        let mut db = setup();
        notify(&mut db, json!({ "title": "one" }), NOW).unwrap();

        let refused = notify(&mut db, json!({ "title": "two" }), "2026-12-16T10:09:59Z");

        let refused = refused.unwrap_err();
        assert!(refused.contains("after 2026-12-16T10:10:00Z"), "{refused}");
        assert_eq!(queued(&db).len(), 1);
        notify(&mut db, json!({ "title": "three" }), "2026-12-16T10:10:00Z").unwrap();
        assert_eq!(queued(&db).len(), 2);
    }

    #[test]
    fn a_title_past_120_characters_or_on_two_lines_is_refused() {
        let mut db = setup();

        for title in ["x".repeat(121), "one\ntwo".to_owned()] {
            assert!(notify(&mut db, json!({ "title": title }), NOW).is_err());
        }

        assert!(queued(&db).is_empty());
        notify(&mut db, json!({ "title": "x".repeat(120) }), NOW).unwrap();
    }

    #[test]
    fn quiet_drops_a_notes_notification_unsent() {
        let mut db = setup();
        crate::quiet::set(&db, "2999-01-01T00:00:00Z").unwrap();
        notify(&mut db, json!({ "title": "PR 7 is green" }), NOW).unwrap();
        assert_eq!(queued(&db).len(), 1);

        let home = std::env::temp_dir().join(format!("priory-notes-{}", std::process::id()));
        crate::push::tick(&db, &home, &mut crate::push::Sending::default()).unwrap();

        assert!(queued(&db).is_empty());
        assert_eq!(desk_reports(&db).len(), 1, "the desk keeps the note");
    }

    #[test]
    fn a_runner_leaves_its_note_to_a_diocese_that_sends_and_the_diocese_queues_one() {
        let mut db = setup();
        let call = Call {
            tool: "notify".into(),
            session: "s".into(),
            arguments: json!({ "title": "PR 7 is green", "text": "detail" }),
        };
        tool(&mut db, &call, Some("desktop"), NOW.parse().unwrap())
            .unwrap()
            .unwrap();
        let (seq, _) = queued(&db)[0].clone();

        assert_eq!(notice(&db, seq, || Ok(true)).unwrap(), None);

        let sent: String = db
            .query_row("SELECT message FROM sends", [], |row| row.get(0))
            .unwrap();
        let message: Message = serde_json::from_str(&sent).unwrap();
        assert_eq!(message.kind, NOTIFY_POSTED);
        let diocese = crate::state::memory();
        diocese
            .execute(
                "INSERT INTO push_subscriptions (endpoint, p256dh, auth)
                 VALUES ('https://fcm.googleapis.com/fcm/send/two', 'k', 'a')",
                [],
            )
            .unwrap();
        let mut diocese = diocese;
        let tx = diocese.transaction().unwrap();
        mirror(&tx, &message).unwrap();
        tx.commit().unwrap();
        let queued = queued(&diocese);
        assert_eq!(queued.len(), 1);
        assert_eq!(
            notice(&diocese, queued[0].0, || Ok(true)).unwrap(),
            Some(("PR 7 is green".to_owned(), "/".to_owned())),
            "the diocese sends another runner's note while it sends asks"
        );
    }
}
