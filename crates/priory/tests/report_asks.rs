//! `priory report asks`: per trigger and `auto_answer` level, the overturned share of auto answers
//! and the disagreed share of audit samples, over a seeded state file.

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
            .join("report-asks")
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

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    /// Adds task `id` of `trigger` at `level`.
    fn task(&self, id: i64, trigger: &str, level: &str) {
        self.db()
            .execute(
                "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, auto_answer)
                 VALUES (?1, 'issue-' || ?1, 'implement', 'work', 'asleep', ?2, 'cli-' || ?1, ?3)",
                rusqlite::params![id, trigger, level],
            )
            .unwrap();
    }

    /// Adds ask `id` of `task` recommending `sqlite`, answered `answer` by `by` at `answered`.
    fn ask(&self, id: i64, task: i64, answer: &str, by: Option<&str>, answered: &str) {
        self.db()
            .execute(
                "INSERT INTO asks (id, task, step, kind, question, options, recommendation, answer,
                   answered, answered_by)
                 VALUES (?1, ?2, 'work', 'agent', 'Which?', '[\"sqlite\",\"postgres\"]', 'sqlite',
                   ?3, ?4, ?5)",
                rusqlite::params![id, task, answer, answered, by],
            )
            .unwrap();
    }

    fn audited(&self, ask: i64) {
        self.db()
            .execute("INSERT INTO audits (ask) VALUES (?1)", [ask])
            .unwrap();
    }

    fn overturned(&self, ask: i64) {
        self.db()
            .execute(
                "INSERT INTO trace (id, type, time, event) VALUES
                 (lower(hex(randomblob(16))), 'factory.ask.overturned', ?2,
                  json_object('data', json_object('ask', ?1)))",
                [ask.to_string(), NOW.to_owned()],
            )
            .unwrap();
    }

    fn report(&self, args: &[&str]) -> String {
        let output = self.priory(&[&["report", "asks"][..], args].concat());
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

#[test]
fn each_trigger_and_level_shows_its_overturned_and_disagreed_shares_beside_their_counts() {
    let setup = Setup::new("shares");
    setup.task(1, "github", "high");
    setup.task(2, "cli", "medium");
    for ask in 1..=4 {
        setup.ask(ask, 1, "sqlite", Some("auto"), RECENT);
    }
    setup.overturned(1);
    setup.ask(5, 1, "postgres", None, RECENT);
    setup.audited(5);
    setup.ask(6, 1, "sqlite: keep it small", None, RECENT);
    setup.audited(6);
    setup.ask(7, 2, "sqlite", Some("auto"), RECENT);
    setup.ask(8, 2, "postgres", None, RECENT);

    let text = setup.report(&[]);
    let json: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();

    assert_eq!(
        text,
        "trigger\tlevel\tauto-answered\toverturned\tshare\taudited\tdisagreed\tshare\n\
         cli\tmedium\t1\t0\t0%\t0\t0\t-\n\
         github\thigh\t4\t1\t25%\t2\t1\t50%\n"
    );
    assert_eq!(
        json["rows"][1],
        json!({
            "trigger": "github", "level": "high", "auto_answered": 4, "overturned": 1,
            "overturned_share": 0.25, "audited": 2, "disagreed": 1, "disagreed_share": 0.5,
        })
    );
}

#[test]
fn an_ask_answered_before_the_window_is_not_counted() {
    let setup = Setup::new("window");
    setup.task(1, "github", "high");
    setup.ask(1, 1, "sqlite", Some("auto"), "2026-11-01T10:00:00Z");
    setup.ask(2, 1, "sqlite", Some("auto"), RECENT);

    let json: Value =
        serde_json::from_str(&setup.report(&["--since", "7 days", "--json"])).unwrap();

    assert_eq!(json["rows"][0]["auto_answered"], 1, "{json}");
}

#[test]
fn an_unknown_flag_prints_the_usage() {
    let setup = Setup::new("usage");

    let output = setup.priory(&["report", "asks", "--by", "lane"]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
}
