//! Notes a task run sends a person with `notify`: a report on the desk and one notification, which
//! never blocks the run.

use crate::listing::task_page;
use crate::post::REPORT;
use crate::tools::Call;
use herdr_bus::Message;
use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::EventLog;
use priory_intake::intake::{NOTIFY_POSTED, NOTIFY_READ};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

/// The inbox subject of a note, which `priory post` refuses.
pub(crate) const SOURCE: &str = "notify";

/// The longest title, in characters: one line on a phone's desk row, and a notification's.
pub(crate) const TITLE_MAX: usize = 80;

/// The shortest gap between two notes of one task.
const EVERY: SignedDuration = SignedDuration::from_mins(10);

/// The longest text, in characters, as long as a posted report line.
const TEXT_MAX: usize = crate::post::LINE_MAX;

const AT: &str = "%Y-%m-%dT%H:%M:%SZ";

/// Stores the note of the run of `call.session` at `now`, which queues its notification, and sends
/// it on the log when this daemon is `runner`. Refuses a second note of the task within `EVERY`.
pub(crate) fn tool(
    db: &mut Connection,
    call: &Call,
    runner: Option<&str>,
    now: Timestamp,
) -> rusqlite::Result<Result<String, String>> {
    let (title, text) = match parse(&call.arguments) {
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
    let seq = post(&tx, run.task, &title, text.as_deref(), runner, &at)?;
    tx.commit()?;
    Ok(Ok(format!(
        "noted as inbox {seq}; a person gets one notification. It does not end your turn."
    )))
}

/// Stores a note of `task` at `at`, which queues its notification, and sends it on the log when
/// this daemon is `runner`. It returns the note's inbox `seq`. The caller checks the title.
pub(crate) fn post(
    tx: &Transaction,
    task: i64,
    title: &str,
    text: Option<&str>,
    runner: Option<&str>,
    at: &str,
) -> rusqlite::Result<i64> {
    let title = cut_title(title);
    let title = title.as_str();
    let data = json!({ "line": line(title, text), "title": title, "text": text, "task": task });
    let seq = store(tx, at, &data, true)?;
    if let Some(me) = runner {
        let key: String = tx.query_row("SELECT key FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
        let posted = crate::runners::stamped(
            NOTIFY_POSTED,
            json!({ "runner": me, "key": key, "title": title, "text": text, "seq": seq }),
            &format!("notify/{me}/{seq}"),
        )
        .subject(me);
        crate::runners::send(tx, &posted)?;
    }
    Ok(seq)
}

/// The title and text of a call's arguments: a title of one line, at most `TITLE_MAX` characters.
fn parse(arguments: &Value) -> Result<(String, Option<String>), String> {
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
            "title has {count} characters, past the {TITLE_MAX} a desk row shows: shorten it and put the rest in text"
        ));
    }
    let text = match &arguments["text"] {
        Value::Null => None,
        Value::String(text) => Some(text.trim().to_owned()).filter(|text| !text.is_empty()),
        _ => return Err("text must be a string".into()),
    };
    let count = text.as_deref().map_or(0, |text| text.chars().count());
    if count > TEXT_MAX {
        return Err(format!(
            "text has {count} characters, past the {TEXT_MAX} the desk keeps: shorten it, or name a file that holds the rest"
        ));
    }
    Ok((title.to_owned(), text))
}

/// The desk line of a note: its title, then its whole text on the same line.
fn line(title: &str, text: Option<&str>) -> String {
    match text {
        Some(text) => format!(
            "{title}: {}",
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        ),
        None => title.to_owned(),
    }
}

/// `text` on one line, cut at a word to at most `TITLE_MAX` characters, ending in "…" when it
/// was longer.
pub(crate) fn cut_title(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= TITLE_MAX {
        return text;
    }
    let head: String = text.chars().take(TITLE_MAX - 1).collect();
    let head = match head.rfind(' ') {
        _ if text[head.len()..].starts_with(' ') => head.as_str(),
        Some(at) if at > 0 => &head[..at],
        _ => head.as_str(),
    };
    format!("{}…", head.trim_end_matches([',', ';', ':', ' ']))
}

/// The title of a note or report stored without one: its first sentence or line, cut as
/// `cut_title` cuts.
pub(crate) fn first_sentence(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.char_indices().peekable();
    let mut end = text.len();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|&(_, next)| next);
        if c == '\n' {
            end = at;
            break;
        }
        if matches!(c, '.' | '?' | '!') && next.is_none_or(char::is_whitespace) {
            end = at + c.len_utf8();
            break;
        }
    }
    cut_title(&text[..end])
}

