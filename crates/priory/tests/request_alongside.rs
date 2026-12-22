//! A request about an issue that an active task of another workflow holds, on any runner, starts
//! nothing unless it says `--alongside`.

#[allow(dead_code)]
mod harness;

use herdr_bus::{Bus, Message, MessageQuery};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

fn workflow(start: &str) -> String {
    format!(
        "start = \"{start}\"\n\n[[steps]]\nid = \"{start}\"\ndecides = \"model\"\nagent = \"worker\"\n\
         prompt = \"Work on the issue.\"\neffect = \"reversible\"\nnext = {{ passed = \"done\", failed = \"stop\" }}\n"
    )
}

const AGENT: &str = "+++\ndescription = \"Works on one task.\"\nharness = \"claude-code\"\n+++\n";
const LINEAR: &str = "source = \"linear\"\nrepo = \"owner/repo\"\non = \"issue.created\"\nfilter = { team = \"ENG\" }\nworkflow = \"groom\"\n";
const RUNNER: &str = "platform = { os = \"linux\" }\n";

/// One runner's machine: its factory, state file and host name, on a log it may share.
struct Machine {
    dir: PathBuf,
    bus: PathBuf,
}

impl Machine {
    /// A machine named `host` of a factory with the `groom` and `implement` workflows. `runners`
    /// names the factory's runners, none for a factory of one.
    fn new(test: &str, host: &str, runners: &[&str], bus: Option<&Machine>) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("request_alongside")
            .join(test)
            .join(host);
        let _ = fs::remove_dir_all(&dir);
        let mut files = vec![
            (
                "factory/factory.toml".to_owned(),
                "name = \"demo\"".to_owned(),
            ),
            (
                "factory/agents/worker/agent.md".to_owned(),
                AGENT.to_owned(),
            ),
            ("factory/workflows/groom.toml".to_owned(), workflow("groom")),
            (
                "factory/workflows/implement.toml".to_owned(),
                workflow("implement"),
            ),
            ("factory/triggers/linear.toml".to_owned(), LINEAR.to_owned()),
            ("proc/sys/kernel/hostname".to_owned(), format!("{host}\n")),
        ];
        for runner in runners {
            files.push((format!("factory/runners/{runner}.toml"), RUNNER.to_owned()));
        }
        for (path, content) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let bus = bus.map_or_else(|| dir.join("bus.db"), |other| other.bus.clone());
        Machine { dir, bus }
    }

    fn priory(&self, args: &[&str]) -> Output {
        harness::priory()
            .args(args)
            .env("HERDR_BUS_DB", &self.bus)
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_PROC", self.dir.join("proc"))
            .env("USER", "sam")
            .output()
            .unwrap()
    }

    fn factory(&self) -> String {
        self.dir.join("factory").to_str().unwrap().to_owned()
    }

    /// `priory request` for `workflow` about the Linear issue `ENG-7`, with `flags` before the text.
    fn request(&self, workflow: &str, key: &str, flags: &[&str]) -> Output {
        let factory = self.factory();
        let mut args = vec![
            "request",
            &factory,
            "--workflow",
            workflow,
            "--key",
            key,
            "--issue",
            "ENG-7",
            "--repo",
            "owner/repo",
        ];
        args.extend(flags);
        args.push("Build the login page");
        self.priory(&args)
    }

    /// Reads the log once and exits.
    fn daemon(&self) {
        succeeded(&self.priory(&["daemon", &self.factory(), "--once"]));
    }

    /// Each task's key, workflow, state and reason, in order.
    fn tasks(&self) -> Vec<(String, String, String, String)> {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.prepare("SELECT key, workflow, state, coalesce(reason, '-') FROM tasks ORDER BY id")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    /// The outcome and reason of the task request with key `key`.
    fn routed(&self, key: &str) -> (String, String) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.query_row(
            "SELECT outcome, coalesce(reason, '-') FROM inbox
             WHERE type = 'factory.task.requested' AND json_extract(data, '$.key') = ?1
             ORDER BY seq DESC LIMIT 1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    }

    /// Ends the task of `key` as `state`, as its workflow would.
    fn end(&self, key: &str, state: &str) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute(
            "UPDATE tasks SET state = ?2, changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             WHERE key = ?1",
            [key, state],
        )
        .unwrap();
    }

    /// The outcome and reason of the request `id` here.
    fn outcome(&self, id: &str) -> (String, String) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.query_row(
            "SELECT outcome, coalesce(reason, '-') FROM inbox WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    }

    /// The desk's report lines here, oldest first.
    fn lines(&self) -> Vec<String> {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.prepare(
            "SELECT json_extract(data, '$.line') FROM inbox WHERE type = 'priory.report'
             ORDER BY seq",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    fn requests(&self) -> usize {
        let bus = Bus::open(&self.bus).unwrap();
        let query = MessageQuery {
            output: Some("factory.intake".into()),
            limit: 1000,
            ..MessageQuery::default()
        };
        bus.messages(&query)
            .unwrap()
            .iter()
            .filter(|stored| stored.message.kind == "factory.task.requested")
            .count()
    }

    fn publish(&self, message: &Message) {
        Bus::open(&self.bus)
            .unwrap()
            .publish("factory.intake", message)
            .unwrap();
    }
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A Linear trigger's task request for `workflow` about `ENG-7`, as the intake publishes it.
fn triggered(workflow: &str) -> Message {
    let data = json!({
        "workflow": workflow,
        "key": "linear:ENG-7",
        "band": null,
        "lane": null,
        "trigger": "linear",
        "source": "source",
        "subjects": ["linear:ENG-7"],
    });
    Message::new("factory.task.requested", data).subject("linear:ENG-7")
}

#[test]
fn a_request_about_an_issue_another_workflows_task_holds_is_refused_and_names_the_task() {
    let desktop = Machine::new("refused", "desktop", &[], None);
    succeeded(&desktop.request("groom", "groom-7", &[]));
    desktop.daemon();
    let published = desktop.requests();

    let refused = desktop.request("implement", "ENG-7", &[]);

    assert!(!refused.status.success(), "{refused:?}");
    assert_eq!(
        stderr(&refused).trim(),
        "priory request: linear:ENG-7 is held by task 1 (cli:groom-7) of workflow groom, at step \
         groom, so nothing was requested; pass --alongside to start the implement task too"
    );
    assert_eq!(desktop.requests(), published);
    desktop.daemon();
    assert_eq!(desktop.tasks().len(), 1, "{:?}", desktop.tasks());
}

#[test]
fn alongside_starts_the_task_and_a_request_of_the_same_workflow_still_joins() {
    let desktop = Machine::new("alongside", "desktop", &[], None);
    succeeded(&desktop.request("groom", "groom-7", &[]));
    desktop.daemon();

    succeeded(&desktop.request("groom", "ENG-7", &[]));
    succeeded(&desktop.request("implement", "build-7", &["--alongside"]));
    desktop.daemon();

    assert_eq!(
        desktop.routed("cli:ENG-7").1,
        "joined: linear:ENG-7 is active as cli:groom-7"
    );
    let tasks: Vec<_> = desktop
        .tasks()
        .into_iter()
        .map(|(key, workflow, state, _)| (key, workflow, state))
        .collect();
    assert_eq!(
        tasks,
        [
            ("cli:groom-7".into(), "groom".into(), "queued".into()),
            ("cli:build-7".into(), "implement".into(), "queued".into()),
        ]
    );
}

#[test]
fn a_holder_on_another_runner_refuses_a_request_and_skips_a_triggers_on_every_runner() {
    let runners = ["desktop", "server"];
    let server = Machine::new("remote", "server", &runners, None);
    let desktop = Machine::new("remote", "desktop", &runners, Some(&server));
    succeeded(&server.request("groom", "groom-7", &[]));
    for _ in 0..3 {
        server.daemon();
    }
    assert_eq!(server.tasks().len(), 1, "{:?}", server.tasks());
    desktop.daemon();

    let refused = desktop.request("implement", "ENG-7", &[]);
    assert!(!refused.status.success(), "{refused:?}");
    let said = stderr(&refused);
    assert!(
        said.contains("linear:ENG-7 is held by task cli:groom-7 of workflow groom")
            && said.contains("on runner server"),
        "{said}"
    );

    let trigger = triggered("implement");
    desktop.publish(&trigger);
    desktop.daemon();
    server.daemon();
    let skipped = (
        "skipped".to_owned(),
        "skipped: linear:ENG-7 is held by cli:groom-7 in workflow groom".to_owned(),
    );
    for machine in [&desktop, &server] {
        assert_eq!(machine.outcome(&trigger.id.to_string()), skipped);
        let lines = machine.lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].starts_with(
                "Skipped the implement request of trigger linear for linear:ENG-7: linear:ENG-7 \
                 is held by task "
            ),
            "{lines:?}"
        );
    }
    assert!(desktop.tasks().is_empty(), "{:?}", desktop.tasks());
    assert_eq!(server.tasks().len(), 1, "{:?}", server.tasks());
}

