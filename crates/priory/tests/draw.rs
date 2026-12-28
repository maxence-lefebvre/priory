#[allow(dead_code)]
mod harness;

use std::fs;
use std::path::{Path, PathBuf};

const FACTORY: &str = r#"name = "demo""#;

const AGENT: &str = r#"+++
description = "Implements one task."
harness = "claude-code"
+++
# Implementation
"#;

const TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
workflow = "implement"
"#;

const RUNNER: &str = r#"platform = { os = "linux" }"#;

const IMPLEMENT: &str = r#"start = "plan"

[[steps]]
id = "plan"
decides = "model"
agent = "implementer"
prompt = "Plan the change. Grade it red, yellow or green."
effect = "reversible"
next = { red = "approve-plan", yellow = "implement", green = "implement" }

[[steps]]
id = "approve-plan"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
next = { approved = "implement", rejected = "stop" }

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the plan and run the tests."
effect = "reversible"
next = { passed = "approve-pr", failed = "stop" }

[[steps]]
id = "approve-pr"
decides = "human"
effect = "none"
approves = ["open-pr"]
options = ["open", "stop"]
next = { open = "open-pr", stop = "stop" }

[[steps]]
id = "open-pr"
decides = "code"
action = "open-pr"
effect = "irreversible"
next = { opened = "done", failed = "stop" }
"#;

const EXPECTED: &str = r#"flowchart TD
    classDef irreversible stroke:#c00,stroke-width:3px
    subgraph build["Build"]
        n0(["plan<br/>model, reversible"])
        n2(["implement<br/>model, reversible"])
    end
    subgraph review["Review"]
        n1{{"approve-plan<br/>human, none"}}
        n3{{"approve-pr<br/>human, none"}}
    end
    subgraph land["Land"]
        n4["open-pr<br/>code, irreversible ⚠"]:::irreversible
    end
    done((done))
    stop((stop))
    start((start)) --> n0
    n0 -->|"green"| n2
    n0 -->|"red"| n1
    n0 -->|"yellow"| n2
    n1 -->|"approved"| n2
    n1 -->|"rejected"| stop
    n2 -->|"failed"| stop
    n2 -->|"passed"| n3
    n3 -->|"open"| n4
    n3 -->|"stop"| stop
    n3 -.->|approves| n4
    n4 -->|"failed"| stop
    n4 -->|"opened"| done
    linkStyle 11,12 stroke:#555
    linkStyle 1,2,3,6,7 stroke:#06c
    linkStyle 4,5,8,9 stroke:#c60,stroke-width:3px
"#;

