//! `priory report intake`: per trigger, the events matched and the requests a `pre` script dropped,
//! changed or failed on, each beside its share, over a seeded state file.

#[allow(dead_code)]
mod harness;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

const NOW: &str = "2026-11-17T11:00:00Z";
const RECENT: &str = "2026-11-16T10:00:00Z";
const REQUESTED: &str = "factory.task.requested";
const DROPPED: &str = "factory.intake.dropped";

struct Setup {
    dir: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("report-intake")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let setup = Setup { dir };
        succeeded(&setup.priory(&["tasks"]));
        setup
    }

    fn priory(&self, args: &[&str]) -> Output {
        harness::priory()
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("TZ", "UTC")
            .env("PRIORY_NOW", NOW)
            .args(args)
            .output()
            .unwrap()
    }

    /// Logs one message of `kind` with `data` at `time`, as the daemon stores what it reads.
    fn logged(&self, kind: &str, time: &str, data: Value) {
        rusqlite::Connection::open(self.dir.join("priory.db"))
            .unwrap()
            .execute(
                "INSERT INTO inbox (id, type, time, data, links, outcome)
                 VALUES (lower(hex(randomblob(16))), ?1, ?2, ?3, '[]', 'noted')",
                rusqlite::params![kind, time, data.to_string()],
            )
            .unwrap();
    }

    fn report(&self, args: &[&str]) -> String {
        let output = self.priory(&[&["report", "intake"][..], args].concat());
        succeeded(&output);
        String::from_utf8(output.stdout).unwrap()
    }
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The five decisions a `pre` script can leave for `trigger`, as `pre.rs` writes them.
fn every_decision(setup: &Setup, trigger: &str) {
    let script = "scripts/pre";
    setup.logged(
        REQUESTED,
        RECENT,
        json!({ "trigger": trigger, "key": "github:owner/repo#1", "pre": { "script": script } }),
    );
    setup.logged(
        REQUESTED,
        RECENT,
        json!({ "trigger": trigger, "key": "github:owner/repo#2",
                "pre": { "script": script, "changed": ["band"], "band": { "from": "today", "to": "blocker" },
                         "seconds": 0.1 } }),
    );
    setup.logged(
        DROPPED,
        RECENT,
        json!({ "trigger": trigger, "key": "github:owner/repo#3", "script": script, "exit": 1,
                "reason": "not ours" }),
    );
    setup.logged(
        REQUESTED,
        RECENT,
        json!({ "trigger": trigger, "key": "github:owner/repo#4",
                "pre": { "script": script, "seconds": 0.1, "failed": "exit 2" } }),
    );
    setup.logged(
        DROPPED,
        RECENT,
        json!({ "trigger": trigger, "key": "github:owner/repo#5", "script": script, "exit": 2,
                "failed": "exit 2" }),
    );
}

#[test]
fn each_trigger_shows_its_dropped_changed_and_failed_counts_beside_their_shares() {
    let setup = Setup::new("shares");
    every_decision(&setup, "sentry-api");
    setup.logged(
        REQUESTED,
        RECENT,
        json!({ "trigger": "agent-label", "key": "github:owner/repo#9" }),
    );

    let text = setup.report(&[]);
    let json: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();

    assert_eq!(
        text,
        "trigger\tmatched\tdropped\tshare\tchanged\tshare\tfailed\tshare\n\
         agent-label\t1\t0\t0%\t0\t0%\t0\t0%\n\
         sentry-api\t5\t2\t40%\t1\t20%\t2\t40%\n"
    );
    assert_eq!(json["since"], "2026-11-10T11:00:00.000Z", "{json}");
    assert_eq!(
        json["rows"],
        json!([
            { "trigger": "agent-label", "matched": 1, "dropped": 0, "dropped_share": 0.0,
              "changed": 0, "changed_share": 0.0, "failed": 0, "failed_share": 0.0 },
            { "trigger": "sentry-api", "matched": 5, "dropped": 2, "dropped_share": 0.4,
              "changed": 1, "changed_share": 0.2, "failed": 2, "failed_share": 0.4 },
        ])
    );
}

#[test]
fn a_request_before_the_window_is_not_counted() {
    let setup = Setup::new("window");
    let trigger = json!({ "trigger": "agent-label", "key": "github:owner/repo#1" });
    setup.logged(REQUESTED, "2026-11-01T10:00:00Z", trigger.clone());
    setup.logged(REQUESTED, RECENT, trigger.clone());
    setup.logged(REQUESTED, "2026-11-17T10:30:00Z", trigger);

    let week: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();
    let hour: Value =
        serde_json::from_str(&setup.report(&["--since", "1 hour", "--json"])).unwrap();

    assert_eq!(week["rows"][0]["matched"], 2, "{week}");
    assert_eq!(hour["rows"][0]["matched"], 1, "{hour}");
}

#[test]
fn an_empty_state_prints_the_header_and_no_rows() {
    let setup = Setup::new("empty");
    setup.logged(
        "github.issues.labeled",
        RECENT,
        json!({ "number": 1, "title": "Not a request" }),
    );

    let text = setup.report(&[]);
    let json: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();

    assert_eq!(
        text,
        "trigger\tmatched\tdropped\tshare\tchanged\tshare\tfailed\tshare\n"
    );
    assert_eq!(json["rows"], json!([]), "{json}");
}

#[test]
fn an_unknown_flag_or_a_missing_window_prints_the_usage() {
    let setup = Setup::new("usage");

    for args in [&["--by", "lane"][..], &["--since"][..]] {
        let output = setup.priory(&[&["report", "intake"][..], args].concat());
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
    }
}

#[test]
fn a_window_that_is_neither_an_instant_nor_a_duration_is_refused() {
    let setup = Setup::new("refused");

    let output = setup.priory(&["report", "intake", "--since", "yesterday"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--since \"yesterday\""),
        "{output:?}"
    );
}
