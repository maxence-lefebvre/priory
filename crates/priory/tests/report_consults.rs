//! `priory report consults`: per investigator, the consults that ended, the share it could not
//! answer beside its counts, their mean time and their cost, over a seeded state file.

#[allow(dead_code)]
mod harness;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

const NOW: &str = "2026-11-17T11:00:00Z";

struct Setup {
    dir: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("report-consults")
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

    /// Adds a person's consult of `investigator`, asked at `asked` and ended `seconds` later as
    /// `outcome` with `cost`, or still open when `outcome` is none.
    fn consult(
        &self,
        investigator: &str,
        asked: &str,
        seconds: i64,
        outcome: Option<&str>,
        cost: Option<f64>,
    ) {
        rusqlite::Connection::open(self.dir.join("priory.db"))
            .unwrap()
            .execute(
                "INSERT INTO consults (agent, investigator, question, asked, deadline, cap,
                   outcome, reported, cost)
                 VALUES ('person', ?1, 'Which release?', ?2, ?2, 0.5, ?3,
                   CASE WHEN ?3 IS NOT NULL
                     THEN strftime('%Y-%m-%dT%H:%M:%fZ', ?2, '+' || ?4 || ' seconds') END, ?5)",
                rusqlite::params![investigator, asked, outcome, seconds, cost],
            )
            .unwrap();
    }

    /// Adds a consult that `workflow`'s step `step` asked of sentry, ended at `RECENT`.
    fn asked_at(&self, workflow: &str, step: &str) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
             VALUES ('k' || (SELECT count(*) FROM tasks), ?1, ?2, 'done', 't', 's')",
            [workflow, step],
        )
        .unwrap();
        db.execute(
            "INSERT INTO consults (task, generation, step, agent, investigator, question, asked,
               deadline, cap, outcome, reported)
             VALUES (last_insert_rowid(), 1, ?1, 'coder', 'sentry', 'Which release?', ?2, ?2,
               0.5, 'reported', ?2)",
            [step, RECENT],
        )
        .unwrap();
    }

    fn report(&self, args: &[&str]) -> String {
        let output = self.priory(&[&["report", "consults"][..], args].concat());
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

const RECENT: &str = "2026-11-16T10:00:00Z";
const HEADER: &str =
    "investigator\tconsults\treported\tunknown\tshare\tno report\tseconds\tcost\treused\n";
const STEPS: &str = "\nworkflow\tstep\tconsults\n";

#[test]
fn each_investigator_shows_its_unknown_share_beside_its_counts_time_and_cost() {
    let setup = Setup::new("rows");
    setup.consult("sentry", RECENT, 60, Some("reported"), Some(0.25));
    setup.consult("sentry", RECENT, 120, Some("reported"), Some(0.25));
    setup.consult("sentry", RECENT, 300, Some("unknown"), Some(0.1));
    setup.consult("sentry", RECENT, 900, Some("deadline"), None);
    setup.consult("honeycomb", RECENT, 40, Some("cap"), Some(0.5));
    setup.consult("honeycomb", RECENT, 20, Some("withdrawn"), None);

    let text = setup.report(&[]);
    let json: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();

    assert_eq!(
        text,
        format!(
            "{HEADER}honeycomb\t2\t0\t0\t-\t2\t30\t$0.50\t0\n\
             sentry\t4\t2\t1\t33%\t1\t345\t$0.60\t0\n\
             {STEPS}-\t-\t6\n"
        )
    );
    assert_eq!(
        json["rows"],
        json!([
            {
                "investigator": "honeycomb", "consults": 2, "reported": 0, "unknown": 0,
                "unknown_share": null, "no_report": 2, "seconds": 30.0, "cost_usd": 0.5,
                "reused": 0,
            },
            {
                "investigator": "sentry", "consults": 4, "reported": 2, "unknown": 1,
                "unknown_share": 1.0 / 3.0, "no_report": 1, "seconds": 345.0, "cost_usd": 0.6,
                "reused": 0,
            },
        ])
    );
}

#[test]
fn a_reused_report_counts_apart_from_fresh_consults_their_time_and_cost() {
    let setup = Setup::new("reused");
    setup.consult("sentry", RECENT, 60, Some("reported"), Some(0.25));
    setup.consult("sentry", RECENT, 3000, Some("reported"), None);
    setup.consult("sentry", RECENT, 3000, Some("reported"), None);
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "INSERT INTO consult_reuses (consult, source) VALUES (2, 1), (3, 1)",
            [],
        )
        .unwrap();
    setup.consult("honeycomb", RECENT, 10, Some("reported"), None);
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "INSERT INTO consult_reuses (consult, source) VALUES (4, 1)",
            [],
        )
        .unwrap();

    let text = setup.report(&[]);
    let json: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();

    assert_eq!(
        text,
        format!(
            "{HEADER}honeycomb\t0\t0\t0\t-\t0\t0\t$0.00\t1\n\
             sentry\t1\t1\t0\t0%\t0\t60\t$0.25\t2\n\
             {STEPS}-\t-\t4\n"
        )
    );
    assert_eq!(json["rows"][1]["consults"], 1, "{json}");
    assert_eq!(json["rows"][1]["reused"], 2, "{json}");
}