/// Gives each report on the desk `note`: the title its row shows, the whole text its modal shows
/// with its line breaks, its source, and the task key and runner of another runner's note.
pub(crate) fn attach(db: &Connection, items: &mut [Value]) -> rusqlite::Result<()> {
    let mut read = db.prepare("SELECT subject, data FROM inbox WHERE seq = ?1")?;
    for item in items.iter_mut().filter(|item| item["kind"] == "report") {
        let Some(seq) = item["id"].as_i64() else {
            continue;
        };
        let stored: Option<(String, String)> = read
            .query_row([seq], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let Some((source, data)) = stored else {
            continue;
        };
        let data: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
        let text = if source == SOURCE {
            data["text"].as_str()
        } else {
            data["line"].as_str()
        };
        let title = match data["title"].as_str() {
            Some(title) => cut_title(title),
            None => first_sentence(text.unwrap_or_default()),
        };
        item["note"] = json!({
            "title": title, "text": text, "source": source,
            "key": data["key"], "runner": data["runner"],
        });
    }
    Ok(())
}

/// Stores a note and, when `push`, queues its notification while a browser subscribes.
fn store(tx: &Transaction, at: &str, data: &Value, push: bool) -> rusqlite::Result<i64> {
    tx.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES (lower(hex(randomblob(16))), ?1, ?2, ?3, ?4, '[]', 'report')",
        params![REPORT, SOURCE, at, data.to_string()],
    )?;
    let seq = tx.last_insert_rowid();
    if push {
        tx.execute(
            "INSERT INTO push_queue (kind, item, state) SELECT 'alarm', ?1, 'notify'
             WHERE EXISTS (SELECT 1 FROM push_subscriptions)",
            [seq],
        )?;
    }
    Ok(seq)
}

/// Keeps another runner's note as a report on this view-only machine's desk, which queues its
/// notification here at `now`. A note older than `GAP` came from a backlog after an outage, when
/// its runner sent the notification itself: the desk keeps it, unpushed.
pub(crate) fn mirror(tx: &Transaction, message: &Message, now: Timestamp) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(runner), Some(key), Some(title)) = (
        data["runner"].as_str(),
        data["key"].as_str(),
        data["title"].as_str(),
    ) else {
        return Ok(());
    };
    let title = cut_title(title);
    let text = data["text"]
        .as_str()
        .map(|text| text.chars().take(TEXT_MAX).collect::<String>());
    let text = text.as_deref();
    let line = line(&format!("task {key} on {runner}: {title}"), text);
    let at = message.time.strftime(AT).to_string();
    let seq = data["seq"].as_i64();
    let data = json!({
        "line": line, "title": title, "text": text, "runner": runner, "key": key, "seq": seq,
    });
    let fresh = now.duration_since(message.time) <= crate::runners::GAP;
    store(tx, &at, &data, fresh)?;
    Ok(())
}

/// Marks report `seq` read for a person. On `runner`, a note of its own also goes on the log, so
/// every view-only machine's copy leaves its desk.
pub(crate) fn read(
    db: &mut Connection,
    seq: i64,
    runner: Option<&str>,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let read = match marked(&tx, seq, runner)? {
        Ok(read) => read,
        Err(refused) => return Ok(Err(refused)),
    };
    if let (Some(message), Some(_)) = (read, runner) {
        crate::runners::send(&tx, &message)?;
    }
    tx.commit()?;
    Ok(Ok(format!("{seq} read")))
}

/// Marks report `seq` read on a view-only machine, then sends the read of a copy of another
/// runner's note on `log`, to that runner and every other view-only machine. When `log` refuses
/// it, the read stays here, and reading it again keeps its first time and sends it again.
pub(crate) fn read_viewed(
    db: &mut Connection,
    log: &EventLog,
    seq: i64,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let read = match marked(&tx, seq, None)? {
        Ok(read) => read,
        Err(refused) => return Ok(Err(refused)),
    };
    tx.commit()?;
    if let Some(message) = read
        && let Err(unsent) = crate::runners::publish(log, &message)
    {
        let why = unsent.said("the desk");
        return Ok(Err(format!(
            "{seq} is read here only, and its runner was not told: {why}. Read it again to retry"
        )));
    }
    Ok(Ok(format!("{seq} read")))
}