fn factory(name: &str, workflow: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("draw")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    for (path, content) in [
        ("factory.toml", FACTORY),
        ("agents/implementer/agent.md", AGENT),
        ("triggers/agent-label.toml", TRIGGER),
        ("workflows/implement.toml", workflow),
        ("runners/desktop.toml", RUNNER),
    ] {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    dir
}

struct Outcome {
    code: i32,
    stdout: String,
    stderr: String,
}

fn draw(dir: &Path, workflow: &str) -> Outcome {
    let output = harness::priory()
        .arg("draw")
        .arg(dir)
        .arg(workflow)
        .output()
        .unwrap();
    Outcome {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

#[test]
fn the_example_workflow_renders_as_a_flowchart() {
    let outcome = draw(&factory("example", IMPLEMENT), "implement");

    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
    assert_eq!(outcome.stdout, EXPECTED);
}

#[test]
fn the_start_step_gets_an_entry_arrow_wherever_it_is_declared() {
    let cycle = r#"start = "second"

[[steps]]
id = "first"
decides = "model"
agent = "implementer"
prompt = "Go."
effect = "reversible"
next = { again = "second", passed = "done" }

[[steps]]
id = "second"
decides = "model"
agent = "implementer"
prompt = "Go."
effect = "reversible"
next = { again = "first" }
"#;
    let outcome = draw(&factory("start", cycle), "implement");

    assert!(outcome.stdout.contains("start((start)) --> n1\n"));
}

#[test]
fn an_outcome_with_syntax_characters_is_quoted_and_literal() {
    let odd = IMPLEMENT
        .replace("approved = ", r#""approved (#1 \"ok\")" = "#)
        .replace(r#""approved","#, r#""approved (#1 \"ok\")","#);
    let outcome = draw(&factory("odd", &odd), "implement");

    assert_eq!(outcome.code, 0);
    assert!(
        outcome
            .stdout
            .contains("n1 -->|\"approved (#35;1 #quot;ok#quot;)\"| n2\n")
    );
}

#[test]
fn an_unknown_workflow_fails_with_its_name() {
    let outcome = draw(&factory("unknown", IMPLEMENT), "ship");

    assert_eq!(outcome.stdout, "");
    assert_eq!(outcome.stderr, "priory draw: unknown workflow `ship`\n");
    assert_eq!(outcome.code, 1);
}

#[test]
fn an_invalid_factory_fails_like_check() {
    let broken = IMPLEMENT.replace("opened = \"done\"", "opened = \"missing\"");
    let outcome = draw(&factory("invalid", &broken), "implement");

    assert_eq!(outcome.stdout, "");
    assert_ne!(outcome.stderr, "");
    assert_eq!(outcome.code, 1);
}

#[test]
fn an_explicit_by_restyles_its_edge() {
    let asleep = IMPLEMENT.replace(
        "next = { passed = \"approve-pr\", failed = \"stop\" }",
        "next = { passed = \"approve-pr\", failed = \"stop\" }\nby = { passed = \"asleep\" }",
    );
    let outcome = draw(&factory("by", &asleep), "implement");

    assert_eq!(outcome.stderr, "");
    assert!(
        outcome
            .stdout
            .contains("    linkStyle 1,2,3,6 stroke:#06c\n")
    );
    assert!(
        outcome
            .stdout
            .ends_with("    linkStyle 7 stroke:#888,stroke-dasharray:4 4\n")
    );
}

#[test]
fn a_debate_step_draws_as_a_model_step_with_both_agents_on_its_second_line() {
    let debate = r#"start = "debate"

[[steps]]
id = "debate"
decides = "model"
effect = "read"
debate = { agents = ["implementer", "skeptic"], rounds = 2, cap = "$3.00" }
prompt = "Daemon or process?"
timeout = "15m"
next = { daemon = "done", process = "stop" }
"#;
    let dir = factory("debate", debate);
    let priced = |agent: &str| {
        AGENT.replace(
            "harness = \"claude-code\"",
            &format!("harness = \"claude-code\"\nmodel = \"m1\"\n# {agent}"),
        )
    };
    fs::write(
        dir.join("agents/implementer/agent.md"),
        priced("implementer"),
    )
    .unwrap();
    fs::create_dir_all(dir.join("agents/skeptic")).unwrap();
    fs::write(dir.join("agents/skeptic/agent.md"), priced("skeptic")).unwrap();
    fs::write(
        dir.join("prices.toml"),
        "[m1]\ninput = 1.0\noutput = 2.0\ncache_read = 0.1\ncache_write = 1.25\n",
    )
    .unwrap();

    let outcome = draw(&dir, "implement");

    assert_eq!(outcome.stderr, "");
    assert!(
        outcome
            .stdout
            .contains("    n0([\"debate<br/>model, read, debate: implementer and skeptic\"])\n"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn since_labels_each_edge_with_its_tasks_and_wrong_share() {
    let dir = factory("since", IMPLEMENT);
    let db = dir.join("priory.db");
    let output = harness::priory()
        .env("PRIORY_DB", &db)
        .args(["tasks", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let ended = |id: &str, task: u8, step: &str, outcome: &str| {
        format!(
            "INSERT INTO trace (id, type, time, event) VALUES ('{id}', 'factory.step.ended',
             strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), '{{\"data\":{{\"task\":\"{task}\",\"workflow\":\"implement\",\"step\":\"{step}\",\"outcome\":\"{outcome}\"}}}}');"
        )
    };
    let labeled = |id: &str, task: u8, label: &str| {
        format!(
            "INSERT INTO trace (id, type, time, event) VALUES ('{id}', 'factory.step.labeled',
             strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), '{{\"data\":{{\"task\":\"{task}\",\"label\":\"{label}\"}}}}');"
        )
    };
    let sql = [
        ended("a", 1, "plan", "green"),
        ended("b", 2, "plan", "green"),
        ended("c", 3, "plan", "red"),
        labeled("d", 1, "commented-wrong"),
        labeled("e", 2, "approved-clean"),
    ]
    .concat();
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(&sql)
        .unwrap();

    let output = harness::priory()
        .env("PRIORY_DB", &db)
        .arg("draw")
        .arg(&dir)
        .args(["implement", "--since", "30 days"])
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(output.status.success(), "{stdout}");
    assert!(
        stdout.contains("n0 -->|\"green<br/>2 tasks, 50% wrong\"| n2\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("n0 -->|\"red<br/>1 task, 0% wrong\"| n1\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("n0 -->|\"yellow<br/>no task\"| n2\n"),
        "{stdout}"
    );
    assert_eq!(draw(&dir, "implement").stdout, EXPECTED);
}
