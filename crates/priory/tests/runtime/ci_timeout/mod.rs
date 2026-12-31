//! A done gate whose checks stay pending past the factory's `ci_timeout` asks a person
//! (docs/daemon/waits.md#checks-that-stay-pending).

use super::*;

mod clock;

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
        "The checks of github:owner/repo#7 at abc0000 have been pending at this commit for 2h. \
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

/// A task gated on pull request 7 at abc0000, whose check `test` was cancelled during the turn
/// that set the gate, with `error` the line GitHub wrote on it. Returns once the gate is past
/// `ci_timeout` and its ask is open.
fn cancelled_in_the_gated_turn(name: &str, error: Option<&str>) -> Setup {
    let mut setup = Setup::new(name);
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.hold("hold-call");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2);
    // A cancel before the result fires no gate: the agent may have rerun it already.
    let mut lint = check(1, 1);
    lint.data["cancelled"] = json!(1);
    let mut test = check(2, 1);
    test.data["name"] = json!("test");
    test.data["conclusion"] = json!("cancelled");
    test.data["cancelled"] = json!(1);
    if let Some(error) = error {
        test.data["error"] = json!(error);
    }
    setup.publish(&test);
    setup.publish(&lint);
    setup.until("inbox", |rows| rows.len() == 4);
    setup.release("hold-call");
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.gone("priory-1");
    stays_asleep_after(&setup, 2);
    setup.age_gate(2, "-2 hours");
    setup.until("asks", |rows| rows.len() == 1);
    setup
}

#[test]
fn ci_timeout_a_gate_held_only_by_cancelled_checks_asks_for_a_rerun() {
    let setup =
        cancelled_in_the_gated_turn("ci-timeout-cancelled", Some("The operation was canceled."));
    assert_eq!(
        open_asks(&setup)[0]["question"],
        "The checks of github:owner/repo#7 at abc0000 have been pending at this commit for 2h. \
         test was cancelled, and no run replaced it: it needs a rerun, not a fix. What should the worker do?"
    );
}

#[test]
fn ci_timeout_a_cancel_github_gave_no_reason_for_may_have_run_out_of_time() {
    let setup = cancelled_in_the_gated_turn("ci-timeout-unexplained", None);
    assert_eq!(
        open_asks(&setup)[0]["question"],
        "The checks of github:owner/repo#7 at abc0000 have been pending at this commit for 2h. \
         test was cancelled, and no run replaced it: GitHub did not say why, so it may have run out of \
         time. What should the worker do?"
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
    setup.edit("DELETE FROM gate_clocks WHERE wait = 2");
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

#[test]
fn ci_timeout_stop_starts_no_run_and_asks_nothing_until_a_new_head() {
    let setup = gated("ci-timeout-stop");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&check(1, 1));
    stays_asleep_after(&setup, 2);
    setup.age_gate(2, "-2 hours");
    setup.until("asks", |rows| rows.len() == 1);

    let answered = setup.priory(&["answer", "1", "stop", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.age_gate(2, "-3 hours");
    setup.publish(&check(2, 1));
    stays_asleep_after(&setup, 2);
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));

    let mut moved = check(3, 1);
    moved.data["head_sha"] = json!(DEF);
    setup.publish(&moved);
    setup.until("runs", |rows| rows.len() == 3);
}

impl Setup {
    /// The intake on host `a` publishes a poll of `sources` and GitHub `repos` from `ago` back, as
    /// on a shared log.
    fn polled(
        &self,
        ago: jiff::SignedDuration,
        sources: serde_json::Value,
        repos: serde_json::Value,
    ) {
        let at = (jiff::Timestamp::now() - ago).strftime("%Y-%m-%dT%H:%M:%SZ");
        let polled = Message::new(
            "factory.intake.polled",
            json!({ "host": "a", "sources": sources, "repos": repos }),
        )
        .subject("intake")
        .time(at.to_string().parse().unwrap());
        self.publish(&polled);
    }

    /// `priory desk --json` once `ready` holds for it.
    fn desk_when(&self, ready: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let shown = self.priory(&["desk", "--json"]);
            let desk: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
            if ready(&desk) {
                return desk;
            }
            assert!(Instant::now() < deadline, "{desk:#}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Fails `source` from 3 hours back, long enough for its `intake` report, with the GitHub
    /// `repos`, then times out gate 2, which waited from 2 hours back.
    fn timed_out_while_failing(&self, source: &str, repos: serde_json::Value) {
        self.publish(&check(1, 1));
        stays_asleep_after(self, 2);
        for ago in [3, 1] {
            self.polled(
                jiff::SignedDuration::from_hours(ago),
                json!({ source: "HTTP 502" }),
                repos.clone(),
            );
        }
        self.desk_when(|desk| item(desk, "report").is_some());
        self.age_gate(2, "-2 hours");
        self.until("asks", |rows| rows.len() == 1);
    }
}

/// The desk item of `kind`, if one is listed.
fn item<'a>(desk: &'a serde_json::Value, kind: &str) -> Option<&'a serde_json::Value> {
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == kind)
}

#[test]
fn ci_timeout_a_gate_timed_out_while_github_fails_folds_under_its_report_until_it_polls() {
    let setup = gated("ci-timeout-folds");
    setup.timed_out_while_failing("github", json!({ "owner/repo": "HTTP 502" }));

    let desk = setup.desk_when(|_| true);
    assert_eq!(item(&desk, "ask"), None, "{desk:#}");
    let report = item(&desk, "report").unwrap();
    let folded: Vec<_> = report["folded"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ask| &ask["id"])
        .collect();
    assert_eq!(folded, ["ci-timeout-1-2"]);
    assert_eq!(
        report["what"],
        "intake: github on a: HTTP 502; it folds 1 timed-out wait; see it with `priory asks`"
    );
    assert_eq!(desk["next"]["kind"], "report");

    setup.polled(
        jiff::SignedDuration::ZERO,
        json!({ "github": null }),
        json!({ "owner/repo": null }),
    );

    let desk = setup.desk_when(|desk| item(desk, "report").is_none());
    let ask = item(&desk, "ask").unwrap();
    assert_eq!(
        [&ask["id"], &ask["priority"]],
        ["ci-timeout-1-2", "warning"]
    );
    assert_eq!(desk["next"]["id"], "ci-timeout-1-2");
}

#[test]
fn ci_timeout_a_failing_linear_source_folds_no_github_timeout() {
    let setup = gated("ci-timeout-linear");
    setup.timed_out_while_failing("linear", json!({ "owner/repo": null }));

    let desk = setup.desk_when(|_| true);
    assert_eq!(item(&desk, "ask").unwrap()["id"], "ci-timeout-1-2");
    assert_eq!(item(&desk, "report").unwrap()["folded"], json!([]));
}

#[test]
fn ci_timeout_another_repo_failing_to_poll_folds_no_timeout_of_this_one() {
    let setup = gated("ci-timeout-other-repo");
    setup.timed_out_while_failing(
        "github",
        json!({ "owner/repo": null, "owner/other": "HTTP 404" }),
    );

    let desk = setup.desk_when(|_| true);
    assert_eq!(item(&desk, "ask").unwrap()["id"], "ci-timeout-1-2");
    assert_eq!(item(&desk, "report").unwrap()["folded"], json!([]));
}
