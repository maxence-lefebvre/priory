//! The notification each queued row becomes: its title, its text and the page it opens.

use super::senders::{diocese_pushes, diocese_pushes_jams, diocese_pushes_notes};
use crate::listing::{ASK_ID, TASK_NAME, ask_page, task_page};
use rusqlite::{Connection, OptionalExtension, params};

/// The longest title a notification carries, in characters.
const TITLE: usize = 120;
/// Where a stall's or a jam's notification opens: Work's room group, which holds the queue.
const QUEUE_PAGE: &str = "/work?group=room";

/// Row `row`'s notification as JSON, `{"id", "title", "url"}` and nothing else. `id` names the
/// row, with the time it was queued, so a service worker drops a copy even after a new state file
/// starts its rows at 1 again. The notification is `None` once the row left the queue, the ask
/// closed or was asked again, the task left the state that queued it, or a person snoozed the
/// item: those send nothing.
pub(super) fn notice(db: &Connection, row: i64) -> rusqlite::Result<Option<String>> {
    let now = crate::stall::clock();
    let snoozed = |kind: &str, item: &str| {
        format!(
            "NOT EXISTS (SELECT 1 FROM snoozes WHERE kind = '{kind}' AND item = {item}
             AND back IS NULL AND until > strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))"
        )
    };
    let queued = db
        .query_row(
            "SELECT kind, item, revision, state, created FROM push_queue WHERE id = ?1",
            [row],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((kind, item, revision, state, created)) = queued else {
        return Ok(None);
    };
    let notice = if state
        .as_deref()
        .is_some_and(|state| state.starts_with("again:"))
    {
        repeated(db, item, revision, now)?
    } else if kind == "ask" && state.as_deref() == Some("remote") {
        // Another runner's ask, as its last post listed it: the snooze is that runner's.
        db.query_row(
            "SELECT coalesce(data ->> '$.title',
               'task ' || (data ->> '$.key') || ' asks at ' || (data ->> '$.step'),
               'ask ' || (data ->> '$.id')), runner || ':' || ask FROM remote_asks
             WHERE rowid = ?1 AND data ->> '$.revision' IS ?2 AND data ->> '$.state' = 'open'
             AND EXISTS (SELECT 1 FROM view_only)
             AND coalesce(data ->> '$.snoozed_until', '') <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
            params![item, revision],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    ask_page(&row.get::<_, String>(1)?, None),
                ))
            },
        )
        .optional()?
    } else if kind == "ask" && diocese_pushes(db)? {
        eprintln!(
            "priory daemon: the diocese sends the notification of ask {item}, not this runner"
        );
        None
    } else if kind == "ask" {
        db.query_row(
            &format!(
                // A question can hold a result's summary, so an untitled ask names its task and step.
                "SELECT coalesce(asks.title, {TASK_NAME} || ' asks at ' || asks.step,
                   'ask ' || asks.name), CAST({ASK_ID} AS TEXT), tasks.key, asks.task FROM asks
                 LEFT JOIN tasks ON tasks.id = asks.task
                 WHERE asks.id = ?1 AND asks.revision IS ?2
                 AND asks.answer IS NULL AND asks.withdrawn IS NULL
                 AND (asks.task IS NULL OR tasks.state NOT IN ('done', 'failed', 'dropped'))
                 AND asks.id NOT IN (SELECT ask FROM ({}))
                 AND {}",
                crate::suppress::INTAKE_FOLDS,
                snoozed("ask", "asks.id")
            ),
            params![item, revision],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    ask_page(&row.get::<_, String>(1)?, row.get(3)?),
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?
        // An aggregate's title says how many wait, and its task tells this push from the others.
        .map(|(title, url, key)| {
            crate::aggregate::title(db, item).map(|aggregate| match (aggregate, key) {
                (Some(aggregate), Some(key)) => (format!("{aggregate}; task {key}"), url),
                (Some(aggregate), None) => (aggregate, url),
                (None, _) => (title, url),
            })
        })
        .transpose()?
    } else if state.as_deref() == Some("notify") {
        crate::notes::notice(db, item, || diocese_pushes_notes(db))?
    } else if state.as_deref() == Some("cap") {
        // Gone once the cap's window ended or its spend fell back under it.
        db.query_row(
            "SELECT line FROM spend_reached WHERE rowid = ?1",
            [item],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|line| (line, "/".to_owned()))
    } else if state.as_deref() == Some("stall") {
        // Only the row the alarm queued sends, never the one `push_a_stall` queued at the start.
        let alarmed = db
            .query_row(
                "SELECT 1 FROM stall_alarms WHERE stall = ?1 AND row = ?2",
                params![item, row],
                |_| Ok(()),
            )
            .optional()?;
        match alarmed {
            Some(()) => crate::listing::alarm(db, "stall", &serde_json::json!(item), now)?
                .map(|(title, _)| (title, QUEUE_PAGE.to_owned())),
            None => None,
        }
    } else if state.as_deref() == Some("jam") {
        // Only the row the alarm queued sends. While a diocese sends jams' pushes, a runner sends
        // none for its own: the diocese sends it from the log.
        match crate::jam::pushed(db, item, row)? {
            Some(true) if diocese_pushes_jams(db)? => {
                eprintln!(
                    "priory daemon: the diocese sends the push of jam {item}, not this runner"
                );
                None
            }
            Some(_) => crate::listing::alarm(db, "jam", &serde_json::json!(item), now)?
                .map(|(title, _)| (title, QUEUE_PAGE.to_owned())),
            None => None,
        }
    } else if state.as_deref() == Some("delivery") {
        // Only the ask's latest delivery stands on the desk, under the ask's name.
        let name = db
            .query_row(
                "SELECT asks.name FROM deliveries JOIN asks ON asks.id = deliveries.ask
                 WHERE deliveries.id = ?1 AND deliveries.id =
                   (SELECT max(id) FROM deliveries AS later WHERE later.ask = deliveries.ask)",
                [item],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        match name {
            Some(name) => crate::listing::alarm(db, "delivery", &serde_json::json!(name), now)?
                .map(|(title, _)| (title, ask_page(&name, None))),
            None => None,
        }
    } else if let Some(state @ ("report" | "landed" | "prompt" | "command")) = state.as_deref() {
        let kind = if state == "landed" { "report" } else { state };
        crate::listing::alarm(db, kind, &serde_json::json!(item), now)?.map(|(title, task)| {
            let url = task.map_or_else(|| "/".to_owned(), task_page);
            (title, url)
        })
    } else {
        db.query_row(
            &format!(
                "SELECT {TASK_NAME} || ' ' || state FROM tasks
                 WHERE id = ?1 AND state IS ?2 AND {}",
                snoozed("task", "tasks.id")
            ),
            params![item, state],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|title| (title, task_page(item)))
    };
    Ok(notice.map(|(title, url)| {
        let title: String = title.chars().take(TITLE).collect();
        let id = format!("{created}/{row}");
        serde_json::json!({ "id": id, "title": title, "url": url }).to_string()
    }))
}

