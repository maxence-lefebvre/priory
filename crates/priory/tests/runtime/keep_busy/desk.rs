//! The desk's verbs and line: `priory pools skip`, `off` and `on`, the `keep_busy` line's reasons,
//! and the report a reload posts for a bad `keep-busy.toml`.

use super::walk::{enter_both, two_pools};
use super::*;

impl Setup {
    /// `priory desk --json`'s `keep_busy` field, once `done` holds of it.
    pub(super) fn until_keep_busy(
        &self,
        done: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let output = self.priory(&["desk", "--json"]);
            assert!(output.status.success(), "{output:?}");
            let desk: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            if done(&desk["keep_busy"]) {
                return desk["keep_busy"].clone();
            }
            assert!(Instant::now() < deadline, "{desk}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// `priory pools VERB ARGS...`, which must succeed, and its output.
    fn pools_verb(&self, args: &[&str]) -> String {
        let output = self.priory(&[&["pools"], args].concat());
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// The reports from `keep-busy`, each line and whether a person or a reload marked it read.
    fn keep_busy_reports(&self) -> Vec<(String, bool)> {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        db.prepare(
            "SELECT json_extract(data, '$.line'), read IS NOT NULL FROM inbox
             WHERE type = 'priory.report' AND subject = 'keep-busy' ORDER BY seq",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }
}

#[test]
fn skip_keeps_an_item_out_until_unskip_puts_it_back() {
    let mut setup = Setup::pooled("pool-skip");
    setup.calls(&[result("passed")]);
    assert_eq!(
        setup.pools_verb(&["skip", "linear:ENG-5"]),
        "linear:ENG-5 skipped: `priory pools unskip linear:ENG-5` puts it back\n"
    );
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();

    let items = setup.until_items(|items| items.len() == 1);
    assert_eq!(
        items[0].1,
        "a person skipped it: `priory pools unskip linear:ENG-5` puts it back"
    );
    setup.keys_stay(&[]);

    assert_eq!(
        setup.pools_verb(&["unskip", "linear:ENG-5"]),
        "linear:ENG-5 unskipped: the picker may take it again once it is in a pool\n"
    );
    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
}

#[test]
fn a_skip_whose_time_has_passed_lets_the_item_be_picked() {
    let mut setup = Setup::pooled("pool-skip-until");
    setup.calls(&[result("passed")]);
    assert_eq!(
        setup.pools_verb(&["skip", "linear:ENG-5", "--until", "2000-01-01T00:00:00Z"]),
        "linear:ENG-5 skipped until 2000-01-01T00:00:00Z\n"
    );
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();

    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
}

#[test]
fn off_passes_the_pick_to_the_next_pool_and_on_restores_it() {
    let mut setup = two_pools("pool-off");
    let factory = setup.dir.join("factory");
    let factory = factory.to_str().unwrap();
    setup.calls(&[result("passed"), result("passed")]);
    assert_eq!(
        setup.pools_verb(&["off", "errors", factory]),
        "pool errors is off: the picker passes over its items\n"
    );
    enter_both(&setup);
    setup.start();

    setup.until_keys(|keys| keys == ["linear:ENG-2"]);
    let pools = setup.pools();
    assert_eq!(pools["pools"][0]["off"], true);
    assert_eq!(
        pools["pools"][0]["items"][0]["skipped"],
        "pool errors is off: `priory pools on errors` restarts it"
    );
    setup.keys_stay(&["linear:ENG-2"]);

    assert_eq!(
        setup.pools_verb(&["on", "errors", factory]),
        "pool errors is on: the picker walks it again\n"
    );
    setup.until_keys(|keys| keys == ["linear:ENG-2", "linear:ENG-1"]);
}

#[test]
fn off_of_a_pool_the_factory_lacks_fails() {
    let setup = Setup::pooled("pool-off-unknown");
    let factory = setup.dir.join("factory");

    let output = setup.priory(&["pools", "off", "nope", factory.to_str().unwrap()]);

    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory pools off: keep-busy.toml has no pool named nope\n"
    );
}

#[test]
fn off_and_on_of_a_pool_another_runner_picks_fail_and_change_nothing() {
    let setup = runner("pool-off-elsewhere", "a", None);
    pinned_pool(&setup, "b");
    let factory = setup.dir.join("factory");

    for verb in ["off", "on"] {
        let output = setup.priory(&["pools", verb, "backlog", factory.to_str().unwrap()]);

        assert!(!output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("priory pools {verb}: pool backlog is picked on runner b: run this there\n")
        );
    }
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let off: i64 = db
        .query_row("SELECT count(*) FROM pool_off", [], |row| row.get(0))
        .unwrap();
    assert_eq!(off, 0);
}

#[test]
fn off_and_on_of_a_shared_pool_switch_it_on_this_runner_only() {
    let mut a = runner("pool-off-shared", "a", None);
    let mut b = runner("pool-off-shared", "b", Some(&a));
    super::shared::shared_pool(&a);
    super::shared::shared_pool(&b);
    b.calls(&[result("passed")]);
    let factory = a.dir.join("factory");
    let factory = factory.to_str().unwrap();
    assert_eq!(
        a.pools_verb(&["off", "backlog", factory]),
        "pool backlog is off for runner a: the picker passes over its items, and the other runners \
         still pick them\n"
    );
    a.enter("ENG-5", &["zone:yellow"], json!({}));
    a.start();
    b.start();

    b.until_keys(|keys| keys == ["linear:ENG-5"]);
    a.keys_stay(&[]);
    assert_eq!(
        a.pools_verb(&["on", "backlog", factory]),
        "pool backlog is on for runner a: the picker walks it again\n"
    );
}

#[test]
fn an_off_pool_folds_its_items_under_its_line_and_on_returns_them() {
    let mut setup = two_pools("pool-desk-pause");
    let factory = setup.dir.join("factory");
    let factory = factory.to_str().unwrap();
    setup.pools_verb(&["off", "errors", factory]);
    assert!(setup.priory(&["pause"]).status.success());
    enter_both(&setup);
    setup.start();

    let line = setup.until_keep_busy(|line| line["items"] == 1);

    let idle = line["idle"].as_str().unwrap();
    assert_eq!(idle, "priory is paused", "{line}");
    assert_eq!(line["pools"], 1);
    assert_eq!(
        line["skipped_pools"],
        json!([{
            "name": "errors",
            "reason": "off: `priory pools on errors` restarts it",
            "folded": [{ "pool": "errors", "items": 1 }],
        }])
    );
    assert_eq!(line["waiting"], json!([{ "pool": "backlog", "items": 1 }]));
    let off =
        "keep busy: pool errors is off: `priory pools on errors` restarts it; 1 item waits in it";
    assert_eq!(
        line["lines"],
        json!([
            format!("keep busy: 1 item waits in 1 pool; idle: {idle}"),
            off
        ])
    );
    let printed = String::from_utf8(setup.priory(&["desk"]).stdout).unwrap();
    assert!(printed.contains(off), "{printed}");

    setup.pools_verb(&["on", "errors", factory]);
    let line = setup.until_keep_busy(|line| line["items"] == 2);
    assert_eq!(line["skipped_pools"], json!([]), "{line}");
    assert_eq!(
        line["waiting"],
        json!([{ "pool": "errors", "items": 1 }, { "pool": "backlog", "items": 1 }])
    );
    assert_eq!(
        line["lines"],
        json!(["keep busy: 2 items wait in 2 pools; idle: priory is paused"])
    );
}

#[test]
fn the_desk_line_names_a_review_limit_and_is_null_without_keep_busy() {
    let mut setup = Setup::pooled("pool-desk-review");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[queue]\nreview_limit = 1\n",
    )
    .unwrap();
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute_batch(
        "INSERT INTO pull_requests (task, resource, branch, base)
         VALUES (1, 'github:owner/repo#7', 'priory/1', 'main')",
    )
    .unwrap();
    setup.enter("ENG-5", &["zone:yellow"], json!({}));

    let line = setup.until_keep_busy(|line| line["items"] == 1 && !line["idle"].is_null());

    let idle = line["idle"].as_str().unwrap();
    assert!(idle.starts_with("review limit: lane "), "{line}");
    assert_eq!(
        line["lines"],
        json!([format!("keep busy: 1 item waits in 1 pool; idle: {idle}")])
    );

    fs::remove_file(setup.dir.join("factory/keep-busy.toml")).unwrap();
    fs::remove_file(setup.dir.join("factory/triggers/backlog.toml")).unwrap();
    until_record(&setup, "factory.config.reloaded");
    setup.until_keep_busy(serde_json::Value::is_null);
}

#[test]
fn the_desk_names_who_green_trusts_and_shows_any_setter_with_no_line() {
    let mut setup = zoned(
        "pool-desk-trust",
        "[zones.green]\nworkflow = \"ship\"\ntrust = \"any\"\n",
    );
    let keep_busy = setup.dir.join("factory/keep-busy.toml");
    let green = |zones: &str| fs::write(&keep_busy, format!("{KEEP_BUSY}\n{zones}")).unwrap();
    setup.start();

    let line = setup.until_keep_busy(|line| !line.is_null());
    assert_eq!(line["green"], "any", "{line}");
    assert_eq!(line["lines"], json!([]), "{line}");

    green("[zones.green]\nworkflow = \"ship\"\n");
    setup.until_keep_busy(serde_json::Value::is_null);
    assert!(setup.priory(&["pause"]).status.success());
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    let line = setup.until_keep_busy(|line| line["items"] == 1);
    assert_eq!(line["green"], "person", "{line}");

    green("");
    let line = setup.until_keep_busy(|line| line["items"] == 1 && line["green"].is_null());
    assert_eq!(
        line["lines"],
        json!(["keep busy: 1 item waits in 1 pool; idle: priory is paused"])
    );
}

#[test]
fn a_reload_with_a_bad_keep_busy_toml_posts_one_report_that_a_good_reload_marks_read() {
    let mut setup = Setup::pooled("pool-bad-reload");
    setup.enter("ENG-1", &["zone:red"], json!({}));
    setup.start();
    // The line shows once the daemon has walked the pools, so its watch holds the good files.
    let line = setup.until_keep_busy(|line| !line.is_null());
    assert_eq!(
        line["idle"],
        "every item is skipped: `priory pools` says why"
    );

    let path = setup.dir.join("factory/keep-busy.toml");
    write_atomic(&path, "depth = 0\n\n[[pools]]\nname = \"backlog\"\n");
    until_record(&setup, "factory.config.refused");
    // A second bad edit with the same problem posts no second report.
    write_atomic(&path, "depth = 0\n\n[[pools]]\nname = \"backlog\"\n\n");
    let deadline = Instant::now() + Duration::from_secs(20);
    while trace_records(&setup, "factory.config.refused").len() < 2 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(100));
    }

    let reports = setup.keep_busy_reports();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(
        reports[0].0.starts_with("kept the last good factory: "),
        "{reports:?}"
    );
    assert!(reports[0].0.contains("keep-busy.toml"), "{reports:?}");
    assert!(!reports[0].1);

    write_atomic(&path, &format!("{KEEP_BUSY}# fixed\n"));
    until_record(&setup, "factory.config.reloaded");
    // The daemon marks the report read in its own transaction, just after it records the reload.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !setup.keep_busy_reports()[0].1 {
        assert!(Instant::now() < deadline, "{:?}", setup.keep_busy_reports());
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// An `errors` pool trigger on GitHub, so its tracker fails apart from the backlog's Linear view.
const GITHUB_ERRORS_TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
key = "issue.number"
pool = "errors"
"#;

/// When the failing polls in these tests began.
const FAILING_SINCE: &str = "2026-12-05T06:00:00Z";

/// Records the intake's poll of `source` as failing since `FAILING_SINCE`, or as good with no
/// `error`. `reported` stands for a failure past `[intake] alarm_after`, whose report posted.
fn polled(setup: &Setup, source: &str, error: Option<&str>, reported: bool) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute(
        "INSERT INTO intake_sources (host, source, polled, error, failing_since, report)
         VALUES ('a', ?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?2,
           CASE WHEN ?2 IS NOT NULL THEN ?3 END, CASE WHEN ?4 THEN 1 END)
         ON CONFLICT (host, source) DO UPDATE SET polled = excluded.polled, error = excluded.error,
           failing_since = excluded.failing_since, report = excluded.report",
        rusqlite::params![source, error, FAILING_SINCE, reported],
    )
    .unwrap();
}

#[test]
fn a_pool_whose_tracker_fails_past_alarm_after_is_skipped_and_named_on_the_line() {
    let mut setup = two_pools("pool-desk-down");
    fs::write(
        setup.dir.join("factory/triggers/errors.toml"),
        GITHUB_ERRORS_TRIGGER,
    )
    .unwrap();
    setup.start();
    polled(&setup, "github", Some("HTTP 503"), true);
    // A failure inside `alarm_after` has no report yet and skips nothing.
    polled(&setup, "linear", Some("HTTP 502"), false);
    enter_both(&setup);

    setup.until_keys(|keys| keys == ["linear:ENG-2"]);
    setup.keys_stay(&["linear:ENG-2"]);

    let reason = format!(
        "down: the intake fails to poll github since {FAILING_SINCE}, so its items may be closed"
    );
    let line = setup.until_keep_busy(|line| line["skipped_pools"][0]["folded"] != json!([]));
    assert_eq!(
        line["skipped_pools"],
        json!([{
            "name": "errors",
            "reason": reason,
            "folded": [{ "pool": "errors", "items": 1 }],
        }])
    );
    assert_eq!(
        line["lines"],
        json!([format!(
            "keep busy: pool errors is {reason}; 1 item waits in it"
        )])
    );
    let pools = setup.pools();
    assert_eq!(pools["pools"][0]["down"], reason, "{pools}");
    assert_eq!(
        pools["pools"][1]["down"],
        serde_json::Value::Null,
        "{pools}"
    );
    assert_eq!(
        pools["pools"][0]["items"][0]["skipped"],
        format!("pool errors is {reason}"),
        "{pools}"
    );
    assert_eq!(pools["next"], serde_json::Value::Null, "{pools}");
}

#[test]
fn a_recovered_read_clears_the_reason_and_the_pool_is_picked_again() {
    let mut setup = Setup::pooled("pool-desk-recovered");
    setup.start();
    polled(&setup, "linear", Some("HTTP 503"), true);
    setup.enter("ENG-1", &["zone:yellow"], json!({}));

    let line = setup.until_keep_busy(|line| !line.is_null());
    assert_eq!(line["skipped_pools"][0]["name"], "backlog", "{line}");
    setup.keys_stay(&[]);
    let items = setup.until_items(|items| !items.is_empty());
    assert!(
        items[0].1.starts_with("pool backlog is down: "),
        "{items:?}"
    );

    polled(&setup, "linear", None, false);

    setup.until_keys(|keys| keys == ["linear:ENG-1"]);
    setup.until_keep_busy(serde_json::Value::is_null);
    let pools = setup.pools();
    assert_eq!(
        pools["pools"][0]["down"],
        serde_json::Value::Null,
        "{pools}"
    );
}

#[test]
fn a_down_pool_folds_its_items_and_a_good_poll_returns_them_while_another_pool_stays() {
    let mut setup = two_pools("pool-desk-down-back");
    fs::write(
        setup.dir.join("factory/triggers/errors.toml"),
        GITHUB_ERRORS_TRIGGER,
    )
    .unwrap();
    assert!(setup.priory(&["pause"]).status.success());
    setup.start();
    polled(&setup, "github", Some("HTTP 503"), true);
    enter_both(&setup);

    let reason = format!(
        "down: the intake fails to poll github since {FAILING_SINCE}, so its items may be closed"
    );
    let line = setup.until_keep_busy(|line| {
        line["items"] == 1 && line["skipped_pools"][0]["folded"] != json!([])
    });
    assert_eq!(
        line["skipped_pools"][0]["folded"],
        json!([{ "pool": "errors", "items": 1 }])
    );
    assert_eq!(line["waiting"], json!([{ "pool": "backlog", "items": 1 }]));
    assert_eq!(
        line["lines"],
        json!([
            "keep busy: 1 item waits in 1 pool; idle: priory is paused",
            format!("keep busy: pool errors is {reason}; 1 item waits in it"),
        ])
    );

    polled(&setup, "github", None, false);

    let line = setup.until_keep_busy(|line| line["items"] == 2);
    assert_eq!(line["skipped_pools"], json!([]), "{line}");
    assert_eq!(
        line["waiting"],
        json!([{ "pool": "errors", "items": 1 }, { "pool": "backlog", "items": 1 }])
    );
    assert_eq!(
        line["lines"],
        json!(["keep busy: 2 items wait in 2 pools; idle: priory is paused"])
    );
}
