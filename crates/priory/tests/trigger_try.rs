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

const OPEN_PULLS: &str = "graphql -F";

/// A trigger on the comments people write on `sam`'s pull requests.
const COMMENTS: &str = r#"
source = "github"
repo = "owner/repo"
on = "pull_request.comment"
filter = { author = "sam" }
workflow = "file"
key = "pull_request.number"
"#;

/// A trigger on the reviews `sam` submits on their own pull requests.
const REVIEWS: &str = r#"
source = "github"
repo = "owner/repo"
on = "pull_request_review.submitted"
filter = { author = "sam", commenter = "sam" }
workflow = "file"
key = "pull_request.number"
"#;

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
        self.answers(&[(EVENTS_PATH, events)]);
    }

    /// Makes the fake `gh` answer each `gh api <path>...` from `answers`, and `[]` otherwise.
    fn answers(&self, answers: &[(&str, Value)]) {
        let mut script = String::from("#!/bin/sh\ncase \"$*\" in\n");
        for (index, (path, answer)) in answers.iter().enumerate() {
            let file = self.dir.join(format!("answer-{index}.json"));
            fs::write(&file, answer.to_string()).unwrap();
            script.push_str(&format!("  \"api {path}\"*) cat '{}' ;;\n", file.display()));
        }
        script.push_str("  *) echo '[]' ;;\nesac\n");
        let gh = self.dir.join("bin/gh");
        self.write("bin/gh", &script);
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Makes the fake `gh` answer as `sam`, with pull request 43 by `sam` as the only open one,
    /// and the comments of each review in `threads`.
    fn answer_pull(&self, pull: Value, threads: &[(u64, Value)]) {
        let paths: Vec<String> = threads
            .iter()
            .map(|(id, _)| format!("repos/owner/repo/pulls/43/reviews/{id}/comments?per_page=100"))
            .collect();
        let open = json!({ "data": { "repository": { "pullRequests": { "nodes": [pull] } } } });
        let mut answers = vec![("user", json!({ "login": "sam" })), (OPEN_PULLS, open)];
        let threads = threads.iter().map(|(_, thread)| thread.clone());
        answers.extend(paths.iter().map(String::as_str).zip(threads));
        self.answers(&answers);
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

    /// Waits until task `id` exists, and returns it.
    fn created(&self, id: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let output = self.priory(&["task", id, "--json"]);
            if output.status.success() {
                return serde_json::from_slice(&output.stdout).unwrap();
            }
            let log = fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default();
            let tasks = self.priory(&["tasks", "--all", "--json"]);
            let tasks = String::from_utf8_lossy(&tasks.stdout);
            assert!(Instant::now() < deadline, "{tasks}\n{log}");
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

/// Open pull request 43 by `sam`, with `comments` and `reviews` as the GraphQL query returns them.
fn pull(comments: Value, reviews: Value) -> Value {
    json!({
        "number": 43,
        "headRefName": "feature",
        "headRefOid": "abc123",
        "baseRefName": "main",
        "merged": false,
        "state": "OPEN",
        "updatedAt": "2999-01-01T00:00:00Z",
        "author": { "login": "sam" },
        "comments": { "nodes": comments },
        "reviews": { "nodes": reviews },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": {
            "totalCount": 0, "nodes": []
        } } } }] }
    })
}

/// A conversation comment by `ana` on pull request 43, written at `at`.
fn comment(id: u64, at: &str) -> Value {
    json!({
        "databaseId": id,
        "body": "Why this name?",
        "url": format!("https://github.com/owner/repo/pull/43#issuecomment-{id}"),
        "createdAt": at,
        "author": { "login": "ana", "__typename": "User" },
        "authorAssociation": "MEMBER"
    })
}

/// A COMMENTED review by `sam`, the login `gh` runs as, submitted at `at`.
fn review(id: u64, body: &str, at: &str) -> Value {
    json!({
        "databaseId": id,
        "state": "COMMENTED",
        "body": body,
        "submittedAt": at,
        "url": format!("https://github.com/owner/repo/pull/43#pullrequestreview-{id}"),
        "commit": { "oid": "abc123" },
        "author": { "login": "sam", "__typename": "User" },
        "authorAssociation": "OWNER"
    })
}

/// A thread reply by `sam` that holds the agent comment marker.
fn agent_reply(id: u64) -> Value {
    json!({
        "id": id,
        "body": "Fixed in abc123.\n\n<!-- agent-comment -->",
        "html_url": format!("https://github.com/owner/repo/pull/43#discussion_r{id}"),
        "created_at": "2026-11-17T12:10:00Z",
        "path": "src/lib.rs",
        "line": 12,
        "in_reply_to_id": 801,
        "pull_request_url": "https://api.github.com/repos/owner/repo/pulls/43",
        "user": { "login": "sam", "type": "User" }
    })
}

/// The GitHub id of the event the trial copied.
fn tried_id(setup: &Setup) -> Value {
    let published = setup.published();
    let trial = published
        .iter()
        .find(|stored| stored.message.data["trial"] == true)
        .expect("a trial copy");
    trial.message.data["github_id"].clone()
}

