//! The intake reads the checks at the tip of a red pull request's base branch
//! (docs/intake/pull-requests.md#check-runs-on-the-base-branch).

#[allow(dead_code)]
mod harness;

mod conform;

use herdr_bus::{Bus, MessageQuery};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Output;

const TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
key = "issue.number"
band = "today"
"#;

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

const BASE_PATH: &str = "repos/owner/repo/commits/heads/main/check-runs?per_page=100";

/// A factory polling `owner/repo`, and a fake `gh` that logs each call to `gh.log` and answers
/// the open pull requests from `open.json` and the base branch's check runs from `base.json`.
struct Setup {
    dir: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("branch-checks")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        let files = [
            ("factory/factory.toml", "name = \"demo\""),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
            ("factory/triggers/agent-label.toml", TRIGGER),
        ];
        for (path, content) in files {
            write(&dir.join(path), content);
        }
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{dir}/gh.log'\ncase \"$*\" in\n  \
             \"api graphql -F\"*) cat '{dir}/open.json' 2>/dev/null || echo '{{}}' ;;\n  \
             \"api {BASE_PATH}&page=2\"*) cat '{dir}/base2.json' ;;\n  \
             \"api {BASE_PATH}\"*) cat '{dir}/base.json' ;;\n  \
             *) echo '[]' ;;\nesac\n",
            dir = dir.display()
        );
        let gh = dir.join("bin/gh");
        write(&gh, &script);
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
        let setup = Setup { dir };
        succeeded(&setup.intake());
        setup
    }

    /// Makes the one open pull request, #43 into `main`, have a check `test` of `conclusion`.
    fn pull(&self, conclusion: &str) {
        let pull = json!({
            "number": 43,
            "headRefName": "feature",
            "headRefOid": "abc123",
            "baseRefName": "main",
            "merged": false,
            "state": "OPEN",
            "updatedAt": "2999-01-01T00:00:00Z",
            "reviews": { "nodes": [] },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": {
                "totalCount": 1,
                "nodes": [{
                    "__typename": "CheckRun",
                    "databaseId": 601,
                    "name": "test",
                    "status": "COMPLETED",
                    "conclusion": conclusion,
                    "completedAt": "2026-11-17T12:05:00Z",
                    "url": "https://github.com/owner/repo/runs/601",
                    "checkSuite": { "app": { "slug": "github-actions" } }
                }]
            } } } }] }
        });
        let open = json!({ "data": { "repository": { "pullRequests": { "nodes": [pull] } } } });
        write(&self.dir.join("open.json"), &open.to_string());
    }

    /// Makes the tip `sha` of `main` hold the runs `runs`, each a name, a status and a conclusion.
    /// A failed run's output title is `<name> broke`.
    fn base(&self, sha: &str, runs: &[(&str, &str, Option<&str>)]) {
        let runs = base_runs(sha, runs);
        let answer = json!({ "total_count": runs.len(), "check_runs": runs });
        write(&self.dir.join("base.json"), &answer.to_string());
    }

    /// Makes the tip `sha` of `main` answer `first` on its first page and `second` on its second,
    /// with a `total_count` of `total`.
    fn base_pages(
        &self,
        sha: &str,
        total: usize,
        first: &[(&str, &str, Option<&str>)],
        second: &[(&str, &str, Option<&str>)],
    ) {
        let page = |runs: &[(&str, &str, Option<&str>)], from: usize| {
            let runs: Vec<Value> = base_runs(sha, runs)
                .into_iter()
                .enumerate()
                .map(|(at, mut run)| {
                    run["id"] = json!(900 + from + at);
                    run
                })
                .collect();
            json!({ "total_count": total, "check_runs": runs }).to_string()
        };
        write(&self.dir.join("base.json"), &page(first, 0));
        write(&self.dir.join("base2.json"), &page(second, first.len()));
    }

    fn intake(&self) -> Output {
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        harness::priory()
            .args(["intake", "--once"])
            .arg(self.dir.join("factory"))
            .env("PATH", path)
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .output()
            .unwrap()
    }

    /// The published `github.branch.check_runs` events, oldest first, each checked against its
    /// schema.
    fn snapshots(&self) -> Vec<Value> {
        let bus = Bus::open(&self.dir.join("bus.db")).unwrap();
        let mut messages = bus
            .messages(&MessageQuery {
                output: Some("factory.intake".into()),
                limit: 1000,
                ..MessageQuery::default()
            })
            .unwrap();
        messages.reverse();
        messages
            .into_iter()
            .map(|stored| serde_json::to_value(&stored.message).unwrap())
            .filter(|message| message["type"] == "github.branch.check_runs")
            .inspect(conform::conforms)
            .collect()
    }

    /// How many times the intake read the base branch's check runs.
    fn base_reads(&self) -> usize {
        let log = fs::read_to_string(self.dir.join("gh.log")).unwrap_or_default();
        log.lines().filter(|line| line.contains(BASE_PATH)).count()
    }
}

