//! Which daemon sends the notifications: a view-only daemon, a diocese or the runner itself.

use rusqlite::Connection;

/// Whether this view-only daemon tells the runners it sends ask notifications: it has its key,
/// serves the web view and has a browser to send them to.
pub(crate) fn announced(
    db: &Connection,
    keys: &Result<(), String>,
    serving: bool,
) -> rusqlite::Result<bool> {
    if keys.is_err() || !serving {
        return Ok(false);
    }
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM push_subscriptions)",
        [],
        |row| row.get(0),
    )
}

/// Whether a diocese heard within `GAP` sends ask notifications, so this runner sends none.
pub(super) fn diocese_pushes(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        // The newest heartbeat said so, and came within `GAP`.
        "SELECT EXISTS (SELECT 1 FROM diocese JOIN diocese_pushes USING (last)
           WHERE last > unixepoch() - ?1)",
        [crate::runners::GAP.as_secs()],
        |row| row.get(0),
    )
}

/// Whether a diocese heard within `GAP` sends the notifications of notes, so this runner sends none
/// for its own. An older diocese says it pushes asks but drops notes, so it does not count.
pub(crate) fn diocese_pushes_notes(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM diocese JOIN diocese_notes USING (last)
           WHERE last > unixepoch() - ?1)",
        [crate::runners::GAP.as_secs()],
        |row| row.get(0),
    )
}