#[test]
fn a_request_of_a_workflow_with_an_active_task_joins_it_while_another_workflow_holds_the_issue() {
    let desktop = Machine::new("joins", "desktop", &[], None);
    succeeded(&desktop.request("groom", "groom-7", &[]));
    desktop.daemon();
    succeeded(&desktop.request("implement", "build-7", &["--alongside"]));
    desktop.daemon();

    succeeded(&desktop.request("implement", "more-7", &[]));
    desktop.daemon();

    assert_eq!(
        desktop.routed("cli:more-7").1,
        "joined: linear:ENG-7 is active as cli:build-7"
    );
    assert_eq!(desktop.tasks().len(), 2, "{:?}", desktop.tasks());
}

/// A factory with no runners configured whose trigger requested `implement` about `ENG-7` while the `groom`
/// task `cli:groom-7` held it, then whose groom task ended `state`.
fn skipped_then_ended(test: &str, state: &str) -> (Machine, Message) {
    let desktop = Machine::new(test, "desktop", &[], None);
    succeeded(&desktop.request("groom", "groom-7", &[]));
    desktop.daemon();
    let trigger = triggered("implement");
    desktop.publish(&trigger);
    desktop.daemon();
    assert_eq!(
        desktop.outcome(&trigger.id.to_string()),
        (
            "skipped".to_owned(),
            "skipped: linear:ENG-7 is held by cli:groom-7 in workflow groom".to_owned()
        )
    );
    assert_eq!(
        desktop.lines(),
        [
            "Skipped the implement request of trigger linear for linear:ENG-7: linear:ENG-7 is held \
          by task 1 (cli:groom-7) of workflow groom, at step groom. It runs if that task fails or \
          is dropped."
        ]
    );
    desktop.end("cli:groom-7", state);
    desktop.daemon();
    (desktop, trigger)
}

