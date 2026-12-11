//! The `pre` script of `triggers/cli.toml`, as `priory request` and `priory add` run it.

#[allow(dead_code)]
mod harness;

mod conform;

use herdr_bus::{Bus, Message, MessageQuery};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Output;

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

const CLI: &str = "source = \"cli\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\n";

struct Setup {
    dir: PathBuf,
}

impl Setup {
    /// A factory whose `triggers/cli.toml` has the `[pre]` table `pre` running `script`, or no
    /// `triggers/cli.toml` without `pre`.
    fn new(name: &str, pre: Option<(&str, &str)>) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("request-pre")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        let mut files = vec![
            ("factory/factory.toml", "name = \"demo\"".to_owned()),
            ("factory/agents/implementer/agent.md", AGENT.to_owned()),
            ("factory/workflows/implement.toml", WORKFLOW.to_owned()),
        ];
        if let Some((table, script)) = pre {
            files.push((
                "factory/triggers/cli.toml",
                format!("{CLI}\n[pre]\n{table}"),
            ));
            files.push(("factory/scripts/pre", script.to_owned()));
        }
        for (path, content) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let script = dir.join("factory/scripts/pre");
        if script.exists() {
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        Setup { dir }
    }

    fn priory(&self, verb: &str, args: &[&str]) -> Output {
        let factory = self.dir.join("factory");
        harness::priory()
            .args([verb, factory.to_str().unwrap()])
            .args(["--workflow", "implement", "--repo", "owner/repo"])
            .args(args)
            .current_dir(&self.dir)
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("USER", "sam")
            .output()
            .unwrap()
    }

    fn request(&self, text: &str) -> Output {
        self.priory("request", &["--key", "docs-1", "--band", "today", text])
    }

    fn add(&self, text: &str) -> Output {
        self.priory("add", &[text])
    }

    fn published(&self) -> Vec<Message> {
        let Ok(bus) = Bus::open(&self.dir.join("bus.db")) else {
            return vec![];
        };
        let query = MessageQuery {
            output: Some("factory.intake".into()),
            limit: 1000,
            ..MessageQuery::default()
        };
        let mut messages = bus.messages(&query).unwrap_or_default();
        messages.reverse();
        messages
            .into_iter()
            .map(|stored| {
                conform::conforms(&serde_json::to_value(&stored.message).unwrap());
                stored.message
            })
            .collect()
    }