/// Whether a diocese heard within `GAP` sends the notifications of jams, so this runner sends none
/// for its own. An older diocese drops jams, so it does not count.
pub(crate) fn diocese_pushes_jams(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM diocese JOIN diocese_jams USING (last)
           WHERE last > unixepoch() - ?1)",
        [crate::runners::GAP.as_secs()],
        |row| row.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::push::notices::notice;
    use crate::push::testing::{queued, setup};
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn a_runner_sends_no_push_of_its_own_jam_while_a_diocese_says_it_sends_them() {
        for (jams, sends) in [(false, true), (true, false)] {
            let db = crate::state::memory();
            db.execute_batch(
                "INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('e', 'k', 'a');
                 INSERT INTO tasks (id, key, workflow, step, state, band, trigger, source)
                   VALUES (3, 'cli:head', 'build', 'code', 'queued', 'today', 'cli', 'a');
                 INSERT INTO jams (task, resource, missing, line, since)
                   VALUES (3, 'memory', '6.0 GB', 'task 3 waits for memory',
                     strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-40 minutes'));
                 INSERT INTO diocese (id, last, back) VALUES (1, unixepoch() - 60, 0);
                 INSERT INTO diocese_pushes (id, last) VALUES (1, unixepoch() - 60);",
            )
            .unwrap();
            if jams {
                db.execute(
                    "INSERT INTO diocese_jams (id, last) VALUES (1, unixepoch() - 60)",
                    [],
                )
                .unwrap();
            }
            crate::jam::alarm(
                &db,
                None,
                std::time::Duration::from_secs(60),
                priory_runtime::clock::wall(),
            )
            .unwrap();
            let row: i64 = db
                .query_row("SELECT row FROM jams", [], |row| row.get(0))
                .unwrap();

            let sent = notice(&db, row).unwrap();

            assert_eq!(sent.is_some(), sends, "the diocese sends jams: {jams}");
        }
    }

    /// A machine of a factory of runners `a` and `b` that reads `b`'s posts: the view-only machine
    /// `v`, or runner `a` itself. Also runner `b`'s state.
    struct View {
        dir: PathBuf,
        factory: priory_factory::factory::Factory,
        view: Connection,
        viewing: bool,
        b: Connection,
    }

    impl View {
        fn new() -> View {
            View::reading(true)
        }

        fn reading(viewing: bool) -> View {
            let dir =
                std::env::temp_dir().join(format!("priory-push-view-{}", uuid::Uuid::new_v4()));
            for (path, text) in [
                ("factory.toml", "name = \"view\"\n"),
                ("runners/a.toml", "platform = { os = \"linux\" }\n"),
                ("runners/b.toml", "platform = { os = \"linux\" }\n"),
            ] {
                let file = dir.join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            let factory = priory_factory::factory::load(&dir).0;
            let view = crate::state::memory();
            let me = if viewing { "v" } else { "a" };
            crate::runners::name(&view, Some(me), viewing).unwrap();
            view.execute(
                "INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('e', '', '')",
                [],
            )
            .unwrap();
            let b = crate::state::memory();
            b.execute(
                "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
                 VALUES ('cli:b', 'build', 'code', 'running', 'now', 'cli', 0, 'cli', 'b', '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
            b.execute(
                "INSERT INTO asks (task, step, kind, question, options, title)
                 VALUES (1, 'code', 'agent', 'which way?', '[]', 'which way?')",
                [],
            )
            .unwrap();
            View {
                dir,
                factory,
                view,
                viewing,
                b,
            }
        }

        /// Runner `b` posts ask 1 at `version`, and this machine reads the post from the log.
        fn post(&mut self, version: i64) {
            let listed = crate::listing::ask(&self.b, 1).unwrap().unwrap();
            let data = serde_json::json!({
                "runner": "b", "ask": 1, "version": version, "kind": "agent", "listed": listed,
            });
            let message = herdr_bus::Message::new(priory_intake::intake::ASK_POSTED, data);
            let trace = crate::trace::Trace {
                factory: &self.factory,
                revision: None,
                machine: None,
                runner: (!self.viewing).then(|| "a".to_owned()),
                usage: |_, _| None,
            };
            if self.viewing {
                crate::runners::view(&mut self.view, None, &message, "v", &trace).unwrap();
            } else {
                crate::state::handle(&mut self.view, &message, &trace, None).unwrap();
            }
        }

        /// The notification each queued row would send now.
        fn notices(&self) -> Vec<Option<serde_json::Value>> {
            queued(&self.view)
                .into_iter()
                .map(|row| {
                    notice(&self.view, row)
                        .unwrap()
                        .map(|text| serde_json::from_str(&text).unwrap())
                })
                .collect()
        }
    }

    impl Drop for View {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_view_notifies_for_another_runners_ask_with_a_link_to_its_own_page() {
        let mut view = View::new();
        view.post(1);
        let notices = view.notices();
        assert_eq!(notices.len(), 1);
        let notice = notices[0].as_ref().unwrap();
        assert_eq!(notice["title"], "which way?");
        assert_eq!(notice["url"], "/asks/b:1");
    }

    #[test]
    fn a_runner_mirrors_another_runners_ask_and_notifies_for_none() {
        let mut runner = View::reading(false);
        runner.post(1);
        let mirrored: i64 = runner
            .view
            .query_row("SELECT count(*) FROM remote_asks", [], |row| row.get(0))
            .unwrap();
        assert_eq!((mirrored, queued(&runner.view)), (1, vec![]));
    }

    #[test]
    fn a_view_announces_its_notifications_only_with_its_key_its_server_and_a_browser() {
        let db = crate::state::memory();
        let ok = Ok(());
        let off = Err("push: Permission denied".to_owned());
        assert!(!announced(&db, &ok, true).unwrap());
        db.execute(
            "INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('e', '', '')",
            [],
        )
        .unwrap();
        assert!(announced(&db, &ok, true).unwrap());
        assert!(!announced(&db, &ok, false).unwrap());
        assert!(!announced(&db, &off, true).unwrap());
    }

    #[test]
    fn a_view_notifies_once_per_revision_of_a_mirrored_ask() {
        let mut view = View::new();
        view.post(1);
        // A refused answer bumps the version and keeps the revision.
        view.post(2);
        assert_eq!(queued(&view.view).len(), 1);

        view.b
            .execute("UPDATE asks SET revision = revision + 1", [])
            .unwrap();
        view.post(3);
        let notices = view.notices();
        assert_eq!(notices.len(), 2);
        // The first revision's row sends nothing once the ask was asked again.
        assert!(notices[0].is_none());
        assert_eq!(notices[1].as_ref().unwrap()["url"], "/asks/b:1");
    }

    #[test]
    fn a_view_sends_nothing_for_a_mirrored_ask_its_runner_snoozed() {
        let mut view = View::new();
        view.post(1);
        view.b
            .execute(
                "INSERT INTO snoozes (kind, item, task, snoozed, until)
                 VALUES ('ask', 1, 1, '2026-01-01T00:00:00Z', '2999-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        view.post(2);
        assert_eq!(view.notices(), [None]);
    }

    #[test]
    fn a_runner_leaves_asks_to_a_diocese_that_sends_them_and_keeps_its_alarms() {
        let (home, db) = setup("diocese", 1);
        db.execute(
            "INSERT INTO asks (task, step, kind, question, options) VALUES (1, 'code', 'agent', 'which way?', '[]')",
            [],
        )
        .unwrap();
        // The diocese's heartbeat `ago` seconds back, and whether it said it sends asks.
        let beat = |pushes: bool, ago: i64| {
            db.execute(
                "INSERT INTO diocese (id, last, back) VALUES (1, unixepoch() - ?1, 0)
                 ON CONFLICT (id) DO UPDATE SET last = excluded.last",
                [ago],
            )
            .unwrap();
            if pushes {
                db.execute(
                    "INSERT INTO diocese_pushes (id, last) VALUES (1, unixepoch() - ?1)
                     ON CONFLICT (id) DO UPDATE SET last = excluded.last",
                    [ago],
                )
                .unwrap();
            }
        };
        let sent = || {
            queued(&db)
                .into_iter()
                .map(|row| notice(&db, row).unwrap().is_some())
                .collect::<Vec<_>>()
        };

        // Row 1 is the blocked alarm, row 2 the ask.
        beat(true, 60);
        assert_eq!(sent(), [true, false]);
        beat(false, 30);
        assert_eq!(sent(), [true, true]);
        beat(true, crate::runners::GAP.as_secs() + 60);
        assert_eq!(sent(), [true, true]);
        priory_runtime::runtime::remove_sealed(&home);
    }
}