#[test]
fn a_skipped_trigger_request_runs_once_its_holder_fails_or_is_dropped() {
    for state in ["failed", "dropped"] {
        let (desktop, trigger) = skipped_then_ended(&format!("reoffered-{state}"), state);

        assert_eq!(
            desktop.outcome(&trigger.id.to_string()),
            ("created".to_owned(), "-".to_owned()),
            "{state}"
        );
        let implement: Vec<_> = desktop
            .tasks()
            .into_iter()
            .filter(|(_, workflow, task, _)| workflow == "implement" && task == "queued")
            .map(|(key, ..)| key)
            .collect();
        assert_eq!(implement, ["linear:ENG-7"], "{state}");
    }
}

#[test]
fn a_skipped_trigger_request_stays_skipped_once_its_holder_is_done() {
    let (desktop, trigger) = skipped_then_ended("kept-skipped", "done");

    assert_eq!(desktop.outcome(&trigger.id.to_string()).0, "skipped");
    assert!(
        desktop
            .tasks()
            .iter()
            .all(|(_, workflow, state, _)| workflow != "implement" || state == "dropped"),
        "{:?}",
        desktop.tasks()
    );
}

#[test]
fn a_skipped_trigger_request_runs_on_one_runner_once_its_holder_on_another_fails() {
    let runners = ["desktop", "server"];
    let server = Machine::new("reoffered-remote", "server", &runners, None);
    let desktop = Machine::new("reoffered-remote", "desktop", &runners, Some(&server));
    succeeded(&server.request("groom", "groom-7", &[]));
    for _ in 0..3 {
        server.daemon();
    }
    let trigger = triggered("implement");
    desktop.publish(&trigger);
    desktop.daemon();
    assert_eq!(desktop.outcome(&trigger.id.to_string()).0, "skipped");

    // The groom task fails on the server, which says so on the log.
    let ended = json!({
        "key": "cli:groom-7",
        "runner": "server",
        "hold": "ended",
        "generation": 2,
        "outcome": "failed",
        "by": "groom/groom",
        "changed": herdr_bus::Timestamp::now().to_string(),
    });
    desktop.publish(&Message::new("priory.task.held", ended).subject("cli:groom-7"));
    for _ in 0..3 {
        desktop.daemon();
    }

    let implement: Vec<_> = desktop
        .tasks()
        .into_iter()
        .filter(|(_, workflow, state, _)| workflow == "implement" && state == "queued")
        .map(|(key, ..)| key)
        .collect();
    assert_eq!(
        implement,
        ["linear:ENG-7"],
        "{:?}",
        desktop.outcome(&trigger.id.to_string())
    );
}

#[test]
fn a_request_with_no_state_file_creates_none() {
    let desktop = Machine::new("no-state", "desktop", &[], None);

    succeeded(&desktop.request("implement", "ENG-7", &[]));

    assert!(!desktop.dir.join("priory.db").exists());
}
