//! A done gate whose checks stay pending past the factory's `ci_timeout` asks a person
//! (docs/daemon/waits.md#checks-that-stay-pending).

use super::*;

impl Setup {
    /// Stores gate `wait` as if the daemon stored it `ago`, such as `-2 hours`.
    fn age_gate(&self, wait: i64, ago: &str) {
        self.edit(&format!(
            "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '{ago}') WHERE id = {wait}"
        ));
    }
}

#[test]
fn ci_timeout_a_gate_pending_past_the_timeout_asks_a_person() {
    let setup = gated("ci-timeout-asks");
    setup.publish(&check(1, 1));
    stays_asleep_after(&setup, 2);

    setup.age_gate(2, "-2 hours");

    setup.until("asks", |rows| rows.len() == 1);
    let asks = open_asks(&setup);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["id"], "ci-timeout-1-2");
    assert_eq!(
        asks[0]["title"],
        "ci-timeout: github:owner/repo#7 at abc0000"
    );
    assert_eq!(
        asks[0]["question"],
        "The checks of github:owner/repo#7 at abc0000 are still pending after 1h. \
         What should the worker do?"
    );
    assert_eq!(asks[0]["options"], json!(["try again", "stop"]));
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(setup.rows("runs").len(), 2, "the timeout starts no run");
    let gates: Vec<_> = withdrawn_reasons(&setup, "waits")
        .into_iter()
        .filter(|reason| !reason.is_null())
        .collect();
    assert_eq!(gates, ["asked"]);
    let stops: Vec<serde_json::Value> = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.loop.stopped")
        .map(|record| record["data"].clone())
        .collect();
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert_eq!(
        [&stops[0]["reason"], &stops[0]["ask"], &stops[0]["waited_s"]],
        [&json!("ci-timeout"), &json!("ci-timeout-1-2"), &json!(3600)]
    );
}

#[test]
fn ci_timeout_a_gate_younger_than_the_timeout_sleeps_on() {
    let setup = gated("ci-timeout-young");
    setup.publish(&check(1, 1));

    setup.age_gate(2, "-50 minutes");

    stays_asleep_after(&setup, 2);
    assert!(open_asks(&setup).is_empty());
}

#[test]
fn ci_timeout_a_green_gate_waiting_for_the_merge_sleeps_on() {
    let mut setup = Setup::with_workflow("ci-timeout-green", AFTER_MERGE);
    setup.calls(&[wait(on_pull_7("review")), passed_at(ABC)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.publish(&check(1, 0));
    stays_asleep_after(&setup, 2);

    setup.age_gate(2, "-2 hours");

    stays_asleep_after(&setup, 2);
    assert!(open_asks(&setup).is_empty());
}

#[test]
fn ci_timeout_an_upgraded_green_gate_waiting_for_the_merge_sleeps_on() {
    let mut setup = Setup::with_workflow("ci-timeout-upgraded", AFTER_MERGE);
    setup.calls(&[wait(on_pull_7("review")), passed_at(ABC)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.publish(&check(1, 0));
    stays_asleep_after(&setup, 2);

    // A daemon before `ci_timeout` judged the green checks without storing `green`.
    setup.edit("UPDATE waits SET green = NULL WHERE id = 2");
    setup.age_gate(2, "-2 hours");

    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let green = || -> Option<bool> {
        db.query_row("SELECT green FROM waits WHERE id = 2", [], |row| row.get(0))
            .unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while green().is_none() && open_asks(&setup).is_empty() {
        assert!(Instant::now() < deadline, "the gate was never judged again");
        std::thread::sleep(Duration::from_millis(50));
    }
    stays_asleep_after(&setup, 2);
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));
    assert_eq!(green(), Some(true));
    let reasons = withdrawn_reasons(&setup, "waits");
    assert!(reasons.iter().all(|reason| reason.is_null()), "{reasons:?}");
}

#[test]
fn ci_timeout_try_again_gives_the_worker_a_fresh_gate() {
    let setup = gated("ci-timeout-again");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&check(1, 1));
    stays_asleep_after(&setup, 2);
    setup.age_gate(2, "-2 hours");
    setup.until("asks", |rows| rows.len() == 1);

    let answered = setup.priory(&["answer", "1", "try again", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");

    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    assert!(open_asks(&setup).is_empty());
    let reasons = withdrawn_reasons(&setup, "waits");
    assert_eq!(reasons.len(), 3, "the fix stores a gate of its own");
    assert_eq!(
        reasons.iter().filter(|reason| reason.is_null()).count(),
        2,
        "{reasons:?}"
    );
    stays_asleep_after(&setup, 3);
    assert!(
        open_asks(&setup).is_empty(),
        "the fresh gate starts its own wait"
    );
}
