//! `priory log compact`: after a compaction, a runner that reads the log from the start folds the
//! same journal as one that read it whole. A module of `check.rs`: the herdr-bus case always runs,
//! and the Postgres case in a build with the `postgres` feature when `PRIORY_TEST_POSTGRES_URL`
//! names a database.

use super::harness;

use herdr_bus::{Bus, Stored};
use priory_intake::log::Log;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output as Exit;

const OUTPUT: &str = "factory.intake";

const WORKFLOW: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

const AGENT: &str = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\n";

/// A schedule trigger whose journal keeps its newest 2 entries.
const DAILY: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "09:00"
workflow = "implement"
band = "today"

[journal]
keep = 2
"#;

/// A factory folder, and the Postgres schema its log lives in, if any.
struct Setup {
    dir: PathBuf,
    postgres: Option<(String, String)>,
}

impl Setup {
    fn new(test: &str, postgres: Option<(String, String)>) -> Setup {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("log_compact")
            .join(test);
        let _ = fs::remove_dir_all(&dir);
        let log = if postgres.is_some() {
            "[log]\nbackend = \"postgres\"\n"
        } else {
            ""
        };
        write(
            &dir.join("factory/factory.toml"),
            &format!("name = \"demo\"\n{log}"),
        );
        write(&dir.join("factory/agents/implementer/agent.md"), AGENT);
        write(&dir.join("factory/workflows/implement.toml"), WORKFLOW);
        write(&dir.join("factory/triggers/daily.toml"), DAILY);
        Setup { dir, postgres }
    }

    fn factory(&self) -> String {
        self.dir.join("factory").display().to_string()
    }

    /// `priory ARGS` as runner `runner`, whose state file is its own.
    fn priory(&self, runner: &str, args: &[&str]) -> Exit {
        let mut command = harness::priory();
        command
            .args(args)
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join(format!("{runner}.db")));
        if let Some((url, _)) = &self.postgres {
            command.env("PRIORY_LOG_URL", url);
        }
        command.output().unwrap()
    }

    fn log(&self) -> Box<dyn Log> {
        match &self.postgres {
            None => Box::new(Bus::open(&self.dir.join("bus.db")).unwrap()),
            Some((url, _)) => postgres::log(url),
        }
    }

    /// How many messages of each type the log holds.
    fn types(&self) -> BTreeMap<String, usize> {
        let mut types = BTreeMap::new();
        let messages: Vec<Stored> = self.log().messages(OUTPUT, None, 10_000).unwrap();
        for stored in messages {
            *types.entry(stored.message.kind).or_default() += 1;
        }
        types
    }

    /// Forgets the cursor of the daemon that read as `priory`, so the next one reads from the
    /// start, as a new runner does.
    fn forget_reader(&self) {
        match &self.postgres {
            None => {
                let bus = Bus::open(&self.dir.join("bus.db")).unwrap();
                for connection in bus.connections().unwrap() {
                    if connection.consumer.starts_with("priory@") {
                        bus.disconnect(connection.id).unwrap();
                    }
                }
            }
            Some((url, _)) => {
                postgres::run(
                    url,
                    "DELETE FROM priory_log_cursors WHERE consumer = 'priory'",
                );
            }
        }
    }

    /// Runner `runner`'s journal of `daily`: its entries and its document `history`.
    fn journal(&self, runner: &str) -> (Value, Value) {
        let read = self.priory(
            runner,
            &[
                "journal",
                "read",
                "--trigger",
                "daily",
                "--last",
                "200",
                "--json",
            ],
        );
        succeeded(&read);
        let get = self.priory(
            runner,
            &["journal", "get", "history", "--trigger", "daily", "--json"],
        );
        succeeded(&get);
        let json = |exit: &Exit| serde_json::from_slice::<Value>(&exit.stdout).unwrap();
        (json(&read)["entries"].clone(), json(&get)["body"].clone())
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let Some((_, schema)) = &self.postgres else {
            return;
        };
        let url = std::env::var("PRIORY_TEST_POSTGRES_URL").unwrap();
        postgres::run(&url, &format!("DROP SCHEMA {schema} CASCADE"));
    }
}

/// The Postgres client, which only a build with the `postgres` feature has. A build without it
/// makes no Postgres setup, so these are never called there.
#[cfg(feature = "postgres")]
mod postgres {
    use priory_intake::log::Log;
    use priory_intake::log::postgres::{Postgres, client};

    pub fn log(url: &str) -> Box<dyn Log> {
        Box::new(Postgres::connect(url, std::time::Duration::from_secs(10), false).unwrap())
    }