/// Marks report `seq` read in `tx`, and returns the log message that reads the same note on every
/// machine: for a copy of another runner's note, or for a note of `runner`'s own.
fn marked(
    tx: &Transaction,
    seq: i64,
    runner: Option<&str>,
) -> rusqlite::Result<Result<Option<Message>, String>> {
    if let Err(refused) = crate::post::read(tx, seq) {
        return Ok(Err(refused));
    }
    let note: Option<(Option<String>, Option<i64>)> = tx
        .query_row(
            "SELECT data ->> '$.runner', data ->> '$.seq' FROM inbox
             WHERE seq = ?1 AND type = ?2 AND subject = ?3",
            params![seq, REPORT, SOURCE],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let owner = match note {
        Some((Some(owner), Some(theirs))) => Some((owner, theirs)),
        Some((None, _)) => runner.map(|me| (me.to_owned(), seq)),
        _ => None,
    };
    Ok(Ok(owner.map(|(owner, seq)| {
        crate::runners::stamped(
            NOTIFY_READ,
            json!({ "runner": owner, "seq": seq }),
            &format!("notify-read/{owner}/{seq}"),
        )
        .subject(&owner)
    })))
}

/// Marks read the note a read on the log names: `me`'s own, or this machine's copy of another
/// runner's. Reading it again keeps the first time.
pub(crate) fn read_logged(tx: &Transaction, message: &Message, me: &str) -> rusqlite::Result<()> {
    let (Some(runner), Some(seq)) = (
        message.data["runner"].as_str(),
        message.data["seq"].as_i64(),
    ) else {
        return Ok(());
    };
    tx.execute(
        "UPDATE inbox SET read = coalesce(read, ?5)
         WHERE type = ?1 AND subject = ?2 AND (
           ?3 = ?6 AND seq = ?4 AND data ->> '$.runner' IS NULL
           OR data ->> '$.runner' = ?3 AND data ->> '$.seq' = ?4)",
        params![
            REPORT,
            SOURCE,
            runner,
            seq,
            message.time.strftime(AT).to_string(),
            me
        ],
    )?;
    Ok(())
}

/// The title and path of the notification of note `seq`, or none once a person read it. While a
/// diocese sends the notifications of notes, a runner sends none for its own: the diocese sends them.
pub(crate) fn notice(
    db: &Connection,
    seq: i64,
    diocese_pushes: impl FnOnce() -> rusqlite::Result<bool>,
) -> rusqlite::Result<Option<(String, String)>> {
    let note = db
        .query_row(
            "SELECT data ->> '$.title', data ->> '$.task', data ->> '$.runner' FROM inbox
             WHERE seq = ?1 AND type = ?2 AND subject = ?3 AND read IS NULL
             AND data ->> '$.title' IS NOT NULL",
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
    fn a_title_past_80_characters_or_on_two_lines_is_refused() {
        let mut db = setup();

        for title in ["x".repeat(81), "one\ntwo".to_owned()] {
            assert!(notify(&mut db, json!({ "title": title }), NOW).is_err());
        }

        assert!(queued(&db).is_empty());
        let refused = notify(&mut db, json!({ "title": "x".repeat(81) }), NOW).unwrap_err();
        assert!(refused.contains("put the rest in text"), "{refused}");
        notify(&mut db, json!({ "title": "x".repeat(80) }), NOW).unwrap();
    }

    /// The desk's reports with their `note`, as the desk listing gives them.
    fn desk_notes(db: &Connection) -> Vec<Value> {
        let mut reports = desk_reports(db);
        attach(db, &mut reports).unwrap();
        reports
            .into_iter()
            .map(|item| item["note"].clone())
            .collect()
    }

    #[test]
    fn a_notes_desk_row_carries_its_title_and_its_text_with_its_paragraphs() {
        let mut db = setup();
        let text = "PR 7 passed every check.\n\nIt waits for a review.";

        notify(
            &mut db,
            json!({ "title": "PR 7 is green", "text": text }),
            NOW,
        )
        .unwrap();

        assert_eq!(
            desk_notes(&db),
            [
                json!({ "title": "PR 7 is green", "text": text, "source": "notify",
                     "key": null, "runner": null })
            ]
        );
    }

    #[test]
    fn a_mirrored_title_past_80_characters_is_cut_at_a_word_not_refused() {
        let title = format!("{} tail", "word ".repeat(20).trim());
        let message = crate::runners::stamped(
            NOTIFY_POSTED,
            json!({ "runner": "runner-b", "key": "cli:b", "title": title, "seq": 4 }),
            "notify/runner-b/4",
        );
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();

        mirror(&tx, &message, message.time).unwrap();
        tx.commit().unwrap();

        let note = &desk_notes(&db)[0];
        let cut = note["title"].as_str().unwrap();
        assert_eq!(cut, format!("{}…", "word ".repeat(16).trim()));
        assert_eq!(
            (note["key"].as_str(), note["runner"].as_str()),
            (Some("cli:b"), Some("runner-b"))
        );
    }

    #[test]
    fn a_report_with_no_title_shows_its_first_sentence_cut_at_a_word() {
        for (text, title) in [
            (
                "3 issues moved. ENG-12 lost its assignee.",
                "3 issues moved.",
            ),
            (
                "Release 1.3.75 is out? Yes, today.",
                "Release 1.3.75 is out?",
            ),
            ("One line\nand the next", "One line"),
            ("no stop at all", "no stop at all"),
            ("", ""),
        ] {
            assert_eq!(first_sentence(text), title, "{text}");
        }
        let long = format!("{}and more.", "ünïcode word ".repeat(10));
        let cut = first_sentence(&long);
        assert!(
            cut.ends_with("word…") && cut.chars().count() <= TITLE_MAX,
            "{cut}"
        );
    }

    proptest::proptest! {
        #[test]
        fn a_derived_title_is_one_line_of_at_most_80_characters(text in "\\PC{0,300}") {
            let title = first_sentence(&text);
            proptest::prop_assert!(title.chars().count() <= TITLE_MAX, "{title}");
            proptest::prop_assert!(!title.contains(['\n', '\r']), "{title}");
            proptest::prop_assert_eq!(cut_title(&title), title.clone());
        }
    }

    #[test]
    fn a_long_note_shows_whole_on_its_runners_desk_and_a_dioceses_and_one_past_4000_is_refused() {
        let mut db = setup();
        let text = format!("{} So the fix lands next.", "word ".repeat(700));
        let call = Call {
            tool: "notify".into(),
            session: "s".into(),
            arguments: json!({ "title": "Found it", "text": text }),
        };

        tool(&mut db, &call, Some("desktop"), NOW.parse().unwrap())
            .unwrap()
            .unwrap();

        let what = desk_reports(&db)[0]["what"].as_str().unwrap().to_owned();
        assert!(what.ends_with("So the fix lands next."), "{what}");
        let sent: String = db
            .query_row("SELECT message FROM sends", [], |row| row.get(0))
            .unwrap();
        let message: Message = serde_json::from_str(&sent).unwrap();
        let mut diocese = crate::state::memory();
        let tx = diocese.transaction().unwrap();
        mirror(&tx, &message, message.time).unwrap();
        tx.commit().unwrap();
        let mirrored = desk_reports(&diocese)[0]["what"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(mirrored.starts_with("notify: task cli:a on desktop: Found it: word"));
        assert!(mirrored.ends_with("So the fix lands next."), "{mirrored}");
        let long = json!({ "title": "long", "text": "x".repeat(TEXT_MAX + 1) });
        let refused = notify(&mut db, long, "2026-12-16T11:00:00Z").unwrap_err();
        assert!(refused.contains("4001 characters"), "{refused}");
    }

    #[test]
    fn a_note_stored_with_a_cut_line_shows_its_whole_text() {
        let db = setup();
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES ('n', 'priory.report', 'notify', ?1, json_object('line', 'Found it: So the',
               'title', 'Found it', 'text', 'So the fix lands next.', 'task', 1), '[]', 'report')",
            [NOW],
        )
        .unwrap();

        let reports = desk_reports(&db);

        assert_eq!(
            reports[0]["what"],
            "notify: Found it: So the fix lands next."
        );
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
        mirror(&tx, &message, message.time).unwrap();
        tx.commit().unwrap();
        let queued = queued(&diocese);
        assert_eq!(queued.len(), 1);
        assert_eq!(
            notice(&diocese, queued[0].0, || Ok(true)).unwrap(),
            Some(("PR 7 is green".to_owned(), "/".to_owned())),
            "the diocese sends another runner's note while it sends asks"
        );
    }

    /// Notes the diocese's heartbeat a minute ago: it sends asks' notifications, and notes' when
    /// `notes`.
    fn diocese_beat(db: &Connection, notes: bool) {
        db.execute_batch(
            "INSERT INTO diocese (id, last, back) VALUES (1, unixepoch() - 60, 0);
             INSERT INTO diocese_pushes (id, last) VALUES (1, unixepoch() - 60);",
        )
        .unwrap();
        if notes {
            db.execute(
                "INSERT INTO diocese_notes (id, last) VALUES (1, unixepoch() - 60)",
                [],
            )
            .unwrap();
        }
    }

    #[test]
    fn a_runner_sends_its_own_note_while_an_older_diocese_sends_only_asks() {
        for (notes, sends) in [(false, true), (true, false)] {
            let mut db = setup();
            diocese_beat(&db, notes);
            let call = Call {
                tool: "notify".into(),
                session: "s".into(),
                arguments: json!({ "title": "PR 7 is green" }),
            };
            tool(&mut db, &call, Some("desktop"), NOW.parse().unwrap())
                .unwrap()
                .unwrap();
            let (seq, _) = queued(&db)[0].clone();

            let notice = notice(&db, seq, || crate::push::diocese_pushes_notes(&db)).unwrap();

            assert_eq!(notice.is_some(), sends, "the diocese sends notes: {notes}");
        }
    }

    #[test]
    fn a_diocese_keeps_a_backlog_note_older_than_the_heartbeat_gap_unpushed() {
        let mut diocese = setup();
        let note = |minutes: i64| {
            crate::runners::stamped(
                NOTIFY_POSTED,
                json!({ "runner": "desktop", "key": "cli:a", "title": format!("{minutes} ago") }),
                &format!("notify/desktop/{minutes}"),
            )
            .time(NOW.parse::<Timestamp>().unwrap() - SignedDuration::from_mins(minutes))
        };
        let tx = diocese.transaction().unwrap();
        let now = NOW.parse().unwrap();
        mirror(&tx, &note(60), now).unwrap();
        mirror(&tx, &note(1), now).unwrap();
        tx.commit().unwrap();

        let titles: Vec<_> = desk_reports(&diocese)
            .iter()
            .map(|report| report["title"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(titles.len(), 2, "the desk keeps both: {titles:?}");
        let pushed: Vec<String> = queued(&diocese)
            .iter()
            .map(|(seq, _)| notice(&diocese, *seq, || Ok(true)).unwrap().unwrap().0)
            .collect();
        assert_eq!(pushed, ["1 ago"]);
    }

    #[test]
    fn a_titleless_notify_report_shows_its_line_on_the_desk_and_pushes_nothing() {
        let db = setup();
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES ('n', 'priory.report', 'notify', ?1, json_object('line', 'backup done'),
               '[]', 'report')",
            [NOW],
        )
        .unwrap();
        let seq = db.last_insert_rowid();

        let reports = desk_reports(&db);

        assert_eq!(reports.len(), 1, "{reports:?}");
        assert_eq!(reports[0]["title"], "backup done");
        assert_eq!(notice(&db, seq, || Ok(false)).unwrap(), None);
    }

    #[test]
    fn a_view_only_read_the_log_refuses_stays_read_here_and_keeps_its_first_time() {
        let mut viewer = setup();
        let copy = crate::runners::stamped(
            NOTIFY_POSTED,
            json!({ "runner": "desktop", "key": "cli:a", "title": "PR 7 is green", "seq": 4 }),
            "notify/desktop/4",
        );
        let tx = viewer.transaction().unwrap();
        mirror(&tx, &copy, priory_runtime::clock::wall()).unwrap();
        tx.commit().unwrap();
        let seq: i64 = viewer
            .query_row("SELECT max(seq) FROM inbox", [], |row| row.get(0))
            .unwrap();
        let down = EventLog {
            backend: priory_factory::factory::Backend::Postgres,
            url_env: Some("PRIORY_NOTES_TEST_UNSET_LOG_URL".into()),
            ..EventLog::default()
        };
        let read_at = |db: &Connection| -> Option<String> {
            db.query_row("SELECT read FROM inbox WHERE seq = ?1", [seq], |row| {
                row.get(0)
            })
            .unwrap()
        };

        let first = read_viewed(&mut viewer, &down, seq).unwrap();
        let at = read_at(&viewer);
        viewer
            .execute(
                "UPDATE inbox SET read = '2026-12-16T09:00:00Z' WHERE seq = ?1",
                [seq],
            )
            .unwrap();
        let again = read_viewed(&mut viewer, &down, seq).unwrap();

        assert!(first.unwrap_err().contains("read here only"));
        assert!(at.is_some(), "the local read stays");
        assert!(again.is_err(), "a replay sends it again");
        assert_eq!(read_at(&viewer).as_deref(), Some("2026-12-16T09:00:00Z"));
        assert!(desk_reports(&viewer).is_empty());
    }
}
