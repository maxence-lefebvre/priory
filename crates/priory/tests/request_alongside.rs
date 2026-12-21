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
        "held: linear:ENG-7 is active as cli:groom-7 in workflow groom".to_owned(),
    );
    for machine in [&desktop, &server] {
        let db = rusqlite::Connection::open(machine.dir.join("priory.db")).unwrap();
        let routed: (String, String) = db
            .query_row(
                "SELECT outcome, coalesce(reason, '-') FROM inbox WHERE id = ?1",
                [trigger.id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(routed, skipped);
    }
    assert!(desktop.tasks().is_empty(), "{:?}", desktop.tasks());
    assert_eq!(server.tasks().len(), 1, "{:?}", server.tasks());
}
