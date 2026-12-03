//! `priory trigger try NAME`: one staged task from a trigger's next matching event.

#[allow(dead_code)]
mod harness;

mod conform;
mod tmux_dir;

use herdr_bus::{Bus, MessageQuery, Stored};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::time::{Duration, Instant};
use tmux_dir::TmuxDir;

/// One irreversible code step that writes nothing to GitHub in a test even when it runs.
const WORKFLOW: &str = r#"
start = "file"

[[steps]]
id = "file"
decides = "code"
action = "open-issue"
effect = "irreversible"
autonomous = "a trial run"
next = { opened = "done", failed = "stop" }
"#;

const TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "file"
key = "issue.number"
band = "today"
"#;

const SCHEDULE: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "09:00"
workflow = "file"
key = "daily"
"#;

const EVENTS_PATH: &str = "repos/owner/repo/issues/events?per_page=100&page=1";

/// A factory with one GitHub trigger that is not staged, a fake `gh`, a bus file and a state file.
struct Setup {
    dir: PathBuf,
    daemon: Option<Child>,
    tmux: TmuxDir,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("trigger-try")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        let setup = Setup {
            tmux: TmuxDir::new(&dir),
            dir,
            daemon: None,
        };
        setup.write("factory/factory.toml", "name = \"demo\"\n");
        setup.write("factory/workflows/file.toml", WORKFLOW);
        setup.write("factory/triggers/agent-label.toml", TRIGGER);
        setup
    }

    /// A first poll of `owner/repo`, which only records where polling stands.
    fn baseline(name: &str) -> Self {
        let setup = Setup::new(name);
        setup.answer(json!([labeled(100, 41, "bug")]));
        succeeded(&setup.priory(&["intake", "--once", &setup.factory()]));
        setup
    }

    fn write(&self, path: &str, content: &str) {
        let file = self.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }

    /// Makes the fake `gh` answer the issue events with `events`, and `[]` otherwise.
    fn answer(&self, events: Value) {
        let file = self.dir.join("events.json");
        fs::write(&file, events.to_string()).unwrap();
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in\n  \"api {EVENTS_PATH}\"*) cat '{}' ;;\n  *) echo '[]' ;;\nesac\n",
            file.display()
        );
        let gh = self.dir.join("bin/gh");
        self.write("bin/gh", &script);
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn factory(&self) -> String {
        self.dir.join("factory").to_str().unwrap().to_owned()
    }

    fn command(&self, args: &[&str]) -> Command {
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        let mut command = harness::priory();
        command
            .args(args)
            .env_remove("TMUX")
            .env("PATH", path)
            .env("TMUX_TMPDIR", self.tmux.path())
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"));
        command
    }

    fn priory(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn try_trigger(&self, name: &str) -> Output {
        self.priory(&["trigger", "try", &self.factory(), name])
    }

    /// The source events and task requests on `factory.intake`, oldest first, each checked
    /// against its schema.
    fn published(&self) -> Vec<Stored> {
        let bus = Bus::open(&self.dir.join("bus.db")).unwrap();
        let mut messages = bus
            .messages(&MessageQuery {
                output: Some("factory.intake".into()),
                limit: 1000,
                ..MessageQuery::default()
            })
            .unwrap();
        messages.reverse();
        messages.retain(|stored| stored.message.kind != "factory.intake.baseline");
        for stored in &messages {
            conform::conforms(&serde_json::to_value(&stored.message).unwrap());
        }
        messages
    }

    fn task(&self, id: &str) -> Value {
        let output = self.priory(&["task", id, "--json"]);
        succeeded(&output);
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// Waits until task `id` is `state`, and returns it.
    fn until(&self, id: &str, state: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let task = self.task(id);
            if task.to_string().contains(&format!("\"state\":\"{state}\"")) {
                return task;
            }
            let log = fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default();
            assert!(Instant::now() < deadline, "{task}\n{log}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn start(&mut self) {
        let log = fs::File::create(self.dir.join("daemon.log")).unwrap();
        let factory = self.factory();
        self.daemon = Some(
            self.command(&["daemon", &factory])
                .stderr(log)
                .spawn()
                .unwrap(),
        );
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
    }
}

fn labeled(id: u64, number: u64, label: &str) -> Value {
    json!({
        "id": id,
        "event": "labeled",
        "created_at": "2026-11-17T10:00:00Z",
        "actor": { "login": "max" },
        "label": { "name": label, "color": "ededed" },
        "issue": {
            "id": 9000 + number,
            "number": number,
            "title": "Fix the thing",
            "html_url": format!("https://github.com/owner/repo/issues/{number}"),
            "user": { "login": "max" },
            "created_at": "2026-11-17T09:00:00Z"
        }
    })
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn stdout(output: &Output) -> String {
    succeeded(output);
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn try_requests_a_staged_task_from_the_next_event_of_a_trigger_that_is_not_staged() {
    let setup = Setup::baseline("requests");
    setup.answer(json!([
        labeled(102, 43, "agent"),
        labeled(101, 42, "agent")
    ]));

    let tried = stdout(&setup.try_trigger("agent-label"));

    assert_eq!(tried, "requested github:owner/repo#42, staged\n");
    let published = setup.published();
    let tried: Vec<_> = published.iter().skip(1).map(|s| &s.message).collect();
    assert_eq!(tried.len(), 2, "{tried:?}");
    assert_eq!(tried[0].kind, "github.issues.labeled");
    assert_eq!(tried[0].data["trial"], true);
    assert_eq!(tried[0].data["triggers"], json!(["agent-label"]));
    assert_eq!(tried[1].kind, "factory.task.requested");
    assert_eq!(tried[1].data["key"], "github:owner/repo#42");
    assert_eq!(tried[1].data["staged"], true);
    assert_eq!(tried[1].data["source"], tried[0].id.to_string());
}

#[test]
fn the_intake_still_publishes_the_event_a_trial_copied() {
    let setup = Setup::baseline("intake-after");
    setup.answer(json!([labeled(101, 42, "agent")]));
    succeeded(&setup.try_trigger("agent-label"));

    succeeded(&setup.priory(&["intake", "--once", &setup.factory()]));

    let published = setup.published();
    let real: Vec<_> = published
        .iter()
        .map(|stored| &stored.message)
        .filter(|message| message.data.get("trial").is_none())
        .filter(|message| message.data["staged"] != true)
        .filter(|message| message.data["github_id"] != 100)
        .collect();
    assert_eq!(real.len(), 2, "{real:?}");
    assert_eq!(real[0].kind, "github.issues.labeled");
    assert_eq!(real[0].data["github_id"], 101);
    assert_eq!(real[1].kind, "factory.task.requested");
    assert_eq!(real[1].data["key"], "github:owner/repo#42");
}

#[test]
fn a_tried_task_blocks_at_its_irreversible_step_and_the_real_request_joins_it() {
    let mut setup = Setup::baseline("blocks");
    setup.answer(json!([labeled(101, 42, "agent")]));
    succeeded(&setup.try_trigger("agent-label"));
    succeeded(&setup.priory(&["intake", "--once", &setup.factory()]));
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));

    setup.start();

    let task = setup.until("1", "blocked");
    assert!(
        task.to_string()
            .contains("staged: step file would run open-issue, and wrote nothing"),
        "{task}"
    );
    let tasks = stdout(&setup.priory(&["tasks", "--all", "--json"]));
    let tasks: Value = serde_json::from_str(&tasks).unwrap();
    assert_eq!(tasks["tasks"].as_array().unwrap().len(), 1, "{tasks}");
    let actions = stdout(&setup.priory(&["actions"]));
    assert!(actions.contains("staged"), "{actions}");
}

#[test]
fn try_says_so_when_no_new_event_matches() {
    let setup = Setup::baseline("nothing");
    setup.answer(json!([labeled(101, 42, "bug")]));

    let tried = stdout(&setup.try_trigger("agent-label"));

    assert_eq!(tried, "no new event matched trigger agent-label\n");
    assert!(
        setup
            .published()
            .iter()
            .all(|stored| stored.message.data.get("trial").is_none())
    );
}

#[test]
fn try_refuses_an_unknown_trigger_and_a_schedule_trigger() {
    let setup = Setup::new("refuses");
    setup.write("factory/triggers/daily.toml", SCHEDULE);

    let unknown = setup.try_trigger("nope");
    let schedule = setup.try_trigger("daily");

    assert!(!unknown.status.success());
    assert_eq!(
        String::from_utf8_lossy(&unknown.stderr),
        "priory trigger try: no trigger nope\n"
    );
    assert!(!schedule.status.success());
    assert_eq!(
        String::from_utf8_lossy(&schedule.stderr),
        "priory trigger try: trigger daily is a schedule trigger, and priory trigger try polls \
         only GitHub issue and pull request triggers\n"
    );
}