    pub fn run(url: &str, sql: &str) {
        let mut client = client::Client::connect(url, client::NoTls).unwrap();
        client.batch_execute(sql).unwrap();
    }
}

#[cfg(not(feature = "postgres"))]
mod postgres {
    use priory_intake::log::Log;

    pub fn log(_url: &str) -> Box<dyn Log> {
        unreachable!("a Postgres case needs the postgres feature")
    }

    pub fn run(_url: &str, _sql: &str) {
        unreachable!("a Postgres case needs the postgres feature")
    }
}

fn write(file: &Path, content: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

fn succeeded(exit: &Exit) {
    assert!(
        exit.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&exit.stdout),
        String::from_utf8_lossy(&exit.stderr)
    );
}

/// Four entries and two puts of one document on the log, read by runner `a`; then a dry run, a
/// compaction, and a runner `b` that reads the compacted log from the start.
fn a_new_runner_folds_the_compacted_log_into_the_same_journal(setup: &Setup) {
    let factory = setup.factory();
    let runs = setup.dir.join("runs.jsonl");
    write(
        &runs,
        "{\"run\":1}\n{\"run\":2}\n{\"run\":3}\n{\"run\":4}\n",
    );
    let import = |args: &[&str]| {
        let mut all = vec!["journal", "import", factory.as_str(), "daily"];
        all.extend(args);
        succeeded(&setup.priory("a", &all));
    };
    // A runner's daemon makes its state file, which an import reads first.
    succeeded(&setup.priory("a", &["daemon", &factory, "--once"]));
    import(&["--entries", runs.to_str().unwrap(), "--kind", "run"]);
    for (n, body) in ["[1]", "[1,2]"].iter().enumerate() {
        let file = setup.dir.join(format!("history-{n}.json"));
        write(&file, body);
        import(&["--document", "history", file.to_str().unwrap(), "--again"]);
    }
    succeeded(&setup.priory("a", &["daemon", &factory, "--once"]));
    let old = setup.journal("a");
    assert_eq!(old.0.as_array().unwrap().len(), 2, "{old:?}");
    assert_eq!(old.1, serde_json::json!([1, 2]));
    let before = setup.types();

    let refused = harness::priory()
        .env("PRIORY_SESSION", "")
        .args(["log", "compact", &factory])
        .output()
        .unwrap();
    assert!(
        refused.status.code() == Some(2)
            && String::from_utf8_lossy(&refused.stderr).contains("only a person runs it"),
        "{refused:?}"
    );

    let dry = setup.priory("a", &["log", "compact", &factory, "--dry-run"]);
    succeeded(&dry);
    let said = String::from_utf8_lossy(&dry.stdout);
    assert!(
        said.starts_with("would delete 3 journal messages")
            && said.contains("daily priory.journal.appended: 2,")
            && said.contains("daily priory.journal.put: 1,"),
        "{said}"
    );
    assert_eq!(setup.types(), before, "a dry run deletes nothing");

    let real = setup.priory("a", &["log", "compact", &factory]);
    succeeded(&real);
    let said = String::from_utf8_lossy(&real.stdout);
    assert!(said.starts_with("deleted 3 journal messages"), "{said}");
    let mut after = before.clone();
    *after.get_mut("priory.journal.appended").unwrap() -= 2;
    *after.get_mut("priory.journal.put").unwrap() -= 1;
    assert_eq!(
        setup.types(),
        after,
        "only the dropped journal messages went"
    );

    setup.forget_reader();
    succeeded(&setup.priory("b", &["daemon", &factory, "--once"]));
    assert_eq!(setup.journal("b"), old);
}

#[test]
fn herdr_bus_compaction_leaves_a_log_that_a_new_runner_folds_alike() {
    a_new_runner_folds_the_compacted_log_into_the_same_journal(&Setup::new("herdr-bus", None));
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_compaction_leaves_a_log_that_a_new_runner_folds_alike() {
    let Ok(url) = std::env::var("PRIORY_TEST_POSTGRES_URL") else {
        eprintln!("skipped: PRIORY_TEST_POSTGRES_URL is not set");
        return;
    };
    let schema = format!("priory_compact_{}", std::process::id());
    postgres::run(
        &url,
        &format!("DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"),
    );
    let separator = if url.contains('?') { '&' } else { '?' };
    let schema_url = format!("{url}{separator}options=-csearch_path%3D{schema}");
    let setup = Setup::new("postgres", Some((schema_url, schema)));
    a_new_runner_folds_the_compacted_log_into_the_same_journal(&setup);
}
