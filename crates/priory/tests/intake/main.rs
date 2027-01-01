#[allow(dead_code)]
#[path = "../harness/mod.rs"]
mod harness;

#[path = "../conform/mod.rs"]
mod conform;

use herdr_bus::{Bus, Message, MessageQuery, Stored};
use serde_json::json;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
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

const TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
key = "issue.number"
band = "today"
"#;

const EVENTS_PATH: &str = "repos/owner/repo/issues/events?per_page=100&page=1";
const ISSUES_PATH: &str =
    "repos/owner/repo/issues?state=all&sort=created&direction=desc&per_page=100&page=1";

/// A factory, a fake `gh` that answers each `gh api <path>` from `answers`, and a bus file.
struct Setup {
    dir: PathBuf,
}

impl Setup {
    fn new(name: &str, answers: &[(&str, serde_json::Value)]) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("intake")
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
        let setup = Setup { dir };
        setup.answer(answers);
        setup
    }

    /// Makes the fake `gh` answer each `gh api <path>...` from `answers`, and `[]` otherwise.
    fn answer(&self, answers: &[(&str, serde_json::Value)]) {
        let mut script = String::from("#!/bin/sh\ncase \"$*\" in\n");
        for (path, answer) in answers {
            let file = self.dir.join(format!("answer-{}.json", script.len()));
            write(&file, &answer.to_string());
            script.push_str(&format!("  \"api {path}\"*) cat '{}' ;;\n", file.display()));
        }
        script.push_str("  *) echo '[]' ;;\nesac\n");
        Setup::fake_gh(&self.dir, &script);
    }

    /// A first poll of `owner/repo`, which only records where polling stands.
    fn baseline(name: &str) -> Self {
        let setup = Setup::new(name, &[(EVENTS_PATH, json!([labeled(100, 41, "bug")]))]);
        succeeded(&setup.intake());
        setup
    }

    fn fake_gh(dir: &Path, script: &str) {
        let gh = dir.join("bin/gh");
        write(&gh, script);
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn intake(&self) -> Output {
        self.command().env("LINEAR_API_KEY", KEY).output().unwrap()
    }

    /// Runs `priory intake --once` with the clock set to `now`.
    fn intake_at(&self, now: &str) -> Output {
        self.command().env("PRIORY_NOW", now).output().unwrap()
    }

    fn command(&self) -> Command {
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        let mut command = harness::priory();
        command
            .args(["intake", "--once"])
            .arg(self.dir.join("factory"))
            .env("PATH", path)
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"));
        command
    }

    /// The source events and task requests on `factory.intake`, oldest first.
    fn published(&self) -> Vec<Stored> {
        let mut messages = self.output();
        messages.retain(|m| m.message.kind != "factory.intake.baseline");
        messages
    }

    /// Everything on `factory.intake`, oldest first, each checked against its schema.
    fn output(&self) -> Vec<Stored> {
        let bus = Bus::open(&self.dir.join("bus.db")).unwrap();
        let mut messages = bus
            .messages(&MessageQuery {
                output: Some("factory.intake".into()),
                limit: 1000,
                ..MessageQuery::default()
            })
            .unwrap();
        messages.reverse();
        for stored in &messages {
            conform::conforms(&serde_json::to_value(&stored.message).unwrap());
        }
        messages
    }
}