/// The repeat that `repeats` row `row` queued as its `count`th: none once the item repeated
/// again, came back as a new occurrence, or left the desk, or a person acknowledged or snoozed it.
fn repeated(
    db: &Connection,
    row: i64,
    count: Option<i64>,
    now: jiff::Timestamp,
) -> rusqlite::Result<Option<(String, String)>> {
    let queued = db
        .query_row(
            "SELECT kind, item, mark FROM repeats WHERE rowid = ?1 AND count IS ?2",
            params![row, count],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((kind, id, mark)) = queued else {
        return Ok(None);
    };
    if kind == "ask" && diocese_pushes(db)? {
        return Ok(None);
    }
    let item = crate::listing::unseen(db, now)?.into_iter().find(|item| {
        item["kind"] == *kind && crate::repeat::text(&item["id"]) == id && item["mark"] == *mark
    });
    Ok(item.map(|item| {
        let url = match (kind.as_str(), item["task"].as_i64()) {
            ("ask", task) => ask_page(&id, task),
            ("stall" | "jam", _) => QUEUE_PAGE.to_owned(),
            (_, Some(task)) => task_page(task),
            _ => "/".to_owned(),
        };
        (crate::repeat::title(&item), url)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::push::sending::Sending;
    use crate::push::subscriptions::{Kind, targets};
    use crate::push::testing::{Service, listed, queued, read, settle, setup};
    use std::time::Duration;

    /// An open stall that began 6 minutes ago, for task 1.
    fn stall_6_minutes_old(db: &Connection) {
        db.execute(
            "INSERT INTO stalls (resource, missing, task, since)
             VALUES ('disk', '3 GB', 1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-6 minutes'))",
            [],
        )
        .unwrap();
    }

    #[test]
    fn a_stall_is_sent_once_when_its_desk_row_turns_an_alarm() {
        let (home, db) = setup("debounce", 0);
        db.execute(
            "UPDATE push_subscriptions SET kinds = '{\"stall\":true}'",
            [],
        )
        .unwrap();
        stall_6_minutes_old(&db);
        let service = Service::new(&["201", "201"]);
        let mut sending = Sending::default();
        settle(
            &db,
            &home,
            &mut sending,
            priory_runtime::clock::stopwatch(),
            &service,
        );
        assert_eq!((*service.posts.borrow(), queued(&db)), (0, vec![]));

        crate::stall::alarm(&db, priory_runtime::clock::wall()).unwrap();
        settle(
            &db,
            &home,
            &mut sending,
            priory_runtime::clock::stopwatch(),
            &service,
        );
        crate::stall::alarm(&db, priory_runtime::clock::wall()).unwrap();
        settle(
            &db,
            &home,
            &mut sending,
            priory_runtime::clock::stopwatch(),
            &service,
        );
        assert_eq!((*service.posts.borrow(), queued(&db)), (1, vec![]));
        priory_runtime::runtime::remove_sealed(&home);
    }

    #[test]
    fn a_stall_notifies_until_it_ends() {
        let (home, db) = setup("stall", 0);
        stall_6_minutes_old(&db);
        assert_eq!(
            super::notice(&db, 1).unwrap(),
            None,
            "the row queued at its start"
        );
        crate::stall::alarm(&db, priory_runtime::clock::wall()).unwrap();
        let notice: serde_json::Value = read(&db, 2);
        assert_eq!(
            (&notice["title"], &notice["url"]),
            (
                &"the queue is stalled: short of disk".into(),
                &"/work?group=room".into()
            )
        );

        db.execute("UPDATE stalls SET ended = since", []).unwrap();
        assert_eq!(super::notice(&db, 2).unwrap(), None);
        priory_runtime::runtime::remove_sealed(&home);
    }

    #[test]
    fn each_notification_carries_an_id_a_service_worker_can_drop_a_copy_by() {
        let (home, db) = setup("id", 2);
        let read = |row| {
            let text = notice(&db, row).unwrap().unwrap();
            serde_json::from_str::<serde_json::Value>(&text).unwrap()
        };
        let (one, two) = (read(1), read(2));
        assert_eq!(one["title"], "task cli:a blocked");
        assert!(one["id"].as_str().unwrap().ends_with("/1"));
        assert_ne!(one["id"], two["id"]);
        priory_runtime::runtime::remove_sealed(&home);
    }

    #[test]
    fn an_outside_ask_opens_its_page_by_its_name() {
        let (home, mut db) = setup("outside", 0);
        for _ in 0..5 {
            db.execute(
                "INSERT INTO asks (task, step, kind, question, options) VALUES (1, 'code', 'agent', 'filler', '[]')",
                [],
            )
            .unwrap();
        }
        crate::tools::ask_outside(
            &mut db,
            "notify.test",
            &serde_json::json!({"question": "ship it?"}),
            None,
            &[],
        )
        .unwrap()
        .unwrap();
        let row: i64 = db
            .query_row(
                "SELECT max(id) FROM push_queue WHERE kind = 'ask'",
                [],
                |row| row.get(0),
            )
            .unwrap();

        let url = read(&db, row)["url"].clone();
        assert_eq!(url, "/asks/notify.test");
        assert_eq!(url, listed(&db, "ship it?"));
        priory_runtime::runtime::remove_sealed(&home);
    }

    #[test]
    fn a_task_ask_opens_its_entry_in_its_task_thread() {
        let (home, db) = setup("task-ask", 0);
        db.execute(
            "INSERT INTO asks (task, step, kind, question, options) VALUES (1, 'code', 'agent', 'which way?', '[]')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO asks (task, step, kind, name, question, options)
             VALUES (1, 'code', 'agent', 'gate-1-1', 'grade again?', '[]')",
            [],
        )
        .unwrap();
        let rows: Vec<i64> = db
            .prepare("SELECT id FROM push_queue WHERE kind = 'ask' ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        assert_eq!(read(&db, rows[0])["url"], "/?card=ask%3A1");
        assert_eq!(read(&db, rows[1])["url"], "/?card=ask%3Agate-1-1");
        priory_runtime::runtime::remove_sealed(&home);
    }

    #[test]
    fn a_new_member_of_an_aggregate_sends_one_push_with_its_title_and_count() {
        let (home, db) = setup("aggregate", 0);
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source) VALUES
               ('cli:b', 'build', 'approve-plan', 'running', 'cli', 'b'),
               ('cli:c', 'build', 'approve-plan', 'running', 'cli', 'c');
             INSERT INTO asks (task, step, kind, question, options)
               VALUES (1, 'approve-plan', 'step', 'Approve?', '[]'),
                      (2, 'approve-plan', 'step', 'Approve?', '[]');",
        )
        .unwrap();
        let before: i64 = db
            .query_row("SELECT max(id) FROM push_queue", [], |row| row.get(0))
            .unwrap();
        db.execute(
            "INSERT INTO asks (task, step, kind, question, options)
             VALUES (3, 'approve-plan', 'step', 'Approve?', '[]')",
            [],
        )
        .unwrap();
        let rows: Vec<i64> = db
            .prepare("SELECT id FROM push_queue WHERE id > ?1")
            .unwrap()
            .query_map([before], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        assert_eq!(rows.len(), 1);
        assert_eq!(
            read(&db, rows[0])["title"],
            "3 plans wait at approve-plan; task cli:c"
        );
        assert_eq!(read(&db, rows[0])["url"], "/?card=ask%3A3");
        priory_runtime::runtime::remove_sealed(&home);
    }

    #[test]
    fn a_repeat_says_again_and_sends_nothing_once_acknowledged() {
        let (home, db) = setup("again", 0);
        let now = crate::stall::clock();
        let every = Duration::from_secs(60);
        crate::repeat::tick(&db, every, now).unwrap();
        let later = jiff::Timestamp::from_second(now.as_second() + 60).unwrap();
        crate::repeat::tick(&db, every, later).unwrap();
        let row = queued(&db)[0];

        let notice = read(&db, row);
        db.execute(
            "INSERT INTO acks (kind, item, mark, by, at) SELECT kind, item, mark, 'me', 'now' FROM repeats",
            [],
        )
        .unwrap();

        assert_eq!(notice["title"], "again: task cli:a blocked");
        assert_eq!(notice["url"], "/tasks/1");
        assert_eq!(targets(&db, row).unwrap().len(), 1);
        assert_eq!(super::notice(&db, row).unwrap(), None);
        priory_runtime::runtime::remove_sealed(&home);
    }

    #[test]
    fn an_alarm_opens_the_page_the_tasks_list_links() {
        let (home, db) = setup("alarm-url", 1);
        let tasks = crate::listing::tasks(&db, None, None, &[], false).unwrap();
        let id = &tasks["tasks"][0]["id"];
        assert_eq!(read(&db, 1)["url"], format!("/tasks/{id}"));
        priory_runtime::runtime::remove_sealed(&home);
    }

    #[test]
    fn a_schedule_tasks_pushes_name_it_by_the_title_the_tasks_list_shows() {
        let (home, db) = setup("schedule-title", 1);
        db.execute_batch(
            "INSERT INTO inbox (id, type, time, data, links, outcome)
               VALUES ('fired', 'priory.task.requested', '2026-12-25T01:00:00Z',
                 '{\"scheduled\":\"2026-12-25T01:00:00Z\",\"due\":\"2026-12-25T02:00:00\"}', '[]', 'ok');
             UPDATE tasks SET key = 'schedule:mutation-cleanup@2026-12-25T01:00:00Z',
               trigger = 'mutation-cleanup', source = 'fired';
             INSERT INTO asks (task, step, kind, question, options)
               VALUES (1, 'code', 'agent', 'which way?', '[]');",
        )
        .unwrap();
        let ask: i64 = db
            .query_row("SELECT id FROM push_queue WHERE kind = 'ask'", [], |row| {
                row.get(0)
            })
            .unwrap();
        let tasks = crate::listing::tasks(&db, None, None, &[], false).unwrap();

        assert_eq!(tasks["tasks"][0]["title"], "Mutation cleanup, 25 Dec 02:00");
        assert_eq!(
            read(&db, 1)["title"],
            "Mutation cleanup, 25 Dec 02:00 blocked"
        );
        let now = priory_runtime::clock::wall();
        let alarm = crate::listing::alarm(&db, "blocked", &serde_json::json!(1), now).unwrap();
        assert_eq!(
            alarm,
            Some(("Mutation cleanup, 25 Dec 02:00 blocked".to_owned(), Some(1)))
        );
        assert_eq!(
            read(&db, ask)["title"],
            "Mutation cleanup, 25 Dec 02:00 asks at code"
        );
        priory_runtime::runtime::remove_sealed(&home);
    }

    #[test]
    fn a_failed_delivery_notifies_as_a_stopped_task_until_it_is_tried_again() {
        let (home, db) = setup("delivery", 0);
        db.execute_batch(
            "INSERT INTO asks (id, kind, question, options, name, session, answer, answered)
               VALUES (7, 'outside', 'Go on?', '[]', 'notify.go', 'sess', 'yes', '2026-11-17T10:00:00Z');
             INSERT INTO deliveries (id, ask, revision, session, answer, state, tries, ended)
               VALUES (3, 7, 1, 'sess', 'yes', 'failed', 2, '2026-11-17T10:03:00Z');
             INSERT INTO push_queue (kind, item, state) VALUES ('alarm', 3, 'delivery');",
        )
        .unwrap();

        assert_eq!(Kind::queued("alarm", Some("delivery")), Some(Kind::Stopped));
        let sent = read(&db, 1);
        assert_eq!(
            (&sent["title"], &sent["url"]),
            (
                &serde_json::json!("an answer did not reach its session"),
                &serde_json::json!("/asks/notify.go")
            )
        );
        db.execute("UPDATE deliveries SET state = 'queued' WHERE id = 3", [])
            .unwrap();
        assert_eq!(notice(&db, 1).unwrap(), None);
        priory_runtime::runtime::remove_sealed(&home);
    }
}
