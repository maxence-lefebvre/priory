use super::*;

impl Setup {
    /// The argument lists the fake `notify-send` received, oldest first.
    fn notices(&self) -> Vec<Value> {
        fs::read_to_string(self.dir.join("fake/notify.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// Waits until the fake `notify-send` ran `count` times, then a while for any extra call.
    fn until_notices(&self, count: usize) -> Vec<Value> {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.notices().len() < count {
            assert!(
                Instant::now() < deadline,
                "{:?}\n{}",
                self.notices(),
                fs::read_to_string(self.dir.join("server.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(1500));
        self.notices()
    }
}

#[test]
fn desktop_notifications_run_notify_send_once_per_new_top_item_with_its_title_only() {
    let mut setup = Setup::new("notify", &format!("{SERVE}\n[notify]\ndesktop = true\n"));
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    setup.start(&["daemon", &setup.factory()]);
    assert_eq!(
        setup.until_notices(1),
        [json!(["--", "task cli:docs-1 asks at implement"])]
    );

    let db = setup.db();
    db.execute_batch(
        "BEGIN;
         UPDATE tasks SET state = 'blocked', reason = 'tests fail' WHERE id = 2;
         INSERT INTO snoozes (kind, item, task, snoozed, until)
           VALUES ('task', 2, 2, '2026-11-17T11:00:00Z', '2999-01-01T00:00:00Z');
         COMMIT;",
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    db.execute(
        "INSERT INTO asks (task, step, kind, question, options, title, text, command)
         VALUES (1, 'implement', 'agent', 'Deploy?', '[\"deploy\",\"wait\"]', 'Deploy the docs?',
           'the brief: private plan', '{\"argv\":[\"make\",\"deploy\"],\"runs\":[\"deploy\"]}')",
        [],
    )
    .unwrap();

    assert_eq!(
        setup.until_notices(2),
        [
            json!(["--", "task cli:docs-1 asks at implement"]),
            json!(["--", "Deploy the docs?"])
        ]
    );
}

#[test]
fn a_restarted_daemon_does_not_notify_the_item_it_already_told() {
    let mut setup = Setup::new(
        "notify-restart",
        &format!("{SERVE}\n[notify]\ndesktop = true\n"),
    );
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    setup.start(&["daemon", &setup.factory()]);
    setup.until_notices(1);
    let mut server = setup.server.take().unwrap();
    server.kill().unwrap();
    server.wait().unwrap();

    setup.start(&["daemon", &setup.factory()]);
    std::thread::sleep(Duration::from_millis(2500));

    assert_eq!(setup.notices().len(), 1, "{:?}", setup.notices());
}

#[test]
fn an_ask_asked_again_and_a_task_blocked_again_notify_again() {
    let mut setup = Setup::new(
        "notify-again",
        &format!("{SERVE}\n[notify]\ndesktop = true\n"),
    );
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    setup.start(&["daemon", &setup.factory()]);
    setup.until_notices(1);

    let db = setup.db();
    db.execute("UPDATE asks SET revision = revision + 1 WHERE task = 1", [])
        .unwrap();
    assert_eq!(setup.until_notices(2).len(), 2);

    db.execute(
        "UPDATE tasks SET state = 'blocked', reason = 'tests fail',
           changed = '2026-11-17T11:00:00Z' WHERE id = 2",
        [],
    )
    .unwrap();
    assert_eq!(setup.until_notices(3).len(), 3);
    db.execute_batch(
        "UPDATE tasks SET state = 'running' WHERE id = 2;
         UPDATE tasks SET state = 'blocked', changed = '2026-11-17T12:00:00Z' WHERE id = 2;",
    )
    .unwrap();
    assert_eq!(setup.until_notices(4).len(), 4, "{:?}", setup.notices());
}

#[test]
fn without_notify_desktop_the_daemon_runs_no_notify_send() {
    let mut setup = Setup::new("notify-off", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    setup.start(&["daemon", &setup.factory()]);

    std::thread::sleep(Duration::from_millis(2500));

    assert_eq!(setup.notices(), Vec::<Value>::new());
}

#[test]
fn a_failed_delivery_ranks_before_an_ask_and_notifies_as_an_alarm() {
    let mut setup = Setup::new(
        "notify-delivery",
        &format!("{SERVE}\n[notify]\ndesktop = true\n"),
    );
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    setup.start(&["daemon", &setup.factory()]);
    setup.until_notices(1);

    setup
        .db()
        .execute_batch(
            "INSERT INTO asks (id, kind, question, options, name, session, answer, answered)
               VALUES (900, 'outside', 'Go on?', '[\"yes\"]', 'outside-900', 'sess', 'yes',
                 '2026-11-17T10:03:00Z');
             INSERT INTO deliveries (ask, revision, session, answer, state, tries, ended)
               VALUES (900, 1, 'sess', 'yes', 'failed', 2, '2026-11-17T10:03:00Z');",
        )
        .unwrap();

    assert_eq!(
        setup.until_notices(2)[1],
        json!(["--", "an answer did not reach its session"])
    );
}