fn write(file: &Path, content: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

fn labeled(id: u64, number: u64, label: &str) -> serde_json::Value {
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

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn kinds(published: &[Stored]) -> Vec<&str> {
    published.iter().map(|m| m.message.kind.as_str()).collect()
}

impl Setup {
    /// `priory desk --json` on the intake's state file.
    fn desk(&self) -> serde_json::Value {
        let output = harness::priory()
            .args(["desk", "--json"])
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .output()
            .unwrap();
        succeeded(&output);
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

/// The `what` of each report item on `desk`.
fn reports(desk: &serde_json::Value) -> Vec<String> {
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "report")
        .map(|item| item["what"].as_str().unwrap().to_owned())
        .collect()
}

/// This machine's host name, which names its intake on the desk.
fn host() -> String {
    fs::read_to_string("/proc/sys/kernel/hostname")
        .unwrap()
        .trim()
        .to_owned()
}

/// `PRIORY_NOW` for a poll `minutes` before the real time, so the desk's 5-minute check still sees
/// the last poll as recent.
fn minutes_ago(minutes: i64) -> String {
    let now = herdr_bus::Timestamp::now().as_second() - minutes * 60;
    herdr_bus::Timestamp::from_second(now).unwrap().to_string()
}

impl Setup {
    /// Makes the fake `gh` fail its first `failures` calls whose arguments start with `api
    /// {path}` with `stderr`, then answer every call from `answers`. `calls-{path}` counts them.
    fn fail_first(
        &self,
        path: &str,
        failures: u32,
        stderr: &str,
        answers: &[(&str, serde_json::Value)],
    ) {
        self.answer(answers);
        self.count(path, failures, stderr);
    }

    /// Does what `fail_first` does to the fake `gh` that already answers.
    fn count(&self, path: &str, failures: u32, stderr: &str) {
        let gh = self.dir.join("bin/gh");
        let answering = fs::read_to_string(&gh).unwrap();
        let count = self.dir.join(format!("calls-{}", path.replace('/', "-")));
        let script = answering.replacen(
            "#!/bin/sh\n",
            &format!(
                "#!/bin/sh\ncase \"$*\" in\n  \"api {path}\"*)\n    n=$(($(cat '{count}' 2>/dev/null || echo 0) + 1)); echo $n > '{count}'\n    if [ $n -le {failures} ]; then echo '{stderr}' >&2; exit 1; fi ;;\nesac\n",
                count = count.display()
            ),
            1,
        );
        Setup::fake_gh(&self.dir, &script);
    }

    /// How many times the fake `gh` of `fail_first` was called for `path`.
    fn calls(&self, path: &str) -> u32 {
        let count = self.dir.join(format!("calls-{}", path.replace('/', "-")));
        fs::read_to_string(count).map_or(0, |count| count.trim().parse().unwrap())
    }
}

/// A bus holding `source` on `factory.intake`, as a crash would leave it.
fn seed(setup: &Setup, source: &Message) {
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    bus.declare(&herdr_bus::Output::new("factory.intake"))
        .unwrap();
    bus.publish("factory.intake", source).unwrap();
}

/// A `github.issues.labeled` event of issue 42, as the intake publishes it.
fn labeled_source(github_id: u64, baseline: bool, triggers: serde_json::Value) -> Message {
    let url = "https://github.com/owner/repo/issues/42";
    Message::new(
        "github.issues.labeled",
        json!({
            "repo": "owner/repo",
            "issue": 42,
            "title": "Issue 42",
            "url": url,
            "label": "agent",
            "actor": "someone",
            "time": "2026-11-17T10:00:00Z",
            "github_id": github_id,
            "baseline": baseline,
            "triggers": triggers
        }),
    )
    .subject("owner/repo#42")
    .link("issue", url)
}

const OPEN_PULLS: &str = "graphql -F";
const PULLS: &str = "graphql -f";

/// A pull request as `issues` lists it.
fn pull_issue(number: u64) -> serde_json::Value {
    json!({
        "id": 9000 + number,
        "number": number,
        "title": "Add the thing",
        "html_url": format!("https://github.com/owner/repo/pull/{number}"),
        "user": { "login": "dev" },
        "created_at": "2026-11-17T11:00:00Z",
        "pull_request": { "url": format!("https://api.github.com/repos/owner/repo/pulls/{number}") }
    })
}

/// A pull request as the GraphQL queries return it.
fn pull(
    number: u64,
    merged: bool,
    reviews: serde_json::Value,
    checks: serde_json::Value,
) -> serde_json::Value {
    json!({
        "number": number,
        "headRefName": "feature",
        "headRefOid": "abc123",
        "baseRefName": "main",
        "merged": merged,
        "state": if merged { "MERGED" } else { "OPEN" },
        // Within any grace period: a head with no check runs yet publishes nothing.
        "updatedAt": "2999-01-01T00:00:00Z",
        "reviews": { "nodes": reviews },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": {
            "totalCount": checks.as_array().map_or(0, Vec::len),
            "nodes": checks
        } } } }] }
    })
}