    /// The one task request published, after its source event.
    fn task(&self) -> Message {
        let published = self.published();
        let kinds: Vec<_> = published.iter().map(|m| m.kind.as_str()).collect();
        assert_eq!(
            kinds,
            ["priory.task.requested.cli", "factory.task.requested"]
        );
        published[1].clone()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn succeeded(output: &Output) {
    assert!(output.status.success(), "stderr: {}", stderr(output));
}

#[test]
fn without_triggers_cli_toml_a_request_and_an_add_publish_as_before() {
    let setup = Setup::new("none", None);

    succeeded(&setup.request("Fix the docs"));
    assert!(setup.task().data.get("pre").is_none());

    let setup = Setup::new("none-add", None);
    let added = setup.add("Fix the docs");
    succeeded(&added);
    assert!(stderr(&added).is_empty());
    assert!(setup.task().data.get("pre").is_none());
}

#[test]
fn a_script_that_prints_nothing_passes_the_request_unchanged_and_reads_it_on_stdin() {
    let setup = Setup::new(
        "pass",
        Some((
            "argv = [\"scripts/pre\"]\n",
            "#!/bin/sh\ncat > \"$PRIORY_FACTORY/../stdin.json\"\n",
        )),
    );

    succeeded(&setup.request("Fix the docs"));

    let task = setup.task();
    assert_eq!(task.data["key"], "cli:docs-1");
    assert_eq!(task.data["band"], "today");
    assert_eq!(task.data["pre"], json!({ "script": "scripts/pre" }));
    let stdin: Value =
        serde_json::from_str(&fs::read_to_string(setup.dir.join("stdin.json")).unwrap()).unwrap();
    assert_eq!(stdin["event"]["type"], "priory.task.requested.cli");
    assert_eq!(stdin["event"]["data"]["text"], "Fix the docs");
    assert_eq!(
        stdin["request"],
        json!({ "workflow": "implement", "key": "cli:docs-1", "band": "today", "lane": null, "trigger": "cli" })
    );
}

#[test]
fn a_script_rewrites_each_field_it_may_set_and_scopes_its_key_to_cli() {
    let printed = r#"{"title": "Docs", "text": "Fix the README", "context": "Seen twice", "band": "blocker", "lane": "docs/readme", "key": "merged-1"}"#;
    let script = format!("#!/bin/sh\ncat >/dev/null\necho '{printed}'\n");
    let table = ("argv = [\"scripts/pre\"]\n", script.as_str());

    let setup = Setup::new("rewrite", Some(table));
    succeeded(&setup.request("Fix the docs"));
    let task = setup.task();
    for (field, value) in [
        ("title", "Docs"),
        ("text", "Fix the README"),
        ("context", "Seen twice"),
        ("band", "blocker"),
        ("lane", "docs/readme"),
        ("key", "cli:merged-1"),
    ] {
        assert_eq!(task.data[field], value, "{field}");
    }
    assert_eq!(task.subject.as_deref(), Some("cli:merged-1"));
    assert_eq!(
        task.data["pre"]["changed"],
        json!(["title", "text", "context", "band", "lane", "key"])
    );

    let setup = Setup::new("rewrite-add", Some(table));
    let added = setup.add("Fix the docs");
    succeeded(&added);
    assert_eq!(String::from_utf8_lossy(&added.stdout), "cli:merged-1\n");
    let task = setup.task();
    assert_eq!(task.data["key"], "cli:merged-1");
    assert_eq!(task.data["band"], "blocker");
}

#[test]
fn a_script_that_exits_1_drops_the_request_with_its_reason_and_publishes_nothing() {
    let table = (
        "argv = [\"scripts/pre\"]\n",
        "#!/bin/sh\ncat >/dev/null\necho 'not today'\nexit 1\n",
    );

    let setup = Setup::new("drop", Some(table));
    let requested = setup.request("Fix the docs");
    assert_eq!(requested.status.code(), Some(1));
    assert_eq!(
        stderr(&requested),
        "priory request: dropped by scripts/pre: not today\n"
    );
    assert!(setup.published().is_empty());

    let setup = Setup::new("drop-add", Some(table));
    let added = setup.add("Fix the docs");
    assert_eq!(added.status.code(), Some(1));
    assert_eq!(
        stderr(&added),
        "priory add: dropped by scripts/pre: not today\n"
    );
    assert!(added.stdout.is_empty());
    assert!(setup.published().is_empty());
}

#[test]
fn a_failing_script_passes_the_request_with_a_warning_or_drops_it_with_on_error_drop() {
    let script = "#!/bin/sh\ncat >/dev/null\necho boom >&2\nexit 2\n";

    let setup = Setup::new("fail-pass", Some(("argv = [\"scripts/pre\"]\n", script)));
    let requested = setup.request("Fix the docs");
    succeeded(&requested);
    assert!(
        stderr(&requested).starts_with("priory request: warning: pre of trigger cli: exit 2: boom"),
        "{}",
        stderr(&requested)
    );
    let task = setup.task();
    assert_eq!(task.data["key"], "cli:docs-1");
    assert!(
        task.data["pre"]["failed"]
            .as_str()
            .unwrap()
            .starts_with("exit 2: boom")
    );

    let table = "argv = [\"scripts/pre\"]\non_error = \"drop\"\n";
    let setup = Setup::new("fail-drop", Some((table, script)));
    let added = setup.add("Fix the docs");
    assert_eq!(added.status.code(), Some(1));
    assert!(
        stderr(&added)
            .starts_with("priory add: dropped by scripts/pre, which failed: exit 2: boom"),
        "{}",
        stderr(&added)
    );
    assert!(setup.published().is_empty());
}

#[test]
fn two_adds_on_one_day_give_the_script_different_event_ids() {
    let setup = Setup::new(
        "ids",
        Some((
            "argv = [\"scripts/pre\"]\n",
            "#!/bin/sh\ncat > \"$PRIORY_FACTORY/../stdin-$$.json\"\n",
        )),
    );

    let first = setup.add("Fix the docs");
    succeeded(&first);
    let second = setup.add("Fix the docs");
    succeeded(&second);
    assert_ne!(first.stdout, second.stdout);

    let mut ids: Vec<String> = fs::read_dir(&setup.dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains("stdin-"))
        .map(|path| {
            let stdin: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
            stdin["event"]["id"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(ids.len(), 2);
    ids.dedup();
    assert_eq!(ids.len(), 2, "{ids:?}");
}

#[test]
fn the_dry_run_refuses_the_cli_trigger() {
    let setup = Setup::new(
        "dry-run",
        Some(("argv = [\"scripts/pre\"]\n", "#!/bin/sh\ncat >/dev/null\n")),
    );

    let output = harness::priory()
        .args([
            "intake",
            "pre",
            setup.dir.join("factory").to_str().unwrap(),
            "cli",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        stderr(&output),
        "priory intake pre: trigger cli has no events to replay: priory add and priory request \
         run its pre script on their own flags; pipe {\"event\": ..., \"request\": ...} to the \
         script to try it\n"
    );
}