#[test]
fn no_consults_prints_the_headers_alone_and_empty_rows() {
    let setup = Setup::new("empty");

    let text = setup.report(&[]);
    let json: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();

    assert_eq!(text, format!("{HEADER}{STEPS}"));
    assert_eq!(json["rows"], json!([]), "{json}");
    assert_eq!(json["steps"], json!([]), "{json}");
}

#[test]
fn each_workflow_step_that_asked_shows_its_count_and_a_persons_consults_have_no_step() {
    let setup = Setup::new("steps");
    setup.asked_at("feature", "build");
    setup.asked_at("feature", "build");
    setup.asked_at("feature", "plan");
    setup.asked_at("bug", "build");
    setup.consult("sentry", RECENT, 60, Some("reported"), None);

    let text = setup.report(&[]);
    let json: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();

    assert!(
        text.ends_with(&format!(
            "{STEPS}-\t-\t1\nbug\tbuild\t1\nfeature\tbuild\t2\nfeature\tplan\t1\n"
        )),
        "{text}"
    );
    assert_eq!(
        json["steps"],
        json!([
            {"workflow": null, "step": null, "consults": 1},
            {"workflow": "bug", "step": "build", "consults": 1},
            {"workflow": "feature", "step": "build", "consults": 2},
            {"workflow": "feature", "step": "plan", "consults": 1},
        ])
    );
}

#[test]
fn a_consult_that_ended_before_the_window_or_is_open_is_not_counted() {
    let setup = Setup::new("window");
    setup.consult(
        "sentry",
        "2026-11-01T10:00:00Z",
        60,
        Some("reported"),
        Some(1.0),
    );
    setup.consult("sentry", RECENT, 60, None, None);
    setup.consult("sentry", RECENT, 60, Some("unknown"), Some(0.2));

    let json: Value =
        serde_json::from_str(&setup.report(&["--since", "7 days", "--json"])).unwrap();

    assert_eq!(json["rows"][0]["consults"], 1, "{json}");
    assert_eq!(json["rows"][0]["cost_usd"], 0.2, "{json}");
}

#[test]
fn an_unknown_flag_prints_the_usage() {
    let setup = Setup::new("usage");

    let output = setup.priory(&["report", "consults", "--by", "lane"]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("priory report consults"),
        "{output:?}"
    );
}

#[test]
fn a_since_that_is_no_window_is_refused_with_its_reason() {
    let setup = Setup::new("since");

    let output = setup.priory(&["report", "consults", "--since", "lately"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("--since \"lately\" is neither an RFC 3339 instant nor a duration"),
        "{output:?}"
    );
}