/// The answer to the query for the pull requests some events name.
fn pulls(pulls: &[serde_json::Value]) -> serde_json::Value {
    let repository: serde_json::Map<_, _> = pulls
        .iter()
        .map(|pull| (format!("pr{}", pull["number"]), pull.clone()))
        .collect();
    json!({ "data": { "repository": repository } })
}

/// The one page of the query for open pull requests.
fn open_pulls(pulls: &[serde_json::Value]) -> serde_json::Value {
    json!({ "data": { "repository": { "pullRequests": { "nodes": pulls } } } })
}

fn pr_trigger(setup: &Setup, name: &str, toml: &str) {
    write(
        &setup.dir.join(format!("factory/triggers/{name}.toml")),
        &format!(
            "source = \"github\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"pull_request.number\"\n{toml}"
        ),
    );
}

/// An issue event on pull request `number`.
fn pull_event(id: u64, number: u64, name: &str, label: Option<&str>) -> serde_json::Value {
    let mut event = labeled(id, number, label.unwrap_or_default());
    event["event"] = json!(name);
    event["issue"] = pull_issue(number);
    if label.is_none() {
        event["label"] = json!(null);
    }
    event
}

const REVIEW_COMMENTS: &str =
    "repos/owner/repo/pulls/comments?sort=created&direction=desc&per_page=100";

/// A review thread comment as `pulls/comments` lists it, by `login` of GitHub user `type`.
fn review_comment(id: u64, reply_to: Option<u64>, login: &str, kind: &str) -> serde_json::Value {
    json!({
        "id": id,
        "body": "Rename this.\nIt reads better.",
        "html_url": format!("https://github.com/owner/repo/pull/43#discussion_r{id}"),
        "created_at": "2026-11-17T12:10:00Z",
        "path": "src/lib.rs",
        "line": 12,
        "in_reply_to_id": reply_to,
        "pull_request_url": "https://api.github.com/repos/owner/repo/pulls/43",
        "user": { "login": login, "type": kind }
    })
}