fn base_runs(sha: &str, runs: &[(&str, &str, Option<&str>)]) -> Vec<Value> {
    runs.iter()
        .enumerate()
        .map(|(id, (name, status, conclusion))| {
            let mut run = json!({ "id": 900 + id, "name": name, "head_sha": sha, "status": status,
                    "conclusion": conclusion, "completed_at": "2026-11-17T12:00:00Z",
                    "html_url": format!("https://github.com/owner/repo/runs/{}", 900 + id),
                    "app": { "slug": "github-actions" } });
            if *conclusion == Some("failure") {
                run["output"] = json!({ "title": format!("{name} broke") });
            }
            run
        })
        .collect()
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

#[test]
fn a_red_pull_request_reads_its_base_and_publishes_each_new_state_once() {
    let setup = Setup::new("red");
    setup.pull("FAILURE");
    setup.base(
        "m1",
        &[
            ("test", "completed", Some("failure")),
            ("lint", "in_progress", None),
            ("build", "completed", Some("success")),
        ],
    );

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    assert_eq!(setup.base_reads(), 2);
    let snapshots = setup.snapshots();
    assert_eq!(snapshots.len(), 1, "an unchanged tip publishes once");
    assert_eq!(snapshots[0]["subject"], "owner/repo@main");
    let mut data = snapshots[0]["data"].clone();
    data.as_object_mut().unwrap().remove("time");
    assert_eq!(
        data,
        json!({
            "repo": "owner/repo",
            "branch": "main",
            "head_sha": "m1",
            "url": "https://github.com/owner/repo/commit/m1",
            "red": ["test"],
            "pending": ["lint"],
            "passed": ["build"],
            "errors": { "test": "test broke" },
            "baseline": false,
            "triggers": []
        })
    );

    setup.base(
        "m2",
        &[
            ("test", "completed", Some("success")),
            ("lint", "completed", Some("success")),
        ],
    );
    succeeded(&setup.intake());

    let snapshots = setup.snapshots();
    assert_eq!(snapshots.len(), 2);
    assert_eq!(snapshots[1]["data"]["head_sha"], "m2");
    assert_eq!(snapshots[1]["data"]["red"], json!([]));
}

#[test]
fn a_green_pull_request_reads_no_base() {
    let setup = Setup::new("green");
    setup.pull("SUCCESS");
    setup.base("m1", &[("test", "completed", Some("failure"))]);

    succeeded(&setup.intake());

    assert_eq!(setup.base_reads(), 0);
    assert!(setup.snapshots().is_empty());
}

#[test]
fn a_cancelled_run_at_the_tip_is_red() {
    let setup = Setup::new("cancelled");
    setup.pull("FAILURE");
    setup.base("m1", &[("test", "completed", Some("cancelled"))]);

    succeeded(&setup.intake());

    let snapshots = setup.snapshots();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0]["data"]["red"], json!(["test"]));
    assert_eq!(snapshots[0]["data"]["pending"], json!([]));
}

#[test]
fn a_tip_with_more_runs_than_a_page_reads_every_page() {
    let setup = Setup::new("pages");
    setup.pull("FAILURE");
    let names: Vec<String> = (0..150).map(|at| format!("job-{at:03}")).collect();
    let runs: Vec<(&str, &str, Option<&str>)> = names
        .iter()
        .map(|name| (name.as_str(), "completed", Some("success")))
        .collect();
    let mut second = runs[100..].to_vec();
    second[49] = ("test", "completed", Some("failure"));
    setup.base_pages("m1", 150, &runs[..100], &second);

    succeeded(&setup.intake());

    let snapshots = setup.snapshots();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0]["data"]["red"], json!(["test"]));
    assert_eq!(
        snapshots[0]["data"]["passed"].as_array().unwrap().len(),
        149
    );
}

#[test]
fn a_read_short_of_the_total_publishes_nothing() {
    let setup = Setup::new("short");
    setup.pull("FAILURE");
    setup.base_pages("m1", 150, &[("test", "completed", Some("failure"))], &[]);

    succeeded(&setup.intake());

    assert!(setup.snapshots().is_empty(), "{:?}", setup.snapshots());
}
