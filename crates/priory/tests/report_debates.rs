//! `priory report debates`: per workflow step, the debates that ended, the shares that agreed at the
//! opening, agreed later or went to a person, and their cost, over a seeded state file.

#[allow(dead_code)]
mod harness;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

const NOW: &str = "2026-11-17T11:00:00Z";
const RECENT: &str = "2026-11-16T10:00:00Z";
const OLD: &str = "2026-11-01T10:00:00Z";

const WORKFLOW: &str = r#"
start = "decide"

[[steps]]
id = "decide"
decides = "human"
effect = "none"
options = ["yes", "no"]
next = { yes = "done", no = "stop" }
"#;

const PRICES: &str = "[m1]\ninput = 1.0\noutput = 2.0\ncache_read = 0.1\ncache_write = 1.25\n\n\
                      [m2]\ninput = 3.0\noutput = 15.0\ncache_read = 0.3\ncache_write = 3.75\n";

const HEADER: &str = "workflow\tstep\tdebates\topening\tshare\tlater\tshare\tperson\tshare\tcost\n";

struct Setup {
    dir: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("report-debates")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        for (path, content) in [
            ("factory/factory.toml", "name = \"demo\""),
            ("factory/prices.toml", PRICES),
            ("factory/workflows/design.toml", WORKFLOW),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
        let setup = Setup { dir };
        succeeded(&setup.priory(&["tasks"]));
        setup
    }

    fn factory(&self) -> String {
        self.dir.join("factory").to_str().unwrap().to_owned()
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

    /// Adds task `id` of `workflow`, then debate `id` of it at `step`, which ended `ended_as` at
    /// `ended` after its last position at `rounds`, or is still running when `ended` is none.
    fn debate(
        &self,
        id: i64,
        workflow: &str,
        step: &str,
        ended: Option<&str>,
        ended_as: Option<&str>,
        rounds: i64,
    ) {
        let db = self.db();
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
             VALUES (?1, 'debate-' || ?1, ?2, ?3, 'asleep', 'cli', 'cli-' || ?1)",
            rusqlite::params![id, workflow, step],
        )
        .unwrap();
        db.execute(
            "INSERT INTO debates (id, task, step, started, ended, ended_as)
             VALUES (?1, ?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![id, step, OLD, ended, ended_as],
        )
        .unwrap();
        for (turn, round) in (0..=rounds).flat_map(|round| [round, round]).enumerate() {
            let run = id * 100 + turn as i64;
            db.execute(
                "INSERT INTO runs (id, task, step, tmux, session, started, ended, debate)
                 VALUES (?1, ?2, ?3, 'priory-' || ?1, 'session-' || ?1, ?4, ?4, ?2)",
                rusqlite::params![run, id, step, OLD],
            )
            .unwrap();
            db.execute(
                "INSERT INTO positions (debate, run, round, agent, harness, verdict, argument)
                 VALUES (?1, ?2, ?3, ?4, 'claude-code', 'yes', 'Because.')",
                rusqlite::params![id, run, round, ["architect", "skeptic"][turn % 2]],
            )
            .unwrap();
        }
    }

    /// Appends a turn record of `debate` at `model` with `input` input tokens.
    fn turn(&self, debate: i64, model: &str, input: i64) {
        let event = json!({
            "type": "factory.debate.turn_ended", "time": RECENT,
            "data": { "debate": debate.to_string(), "model": model,
                      "tokens": { "input": input, "output": 0, "cache_read": 0, "cache_write": 0 } },
        });
        self.db()
            .execute(
                "INSERT INTO trace (id, type, time, event) VALUES
                 (lower(hex(randomblob(16))), 'factory.debate.turn_ended', ?1, ?2)",
                [RECENT.to_owned(), event.to_string()],
            )
            .unwrap();
    }

    fn report(&self, args: &[&str]) -> String {
        let output = self.priory(&[&["report", "debates", &self.factory()][..], args].concat());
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

fn refused(output: &Output) -> String {
    assert!(!output.status.success(), "it succeeded");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn each_debate_step_shows_its_outcome_shares_beside_their_counts_and_its_cost() {
    let setup = Setup::new("shares");
    setup.debate(1, "design", "debate", Some(RECENT), Some("agreed"), 0);
    setup.debate(2, "design", "debate", Some(RECENT), Some("agreed"), 2);
    setup.debate(3, "design", "debate", Some(RECENT), Some("asked"), 3);
    setup.debate(4, "design", "debate", Some(RECENT), Some("picked"), 3);
    setup.debate(5, "review", "argue", Some(RECENT), Some("agreed"), 1);
    setup.turn(1, "m1", 1_000_000);
    setup.turn(1, "m2", 500_000);
    setup.turn(3, "m1", 2_000_000);
    setup.turn(5, "unpriced", 9_000_000);

    let text = setup.report(&[]);
    let json: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();

    assert_eq!(
        text,
        format!(
            "{HEADER}\
             design\tdebate\t4\t1\t25%\t1\t25%\t2\t50%\t$4.50\n\
             review\targue\t1\t0\t0%\t1\t100%\t0\t0%\t$0.00\n"
        )
    );
    assert_eq!(
        json["rows"][0],
        json!({
            "workflow": "design", "step": "debate", "debates": 4,
            "opening": 1, "opening_share": 0.25, "later": 1, "later_share": 0.25,
            "person": 2, "person_share": 0.5, "cost_usd": 4.5,
        })
    );
    assert_eq!(json["since"], "2026-11-10T11:00:00.000Z");
}

#[test]
fn a_running_debate_and_one_that_ended_before_the_window_are_left_out() {
    let setup = Setup::new("window");
    setup.debate(1, "design", "debate", None, None, 1);
    setup.debate(2, "design", "debate", Some(OLD), Some("agreed"), 0);
    setup.debate(3, "design", "debate", Some(RECENT), Some("agreed"), 0);
    setup.turn(1, "m1", 1_000_000);
    setup.turn(2, "m1", 1_000_000);

    assert_eq!(
        setup.report(&[]),
        format!("{HEADER}design\tdebate\t1\t1\t100%\t0\t0%\t0\t0%\t$0.00\n")
    );
    assert_eq!(
        setup.report(&["--since", "2026-10-31T00:00:00Z"]),
        format!("{HEADER}design\tdebate\t2\t2\t100%\t0\t0%\t0\t0%\t$1.00\n")
    );
}

#[test]
fn no_debates_print_the_header_alone_and_an_empty_json_list() {
    let setup = Setup::new("empty");

    assert_eq!(setup.report(&[]), HEADER);
    let json: Value = serde_json::from_str(&setup.report(&["--json"])).unwrap();
    assert_eq!(json["rows"], json!([]));
}

#[test]
fn it_refuses_an_unknown_flag_two_folders_a_bad_since_and_a_folder_with_no_factory() {
    let setup = Setup::new("refusals");
    let factory = setup.factory();

    assert!(
        refused(&setup.priory(&["report", "debates", &factory, "--by", "lane"])).contains("usage")
    );
    assert!(refused(&setup.priory(&["report", "debates", &factory, &factory])).contains("usage"));
    assert!(
        refused(&setup.priory(&["report", "debates", &factory, "--since", "lately"]))
            .contains("--since \"lately\" is neither an RFC 3339 instant nor a duration")
    );
    let missing = setup.dir.join("nowhere");
    refused(&setup.priory(&["report", "debates", missing.to_str().unwrap()]));
}