/// The task requests on `factory.intake`, as (trigger, key), oldest first.
fn requests(setup: &Setup) -> Vec<(String, String)> {
    setup
        .published()
        .iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .map(|stored| {
            let data = &stored.message.data;
            (
                data["trigger"].as_str().unwrap().to_owned(),
                data["key"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// An RFC 3339 time `seconds` ago.
fn ago(seconds: i64) -> serde_json::Value {
    let now = herdr_bus::Timestamp::now().as_second();
    json!(
        herdr_bus::Timestamp::from_second(now - seconds)
            .unwrap()
            .to_string()
    )
}

fn tasks(setup: &Setup) -> Vec<Message> {
    setup
        .published()
        .into_iter()
        .map(|stored| stored.message)
        .filter(|message| message.kind == "factory.task.requested")
        .collect()
}

const KEY: &str = "lin_api_secret_test_key";

const VIEW_TRIGGER: &str = r#"
source = "linear.view"
view = "6b3c2f9a1d4e"
on = "issue.entered"
workflow = "implement"
key = "issue.identifier"
band = "today"
"#;

/// What the fake Linear answers to each query: the view's issues, updated issues and comments.
#[derive(Default)]
struct Linear {
    view: Vec<serde_json::Value>,
    issues: Vec<serde_json::Value>,
    comments: Vec<serde_json::Value>,
    /// The issues that the updated issues block, as the `Blocked` query reads them by id.
    blocked: Vec<serde_json::Value>,
    /// The issues with a release that completed, as the `Released` query reads them.
    released: Vec<serde_json::Value>,
    /// The view's filter, as Linear reports it.
    filter: serde_json::Value,
}

impl Setup {
    /// A factory with only the Linear triggers `triggers`, and a fake Linear with nothing in it.
    fn linear(name: &str, triggers: &[(&str, &str)]) -> Self {
        let setup = Setup::new(name, &[]);
        fs::remove_file(setup.dir.join("factory/triggers/agent-label.toml")).unwrap();
        for (name, trigger) in triggers {
            write(
                &setup.dir.join(format!("factory/triggers/{name}.toml")),
                trigger,
            );
        }
        setup.answer_linear(&Linear::default());
        setup
    }

    /// Makes the fake `curl` answer Linear's GraphQL queries from `linear`, and record its
    /// arguments and standard input.
    fn answer_linear(&self, linear: &Linear) {
        let page = |name: &str, field: &str, nodes: &[serde_json::Value]| {
            let answer = match field {
                "customView" => {
                    json!({ "data": { "customView": { "filterData": linear.filter, "issues": {
                    "nodes": nodes, "pageInfo": { "hasNextPage": false, "endCursor": null } } } } })
                }
                field => json!({ "data": { field: {
                    "nodes": nodes, "pageInfo": { "hasNextPage": false, "endCursor": null } } } }),
            };
            let file = self.dir.join(format!("linear-{name}.json"));
            write(&file, &answer.to_string());
            file.display().to_string()
        };
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{dir}/curl-args'\ncat >> '{dir}/curl-stdin'\n\
             case \"$*\" in\n  *'query View'*) cat '{view}' ;;\n  *'query Issues'*) cat '{issues}' ;;\n\
             *'query Comments'*) cat '{comments}' ;;\n  *'query Blocked'*) cat '{blocked}' ;;\n\
             *'query Released'*) cat '{released}' ;;\n\
             *'query Described'*) cat '{described}' ;;\n  *) echo 'unexpected query' >&2; exit 2 ;;\nesac\n",
            dir = self.dir.display(),
            view = page("customView", "customView", &linear.view),
            issues = page("issues", "issues", &linear.issues),
            comments = page("comments", "comments", &linear.comments),
            blocked = page("blocked", "issues", &linear.blocked),
            released = page("released", "issues", &linear.released),
            described = page("described", "issues", &linear.view),
        );
        let curl = self.dir.join("bin/curl");
        write(&curl, &script);
        fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Without `LINEAR_API_KEY` in the environment.
    fn intake_without_key(&self) -> Output {
        self.command()
            .env_remove("LINEAR_API_KEY")
            .output()
            .unwrap()
    }
}

fn linear_issue(number: u64) -> serde_json::Value {
    json!({
        "id": format!("issue-{number}"),
        "identifier": format!("ENG-{number}"),
        "title": "Fix the thing",
        "url": format!("https://linear.app/acme/issue/ENG-{number}/fix-the-thing"),
        "createdAt": "2026-11-17T09:00:00.000Z",
        "updatedAt": "2026-11-17T10:00:00.000Z",
        "team": { "key": "ENG" },
        "state": { "name": "Todo" },
        "labels": { "nodes": [{ "name": "agent" }] },
        "creator": { "displayName": "sam" },
        "history": { "nodes": [] },
        "inverseRelations": { "nodes": [], "pageInfo": { "hasNextPage": false } }
    })
}

/// The data of a Linear view event, without its `time`, which is when the intake polled.
fn timeless(message: &Message) -> serde_json::Value {
    let mut data = message.data.clone();
    data.as_object_mut().unwrap().remove("time");
    data
}

fn linear_comment(id: &str, issue: u64, time: &str) -> serde_json::Value {
    json!({
        "id": id,
        "body": "Please also cover the empty case.",
        "url": format!("https://linear.app/acme/issue/ENG-{issue}/fix-the-thing#comment-{id}"),
        "createdAt": time,
        "user": { "displayName": "sam" },
        "issue": linear_issue(issue)
    })
}

impl Setup {
    /// The rows of `priory inbox` after `priory daemon --once` reads the intake's output.
    fn inbox(&self) -> Vec<Vec<String>> {
        let priory = |args: &[&str]| {
            let output = harness::priory()
                .args(args)
                .env("HERDR_BUS_DB", self.dir.join("bus.db"))
                .env("PRIORY_DB", self.dir.join("priory.db"))
                .output()
                .unwrap();
            succeeded(&output);
            String::from_utf8(output.stdout).unwrap()
        };
        priory(&[
            "daemon",
            self.dir.join("factory").to_str().unwrap(),
            "--once",
        ]);
        priory(&["inbox"])
            .lines()
            .skip(1)
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect()
    }
}

const STATE_TRIGGER: &str = r#"
source = "linear"
on = "issue.state_changed"
filter = { team = "ENG", state = "In Progress" }
workflow = "implement"
"#;

fn moved(number: u64, id: &str, to: &str, time: &str) -> serde_json::Value {
    let mut issue = linear_issue(number);
    issue["createdAt"] = json!("2026-11-17T09:00:00.000Z");
    issue["updatedAt"] = json!(time);
    issue["state"] = json!({ "name": to });
    issue["history"] = json!({ "nodes": [{
        "id": id,
        "createdAt": time,
        "fromState": { "name": "Todo" },
        "toState": { "name": to, "type": "started" },
        "actor": { "displayName": "sam" }
    }] });
    issue
}

/// A view marker written before the intake kept filters: no `filter`, and members without
/// `project_id`.
fn legacy_view_marker(setup: &Setup, members: serde_json::Value) {
    let marker = json!({ "stream": "linear.view:6b3c2f9a1d4e", "position": 1, "members": members });
    // The id the intake gives this marker, as docs/intake/envelope.md names it.
    let namespace = uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        b"https://github.com/maxence-lefebvre/priory/intake",
    );
    let name = "factory.intake.baseline:linear.view:6b3c2f9a1d4e:1:null";
    seed(
        setup,
        &Message::new("factory.intake.baseline", marker)
            .id(uuid::Uuid::new_v5(&namespace, name.as_bytes()))
            .subject("linear.view:6b3c2f9a1d4e"),
    );
}

const SLACK_TRIGGER: &str = r#"
source = "slack"
channel = "C0123"
on = "message.posted"
filter = { text = "deploy" }
workflow = "implement"
"#;

impl Setup {
    /// Makes the fake `curl` answer Slack's `auth.test` as bot U0BOT, and the channel's history
    /// with `messages`, newest first as Slack lists them.
    fn answer_slack(&self, messages: &[serde_json::Value]) {
        let auth = self.dir.join("slack-auth.json");
        write(
            &auth,
            &json!({ "ok": true, "user_id": "U0BOT", "bot_id": "B0BOT" }).to_string(),
        );
        let history = self.dir.join("slack-history.json");
        write(
            &history,
            &json!({ "ok": true, "messages": messages, "has_more": false }).to_string(),
        );
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{dir}/curl-args'\ncat >> '{dir}/curl-stdin'\n\
             case \"$*\" in\n  *auth.test*) cat '{auth}' ;;\n  *conversations.history*) cat '{history}' ;;\n\
             *) echo 'unexpected call' >&2; exit 2 ;;\nesac\n",
            dir = self.dir.display(),
            auth = auth.display(),
            history = history.display(),
        );
        let curl = self.dir.join("bin/curl");
        write(&curl, &script);
        fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn slack_intake(&self) -> Output {
        self.command()
            .env("SLACK_BOT_TOKEN", "xoxb-secret-test-token")
            .output()
            .unwrap()
    }
}

const REVIEW_TRIGGER: &str = r#"
source = "github"
on = "pull_request.review_requested"
reviewer = "sam"
workflow = "implement"
band = "today"
"#;

const REVIEW_SEARCH: &str =
    "search/issues?q=is%3Apr+is%3Aopen+user-review-requested%3Asam&per_page=100";

impl Setup {
    /// A factory with only the review request trigger for `sam`, whose first poll found `pulls`.
    fn reviews(name: &str, pulls: &[(&str, u64)]) -> Self {
        let setup = Setup::new(name, &[]);
        fs::remove_file(setup.dir.join("factory/triggers/agent-label.toml")).unwrap();
        write(
            &setup.dir.join("factory/triggers/review.toml"),
            REVIEW_TRIGGER,
        );
        setup.requested(pulls);
        succeeded(&setup.intake());
        setup
    }

    /// Makes the fake `gh` answer the review request search with `pulls`, and the reviews query
    /// with no review from `sam`.
    fn requested(&self, pulls: &[(&str, u64)]) {
        self.requested_after(pulls, &[]);
    }

    /// As `requested`, with `sam`'s reviews submitted at `submitted`.
    fn requested_after(&self, pulls: &[(&str, u64)], submitted: &[&str]) {
        let items: Vec<serde_json::Value> = pulls
            .iter()
            .map(|(repo, number)| {
                json!({
                    "number": number,
                    "title": "Tidy the parser",
                    "html_url": format!("https://github.com/{repo}/pull/{number}"),
                    "repository_url": format!("https://api.github.com/repos/{repo}"),
                    "user": { "login": "alice" },
                    "updated_at": "2026-11-20T09:00:00Z",
                    "pull_request": { "url": format!("https://api.github.com/repos/{repo}/pulls/{number}") }
                })
            })
            .collect();
        let answer =
            json!({ "total_count": items.len(), "incomplete_results": false, "items": items });
        let nodes: Vec<_> = submitted
            .iter()
            .map(|time| json!({ "submittedAt": time }))
            .collect();
        let reviews = json!({ "data": { "repository": { "pullRequest": { "reviews": { "nodes": nodes } } } } });
        self.answer(&[(REVIEW_SEARCH, answer), ("graphql", reviews)]);
    }

    /// The `priory tasks` rows, as key and state.
    fn task_states(&self) -> Vec<[String; 2]> {
        let output = harness::priory()
            .arg("tasks")
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .output()
            .unwrap();
        succeeded(&output);
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .skip(1)
            .map(|line| {
                let cells: Vec<&str> = line.split('\t').collect();
                [cells[1].to_owned(), cells[4].to_owned()]
            })
            .collect()
    }
}

/// One page of a project's issues, with the cursor of the next one.
fn project_page(issues: &[serde_json::Value], next: Option<&str>) -> serde_json::Value {
    json!({ "data": { "project": { "issues": { "nodes": issues,
        "pageInfo": { "hasNextPage": next.is_some(), "endCursor": next } } } } })
}

impl Setup {
    /// Makes the fake `curl` answer the first of `answers` whose text the project query's variables
    /// contain, and fail on a project query none matches or whose answer is none.
    fn answer_project(&self, answers: &[(&str, Option<serde_json::Value>)]) {
        self.answer_linear(&Linear::default());
        let mut cases = String::new();
        for (index, (variables, answer)) in answers.iter().enumerate() {
            let file = self.dir.join(format!("linear-project-{index}.json"));
            let then = match answer {
                Some(answer) => {
                    write(&file, &answer.to_string());
                    format!("cat '{}'", file.display())
                }
                None => "echo 'curl: (22) 500' >&2; exit 22".to_owned(),
            };
            cases.push_str(&format!("  *'query Project'*'{variables}'*) {then} ;;\n"));
        }
        let curl = self.dir.join("bin/curl");
        let script = fs::read_to_string(&curl).unwrap();
        let (head, tail) = script.split_once(" in\n").unwrap();
        write(&curl, &format!("{head} in\n{cases}{tail}"));
        fs::set_permissions(&curl, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A poll of a project that holds `issues`.
    fn poll_project(&self, issues: &[serde_json::Value]) {
        self.answer_project(&[("", Some(project_page(issues, None)))]);
        succeeded(&self.intake());
    }

    /// The keys of the waiting tasks in start order, once the daemon read the intake's output.
    fn queue(&self) -> Vec<String> {
        self.inbox();
        let queue: serde_json::Value =
            serde_json::from_str(&self.priory(&["queue", "--json"])).unwrap();
        queue["waiting"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["key"].as_str().unwrap().replace("linear:", ""))
            .collect()
    }

    /// What `priory ARGS...` prints on this setup's state.
    fn priory(&self, args: &[&str]) -> String {
        let output = harness::priory()
            .args(args)
            .current_dir(self.dir.join("factory"))
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .output()
            .unwrap();
        succeeded(&output);
        String::from_utf8(output.stdout).unwrap()
    }
}

fn stderr(setup: &Setup) -> String {
    fs::read_to_string(setup.dir.join("stderr")).unwrap_or_default()
}

/// The triggers of each task request on `factory.intake`.
fn requested(setup: &Setup) -> Vec<String> {
    setup
        .published()
        .iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .map(|stored| stored.message.data["trigger"].as_str().unwrap().to_owned())
        .collect()
}

mod baselines;
mod checks;
mod comments;
mod deployments;
mod drafts;
mod linear;
mod linear_recovery;
mod linear_refilter;
mod own_reviews;
mod polls;
mod projects;
mod pulls;
mod reload;
mod retries;
mod review_requests;
mod runbooks;
mod schedules;
mod slack;
mod tokens;
