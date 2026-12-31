//! `pre` scripts run beside the intake's poll: a slow script holds back only its own trigger's
//! later events, at most `[intake] pre_scripts` run at once, and a stopped intake decides each
//! event once.

#[allow(dead_code)]
mod harness;

mod conform;

use herdr_bus::{Bus, Message, MessageQuery};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::time::{Duration, Instant};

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

const EVENTS_PATH: &str = "repos/owner/repo/issues/events?per_page=100&page=1";

/// Labeled issues start `agent-label`'s and `ops-label`'s requests, each with its own script.
struct Setup {
    dir: PathBuf,
    /// The URL of a Postgres log the intake publishes on as a restricted role, in place of
    /// herdr-bus.
    log_url: Option<String>,
}

impl Setup {
    /// A factory with `factory.toml` holding `settings`, after a first poll that records where
    /// polling stands.
    fn new(name: &str, settings: &str) -> Self {
        Setup::on(name, settings, None)
    }

    /// `new`, publishing on the Postgres log at `log_url` when it names one.
    fn on(name: &str, settings: &str, log_url: Option<String>) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("pre-beside")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        let setup = Setup { dir, log_url };
        let factory = format!("name = \"demo\"\n{settings}");
        for (path, content) in [
            ("factory/factory.toml", factory.as_str()),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
        ] {
            write(&setup.dir.join(path), content);
        }
        for (trigger, label, script) in [
            ("agent-label", "agent", "slow"),
            ("ops-label", "ops", "fast"),
        ] {
            let text = format!(
                "source = \"github\"\nrepo = \"owner/repo\"\non = \"issues.labeled\"\n\
                 filter = {{ label = \"{label}\" }}\nworkflow = \"implement\"\n\
                 key = \"issue.number\"\nband = \"today\"\n\n[pre]\n\
                 argv = [\"scripts/{script}\"]\ntimeout = \"30s\"\n"
            );
            write(&setup.file(&format!("triggers/{trigger}.toml")), &text);
            setup.script(script, "#!/bin/sh\ncat >/dev/null\n");
        }
        setup.answer(&[labeled(100, 41, "bug")]);
        succeeded(&setup.intake().output().unwrap());
        setup
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.join("factory").join(name)
    }

    /// Writes `scripts/<name>`, executable.
    fn script(&self, name: &str, body: &str) {
        let file = self.file(&format!("scripts/{name}"));
        write(&file, body);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Makes the fake `gh` answer the issue events with `events`, newest first, and `[]` otherwise.
    fn answer(&self, events: &[Value]) {
        let file = self.dir.join("events.json");
        write(&file, &Value::Array(events.to_vec()).to_string());
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in\n  \"api {EVENTS_PATH}\"*) cat '{}' ;;\n  *) echo '[]' ;;\nesac\n",
            file.display()
        );
        let gh = self.dir.join("bin/gh");
        write(&gh, &script);
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Answers `events`, newest last here, after the first poll's event.
    fn poll(&self, events: &[Value]) {
        let mut answer: Vec<Value> = events.iter().rev().cloned().collect();
        answer.push(labeled(100, 41, "bug"));
        self.answer(&answer);
    }

    fn intake(&self) -> Command {
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        let factory = self.dir.join("factory");
        let mut command = harness::priory();
        command
            .args(["intake", "--once", factory.to_str().unwrap()])
            .env("PATH", path)
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"));
        if let Some(url) = &self.log_url {
            command
                .env("PRIORY_LOG_URL", url)
                .env("PRIORY_LOG_RESTRICTED", "1");
        }
        command
    }

    fn start(&self) -> Child {
        self.intake().spawn().unwrap()
    }

    /// The messages of type `kind` on `factory.intake`, oldest first, each checked against its
    /// schema.
    fn of(&self, kind: &str) -> Vec<Message> {
        let Ok(bus) = Bus::open(&self.dir.join("bus.db")) else {
            return Vec::new();
        };
        let mut messages = bus
            .messages(&MessageQuery {
                output: Some("factory.intake".into()),
                limit: 1000,
                ..MessageQuery::default()
            })
            .unwrap_or_default();
        messages.reverse();
        messages
            .into_iter()
            .map(|stored| {
                conform::conforms(&serde_json::to_value(&stored.message).unwrap());
                stored.message
            })
            .filter(|message| message.kind == kind && message.data["baseline"] != true)
            .collect()
    }

    /// The trigger and issue of each task request, in the order the log holds them.
    fn requests(&self) -> Vec<(String, String)> {
        self.of("factory.task.requested")
            .iter()
            .map(|request| {
                let trigger = request.data["trigger"].as_str().unwrap().to_owned();
                (trigger, request.data["key"].as_str().unwrap().to_owned())
            })
            .collect()
    }

    fn requested(&self, trigger: &str) -> bool {
        self.requests().iter().any(|(other, _)| other == trigger)
    }

    fn runs(&self) -> Vec<String> {
        fs::read_to_string(self.file("runs"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn write(file: &Path, content: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn labeled(id: u64, number: u64, label: &str) -> Value {
    json!({
        "id": id,
        "event": "labeled",
        "created_at": "2026-11-17T10:00:00Z",
        "actor": { "login": "sam" },
        "label": { "name": label, "color": "ededed" },
        "issue": {
            "id": 9000 + number,
            "number": number,
            "title": "Fix the thing",
            "html_url": format!("https://github.com/owner/repo/issues/{number}"),
            "user": { "login": "sam" },
            "created_at": "2026-11-17T09:00:00Z"
        }
    })
}

/// Waits until `done` holds, at most `limit`.
fn until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

/// A script that records the issue it got in `runs`, then sleeps for `seconds` of that issue.
fn sleeping(seconds: &[(u64, u64)]) -> String {
    let cases: String = seconds
        .iter()
        .map(|(issue, seconds)| format!("  *'\"issue\":{issue},'*) sleep {seconds} ;;\n"))
        .collect();
    format!(
        "#!/bin/sh\ninput=$(cat)\nissue=$(printf '%s' \"$input\" | sed 's/.*\"issue\":\\([0-9]*\\).*/\\1/')\n\
         echo \"$issue\" >> \"$PRIORY_FACTORY/runs\"\ncase \"$input\" in\n{cases}esac\n"
    )
}

#[test]
fn a_slow_script_does_not_delay_another_triggers_request() {
    let setup = Setup::new("beside", "");
    setup.script("slow", &sleeping(&[(42, 8)]));
    setup.poll(&[labeled(101, 42, "agent"), labeled(102, 43, "ops")]);
    let start = Instant::now();
    let mut intake = setup.start();

    assert!(until(Duration::from_secs(30), || setup.requested("ops-label")));
    let ops = start.elapsed();
    let slow_running = !setup.requested("agent-label");
    assert!(intake.wait().unwrap().success());

    eprintln!("ops-label's request after {ops:?}");
    assert!(
        slow_running,
        "ops-label's request waited {ops:?} for the slow script"
    );
    assert_eq!(setup.requests().len(), 2);
}

#[test]
fn one_triggers_requests_publish_in_the_order_of_its_events() {
    let setup = Setup::new("order", "");
    setup.script("slow", &sleeping(&[(42, 2), (43, 1), (44, 0)]));
    setup.poll(&[
        labeled(101, 42, "agent"),
        labeled(102, 43, "agent"),
        labeled(103, 44, "agent"),
    ]);

    succeeded(&setup.intake().output().unwrap());

    let keys: Vec<String> = setup.requests().into_iter().map(|(_, key)| key).collect();
    assert_eq!(
        keys,
        [
            "github:owner/repo#42",
            "github:owner/repo#43",
            "github:owner/repo#44"
        ]
    );
    assert_eq!(setup.runs(), ["42", "43", "44"]);
}

#[test]
fn one_pre_script_at_once_runs_the_triggers_in_the_order_of_their_events() {
    let setup = Setup::new("one-at-once", "\n[intake]\npre_scripts = 1\n");
    setup.script("slow", &sleeping(&[(42, 2)]));
    setup.poll(&[labeled(101, 42, "agent"), labeled(102, 43, "ops")]);

    succeeded(&setup.intake().output().unwrap());

    let triggers: Vec<String> = setup.requests().into_iter().map(|(name, _)| name).collect();
    assert_eq!(triggers, ["agent-label", "ops-label"]);
}

#[test]
fn an_intake_killed_while_a_script_runs_decides_each_event_once_at_its_next_start() {
    let setup = Setup::new("killed", "");
    // The first run of issue 42 hangs until the test kills it; every other run decides at once.
    setup.script(
        "slow",
        "#!/bin/sh\ninput=$(cat)\nissue=$(printf '%s' \"$input\" | sed 's/.*\"issue\":\\([0-9]*\\).*/\\1/')\n\
         echo \"$issue\" >> \"$PRIORY_FACTORY/runs\"\n\
         if [ \"$issue\" = 42 ] && [ ! -e \"$PRIORY_FACTORY/hung\" ]; then\n\
           echo $$ > \"$PRIORY_FACTORY/hung\"\n  exec sleep 25\nfi\n",
    );
    setup.poll(&[labeled(101, 42, "agent"), labeled(102, 43, "agent")]);
    let mut intake = setup.start();
    let hung = setup.file("hung");
    assert!(until(Duration::from_secs(30), || {
        setup.of("github.issues.labeled").len() == 2
            && fs::read_to_string(&hung).is_ok_and(|pid| !pid.trim().is_empty())
    }));

    intake.kill().unwrap();
    intake.wait().unwrap();
    let pid = fs::read_to_string(&hung).unwrap();
    harness::command("kill")
        .args(["-KILL", pid.trim()])
        .status()
        .unwrap();
    assert!(
        setup.requests().is_empty(),
        "nothing decided before the kill"
    );

    succeeded(&setup.intake().output().unwrap());
    succeeded(&setup.intake().output().unwrap());

    let keys: Vec<String> = setup.requests().into_iter().map(|(_, key)| key).collect();
    assert_eq!(keys, ["github:owner/repo#42", "github:owner/repo#43"]);
    assert_eq!(setup.runs(), ["42", "42", "43"], "each event decided once");
}

impl Setup {
    /// Debounces `agent-label`'s events on `edges`, grouped by task key.
    fn debounce(&self, edges: &str) {
        let trigger = self.file("triggers/agent-label.toml");
        let text = fs::read_to_string(&trigger).unwrap();
        write(
            &trigger,
            &format!("{text}\n[debounce]\nedges = \"{edges}\"\n"),
        );
    }
}

#[test]
fn only_events_a_pre_script_keeps_join_a_debounced_group() {
    let setup = Setup::new("debounce-pre", "");
    setup.debounce("both");
    // The first and third runs drop their event as noise.
    setup.script(
        "slow",
        "#!/bin/sh\ncat >/dev/null\nn=$(( $(cat \"$PRIORY_FACTORY/count\" 2>/dev/null || echo 0) + 1 ))\n\
         echo $n > \"$PRIORY_FACTORY/count\"\necho $n >> \"$PRIORY_FACTORY/runs\"\n\
         case $n in 1|3) echo noise; exit 1 ;; esac\n",
    );
    setup.poll(&[
        labeled(101, 42, "agent"),
        labeled(102, 42, "agent"),
        labeled(103, 42, "agent"),
    ]);
    succeeded(&setup.intake().output().unwrap());
    let later = herdr_bus::Timestamp::from_second(herdr_bus::Timestamp::now().as_second() + 7200);
    let mut closed = setup.intake();
    closed.env("PRIORY_NOW", later.unwrap().to_string());
    succeeded(&closed.output().unwrap());

    let real = setup.of("github.issues.labeled")[1].id.to_string();
    let debounces: Vec<Value> = setup
        .of("factory.task.requested")
        .iter()
        .map(|request| request.data["debounce"].clone())
        .collect();
    assert_eq!(
        debounces,
        [json!({ "group": real, "edge": "leading", "trailing": true })]
    );
    assert_eq!(setup.of("factory.intake.dropped").len(), 2);
    assert_eq!(setup.of("factory.intake.debounced").len(), 1);
    assert_eq!(
        setup.runs(),
        ["1", "2", "3"],
        "no script runs on the trailing edge"
    );
}

#[test]
fn an_intake_killed_while_a_debounced_events_script_runs_starts_its_leading_task_at_its_next_start()
{
    let setup = Setup::new("debounce-killed", "");
    setup.debounce("leading");
    setup.script(
        "slow",
        "#!/bin/sh\ninput=$(cat)\nissue=$(printf '%s' \"$input\" | sed 's/.*\"issue\":\\([0-9]*\\).*/\\1/')\n\
         echo \"$issue\" >> \"$PRIORY_FACTORY/runs\"\n\
         if [ \"$issue\" = 42 ] && [ ! -e \"$PRIORY_FACTORY/hung\" ]; then\n\
           echo $$ > \"$PRIORY_FACTORY/hung\"\n  exec sleep 25\nfi\n",
    );
    setup.poll(&[labeled(101, 42, "agent")]);
    let mut intake = setup.start();
    let hung = setup.file("hung");
    assert!(until(Duration::from_secs(30), || {
        setup.of("github.issues.labeled").len() == 1
            && fs::read_to_string(&hung).is_ok_and(|pid| !pid.trim().is_empty())
    }));

    intake.kill().unwrap();
    intake.wait().unwrap();
    let pid = fs::read_to_string(&hung).unwrap();
    harness::command("kill")
        .args(["-KILL", pid.trim()])
        .status()
        .unwrap();
    assert!(
        setup.requests().is_empty(),
        "nothing decided before the kill"
    );

    succeeded(&setup.intake().output().unwrap());
    succeeded(&setup.intake().output().unwrap());

    let requests = setup.of("factory.task.requested");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].data["key"], "github:owner/repo#42");
    assert_eq!(requests[0].data["debounce"]["edge"], "leading");
    assert_eq!(setup.runs(), ["42", "42"], "decided once after the kill");
}

/// An intake role in a schema of its own of the test database, that holds at most `connections`
/// connections, dropped with the schema when dropped.
#[cfg(feature = "postgres")]
struct IntakeRole {
    admin: String,
    schema: String,
    name: String,
}

#[cfg(feature = "postgres")]
impl IntakeRole {
    /// None when `PRIORY_TEST_POSTGRES_URL` is not set: the test skips.
    fn new(test: &str, connections: usize) -> Option<Self> {
        use priory_intake::log::postgres::client;
        let Ok(admin) = std::env::var("PRIORY_TEST_POSTGRES_URL") else {
            eprintln!("skipped: PRIORY_TEST_POSTGRES_URL is not set");
            return None;
        };
        let name = format!("priory_pre_{test}_{}", std::process::id());
        let role = IntakeRole {
            admin,
            schema: name.clone(),
            name,
        };
        let mut sql = client::Client::connect(&role.admin, client::NoTls).unwrap();
        sql.batch_execute(&format!(
            "DROP SCHEMA IF EXISTS {0} CASCADE; CREATE SCHEMA {0}",
            role.schema
        ))
        .unwrap();
        let mut sql = client::Client::connect(&role.in_schema(&role.admin), client::NoTls).unwrap();
        sql.batch_execute(&priory_intake::log::sql::intake_role(&role.name).unwrap())
            .unwrap();
        sql.batch_execute(&format!(
            "ALTER ROLE {} PASSWORD 'intake' CONNECTION LIMIT {connections}",
            role.name
        ))
        .unwrap();
        Some(role)
    }

    fn in_schema(&self, base: &str) -> String {
        let separator = if base.contains('?') { '&' } else { '?' };
        format!("{base}{separator}options=-csearch_path%3D{}", self.schema)
    }

    /// The URL the intake connects with, as this role.
    fn url(&self) -> String {
        let (credentials, host) = self.admin.split_once('@').unwrap();
        let (scheme, _) = credentials.split_once("://").unwrap();
        self.in_schema(&format!("{scheme}://{}:intake@{host}", self.name))
    }

    /// The task requests on the log, as the admin reads them.
    fn requests(&self) -> Vec<String> {
        use priory_intake::log::Log;
        let url = self.in_schema(&self.admin);
        let log =
            priory_intake::log::postgres::Postgres::connect(&url, Duration::from_secs(10), true)
                .unwrap();
        let mut keys: Vec<String> = log
            .messages("factory.intake", None, 1000)
            .unwrap()
            .into_iter()
            .filter(|stored| stored.message.kind == "factory.task.requested")
            .map(|stored| stored.message.data["key"].as_str().unwrap().to_owned())
            .collect();
        keys.sort();
        keys
    }
}

#[cfg(feature = "postgres")]
impl Drop for IntakeRole {
    fn drop(&mut self) {
        use priory_intake::log::postgres::client;
        if let Ok(mut sql) = client::Client::connect(&self.admin, client::NoTls) {
            let _ = sql.batch_execute(&format!(
                "DROP SCHEMA {0} CASCADE; DROP OWNED BY {1}; DROP ROLE IF EXISTS {1}",
                self.schema, self.name
            ));
        }
    }
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_scripts_that_decide_together_publish_within_the_intake_roles_connections() {
    // The poll's connection and one for the scripts' publishes.
    let Some(role) = IntakeRole::new("together", 2) else {
        return;
    };
    let settings = "[log]\nbackend = \"postgres\"\ntimeout = \"10s\"\n";
    let setup = Setup::on("postgres-together", settings, Some(role.url()));
    let together = "#!/bin/sh\ncat >/dev/null\nsleep 1\n";
    setup.script("slow", together);
    setup.script("fast", together);
    setup.poll(&[
        labeled(101, 42, "agent"),
        labeled(102, 43, "ops"),
        labeled(103, 44, "agent"),
        labeled(104, 45, "ops"),
    ]);

    succeeded(&setup.intake().output().unwrap());

    assert_eq!(
        role.requests(),
        (42..=45)
            .map(|issue| format!("github:owner/repo#{issue}"))
            .collect::<Vec<_>>()
    );
}