/// A setup whose first poll of `owner/repo` saw no pull request, with trigger `name` from `toml`.
fn pull_setup(name: &str, trigger: &str, toml: &str) -> Setup {
    let setup = Setup::new(name);
    setup.write(&format!("factory/triggers/{trigger}.toml"), toml);
    setup.answers(&[
        (EVENTS_PATH, json!([labeled(100, 41, "bug")])),
        ("user", json!({ "login": "sam" })),
    ]);
    succeeded(&setup.priory(&["intake", "--once", &setup.factory()]));
    setup
}

#[test]
fn a_cancelled_trial_leaves_later_comments_to_start_a_real_task() {
    let mut setup = pull_setup("cancelled", "my-prs", COMMENTS);
    let first = comment(701, "2026-11-17T12:00:00Z");
    setup.answer_pull(pull(json!([first]), json!([])), &[]);
    assert_eq!(
        stdout(&setup.try_trigger("my-prs")),
        "requested github:owner/repo#43, staged\n"
    );
    setup.start();
    setup.created("1");
    setup.until("1", "blocked");
    succeeded(&setup.priory(&["cancel", "1"]));
    setup.until("1", "dropped");

    let second = comment(702, "2026-11-17T12:05:00Z");
    setup.answer_pull(pull(json!([first, second]), json!([])), &[]);
    succeeded(&setup.priory(&["intake", "--once", &setup.factory()]));

    let real = setup.created("2");
    assert!(real.to_string().contains("github:owner/repo#43"), "{real}");
}

#[test]
fn try_skips_a_comment_the_intake_already_published() {
    let setup = pull_setup("published", "my-prs", COMMENTS);
    let first = comment(701, "2026-11-17T12:00:00Z");
    setup.answer_pull(pull(json!([first]), json!([])), &[]);
    succeeded(&setup.priory(&["intake", "--once", &setup.factory()]));
    let second = comment(702, "2026-11-17T12:05:00Z");
    setup.answer_pull(pull(json!([first, second]), json!([])), &[]);

    succeeded(&setup.try_trigger("my-prs"));

    assert_eq!(tried_id(&setup), 702);
}

#[test]
fn try_skips_an_agents_review_that_wraps_its_thread_comments() {
    let setup = pull_setup("wrapper", "my-reviews", REVIEWS);
    let reviews = json!([
        review(501, "", "2026-11-17T12:10:00Z"),
        review(502, "One thing.", "2026-11-17T12:20:00Z"),
    ]);
    setup.answer_pull(
        pull(json!([]), reviews),
        &[(501, json!([agent_reply(811)]))],
    );

    succeeded(&setup.try_trigger("my-reviews"));

    assert_eq!(tried_id(&setup), 502);
}

/// Runs `sql` on the setup's bus file, as an older or busier log would hold it.
fn rewrite_bus(setup: &Setup, sql: &str) {
    let db = rusqlite::Connection::open(setup.dir.join("bus.db")).unwrap();
    db.execute_batch(sql).unwrap();
}

#[test]
fn try_skips_a_comment_published_more_than_seven_days_ago() {
    let setup = pull_setup("week-old", "my-prs", COMMENTS);
    let first = comment(701, "2026-11-17T12:00:00Z");
    setup.answer_pull(pull(json!([first]), json!([])), &[]);
    succeeded(&setup.priory(&["intake", "--once", &setup.factory()]));
    rewrite_bus(
        &setup,
        "UPDATE messages SET published = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-8 days')
         WHERE json_extract(data, '$.github_id') = 701",
    );
    let second = comment(702, "2026-11-17T12:05:00Z");
    setup.answer_pull(pull(json!([first, second]), json!([])), &[]);

    succeeded(&setup.try_trigger("my-prs"));

    assert_eq!(tried_id(&setup), 702);
}

#[test]
fn try_skips_a_comment_published_before_the_last_5000_messages() {
    let setup = pull_setup("buried", "my-prs", COMMENTS);
    let first = comment(701, "2026-11-17T12:00:00Z");
    setup.answer_pull(pull(json!([first]), json!([])), &[]);
    succeeded(&setup.priory(&["intake", "--once", &setup.factory()]));
    // Baseline markers of another repository, which neither the trigger nor `published` reads.
    rewrite_bus(
        &setup,
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5001)
         INSERT INTO messages (output, id, type, subject, time, published, data)
         SELECT 'factory.intake', printf('00000000-0000-4000-8000-%012d', i),
                'factory.intake.baseline', 'owner/other filler',
                strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
                json_object('repo', 'owner/other', 'stream', 'filler', 'position', i)
         FROM n",
    );
    let second = comment(702, "2026-11-17T12:05:00Z");
    setup.answer_pull(pull(json!([first, second]), json!([])), &[]);

    succeeded(&setup.try_trigger("my-prs"));

    assert_eq!(tried_id(&setup), 702);
}
