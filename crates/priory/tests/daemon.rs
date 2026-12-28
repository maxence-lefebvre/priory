#[allow(dead_code)]
mod harness;

use herdr_bus::{Bus, Message, Output};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output as Exit;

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

const OUTPUT: &str = "factory.intake";

/// A factory, a bus file and a Priory state file under the test's own directory.
struct Setup {
    dir: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        Self::with_lanes(name, None)
    }

    fn with_lanes(name: &str, lanes: Option<&str>) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("daemon")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        let files = [
            ("factory/factory.toml", "name = \"demo\""),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
            ("factory/triggers/agent-label.toml", TRIGGER),
        ];
        for (path, content) in files
            .into_iter()
            .chain(lanes.map(|lanes| ("factory/lanes.toml", lanes)))
        {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let setup = Setup { dir };
        setup.bus().declare(&Output::new(OUTPUT)).unwrap();
        setup
    }

    fn bus(&self) -> Bus {
        Bus::open(&self.dir.join("bus.db")).unwrap()
    }

    fn publish(&self, message: &Message) {
        self.bus().publish(OUTPUT, message).unwrap();
    }

    fn priory(&self, args: &[&str]) -> Exit {
        harness::priory()
            .args(args)
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .output()
            .unwrap()
    }

    fn daemon(&self) -> Exit {
        let factory = self.dir.join("factory");
        self.priory(&["daemon", factory.to_str().unwrap(), "--once"])
    }

    /// The rows `priory <verb>` prints, each split on tabs, after its header.
    fn rows(&self, verb: &str) -> Vec<Vec<String>> {
        let output = self.priory(&[verb]);
        succeeded(&output);
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .skip(1)
            .map(|line| line.split('\t').map(str::to_owned).collect())
            .collect()
    }
}

fn succeeded(output: &Exit) {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn labeled(issue: u64) -> Message {
    Message::new(
        "github.issues.labeled",
        json!({
            "repo": "owner/repo",
            "issue": issue,
            "label": "agent",
            "github_id": 100 + issue,
            "baseline": false,
            "triggers": ["agent-label"]
        }),
    )
    .subject(format!("owner/repo#{issue}"))
}

fn requested(source: &Message, issue: u64) -> Message {
    let key = format!("github:owner/repo#{issue}");
    Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement",
            "key": key,
            "band": "today",
            "lane": null,
            "trigger": "agent-label",
            "source": source.id.to_string()
        }),
    )
    .subject(key)
}

fn row(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|cell| (*cell).to_owned()).collect()
}

#[test]
fn a_task_request_creates_one_queued_task_at_its_workflow_start() {
    let setup = Setup::new("create");
    let source = labeled(42);
    setup.publish(&source);
    setup.publish(&requested(&source, 42));

    succeeded(&setup.daemon());

    assert_eq!(
        setup.rows("tasks"),
        [row(&[
            "1",
            "github:owner/repo#42",
            "implement",
            "implement",
            "queued",
            "today",
            "none/misc",
            "-",
            "1",
            "1",
            "-",
            "-",
            "-"
        ])]
    );
    assert_eq!(
        setup.rows("inbox"),
        [
            row(&[
                "1",
                "github.issues.labeled",
                "owner/repo#42",
                "-",
                "ignored",
                "-"
            ]),
            row(&[
                "2",
                "factory.task.requested",
                "github:owner/repo#42",
                "1",
                "created",
                "-"
            ]),
        ]
    );
}

/// The `task` and `outcome` of each inbox entry, oldest first.
fn routes(setup: &Setup) -> Vec<(String, String)> {
    setup
        .rows("inbox")
        .into_iter()
        .map(|row| (row[3].clone(), row[4].clone()))
        .collect()
}

fn route(task: &str, outcome: &str) -> (String, String) {
    (task.to_owned(), outcome.to_owned())
}

#[test]
fn a_second_task_request_for_the_same_key_is_kept_on_the_task() {
    let setup = Setup::new("same-key");
    let first = labeled(42);
    let second = labeled(42);
    for message in [&first, &requested(&first, 42), &second] {
        setup.publish(message);
    }
    let mut again = requested(&second, 42);
    again.data["trigger"] = json!("agent-label-too");
    setup.publish(&again);

    succeeded(&setup.daemon());

    assert_eq!(setup.rows("tasks").len(), 1);
    assert_eq!(
        routes(&setup),
        [
            route("-", "ignored"),
            route("1", "created"),
            route("1", "kept"),
            route("1", "kept")
        ]
    );
}

#[test]
fn a_source_event_is_kept_on_the_task_that_owns_its_key_and_ignored_otherwise() {
    let setup = Setup::new("source-events");
    let source = labeled(42);
    for message in [&source, &requested(&source, 42), &labeled(42), &labeled(43)] {
        setup.publish(message);
    }

    succeeded(&setup.daemon());

    assert_eq!(
        routes(&setup),
        [
            route("-", "ignored"),
            route("1", "created"),
            route("1", "kept"),
            route("-", "ignored")
        ]
    );
}

#[test]
fn a_message_of_an_unknown_type_is_ignored_and_acked() {
    let setup = Setup::new("unknown-type");
    setup.publish(&Message::new(
        "factory.intake.baseline",
        json!({ "repo": "owner/repo", "stream": "github.issues.labeled", "position": 0 }),
    ));

    succeeded(&setup.daemon());

    assert_eq!(routes(&setup), [route("-", "ignored")]);
    let connections = setup.bus().connections().unwrap();
    assert_eq!(connections.len(), 1);
    assert_eq!(connections[0].lag, 0);
}

#[test]
fn a_task_request_for_a_workflow_the_factory_lacks_creates_its_task_with_no_step_and_is_acked() {
    let setup = Setup::new("unknown-workflow");
    let source = labeled(42);
    let mut request = requested(&source, 42);
    request.data["workflow"] = json!("triage");
    setup.publish(&request);
    setup.publish(&requested(&labeled(43), 43));

    succeeded(&setup.daemon());

    let tasks = setup.rows("tasks");
    assert_eq!(
        [&tasks[0][2], &tasks[0][3], &tasks[0][4]],
        ["triage", "", "queued"]
    );
    assert_eq!(tasks[1][3], "implement");
    assert_eq!(setup.bus().connections().unwrap()[0].lag, 0);
}

#[test]
fn a_state_file_that_vanishes_on_exit_is_refused() {
    let setup = Setup::new("memory-db");
    let factory = setup.dir.join("factory");
    for db in ["", ":memory:", "file::memory:"] {
        let output = harness::priory()
            .args(["daemon", factory.to_str().unwrap(), "--once"])
            .env("HERDR_BUS_DB", setup.dir.join("bus.db"))
            .env("PRIORY_DB", db)
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(1), "PRIORY_DB={db:?}");
    }
    assert!(setup.bus().connections().unwrap().is_empty());
}

/// A task request and its source, handled by one `priory daemon --once`.
fn handled(name: &str) -> Setup {
    let setup = Setup::new(name);
    let source = labeled(42);
    setup.publish(&source);
    setup.publish(&requested(&source, 42));
    succeeded(&setup.daemon());
    setup
}

#[test]
fn a_second_run_over_the_same_messages_changes_nothing() {
    let setup = handled("second-run");
    let (inbox, tasks) = (setup.rows("inbox"), setup.rows("tasks"));

    succeeded(&setup.daemon());

    assert_eq!(setup.rows("inbox"), inbox);
    assert_eq!(setup.rows("tasks"), tasks);
}

#[test]
fn once_says_that_queued_tasks_wait_for_a_running_daemon() {
    let setup = Setup::new("once-waits");
    for issue in [42, 43] {
        let source = labeled(issue);
        setup.publish(&source);
        setup.publish(&requested(&source, issue));
    }

    let routed = setup.daemon();

    succeeded(&routed);
    assert_eq!(
        String::from_utf8_lossy(&routed.stdout),
        "2 tasks wait: --once only routes; a running daemon starts them\n"
    );
}

#[test]
fn once_with_no_task_waiting_prints_nothing() {
    let setup = Setup::new("once-quiet");
    setup.publish(&labeled(42));

    let routed = setup.daemon();

    succeeded(&routed);
    assert_eq!(String::from_utf8_lossy(&routed.stdout), "");
}

#[test]
fn the_help_says_that_daemon_once_starts_no_run() {
    let setup = Setup::new("once-usage");

    let help = setup.priory(&["daemon", "--help"]);

    assert!(help.status.success(), "{help:?}");
    let page = String::from_utf8_lossy(&help.stdout);
    assert!(
        page.contains("usage: priory daemon [DIR] [--once]\n"),
        "{page}"
    );
    assert!(
        page.contains(
            "  --once       routes what is pending, grades the tasks a held scorer is due to grade, posts the\n               \
             attention notices that are due, starts no run and exits\n"
        ),
        "{page}"
    );
}

#[test]
fn a_message_handled_but_not_acked_is_not_handled_twice() {
    let setup = handled("not-acked");
    let (inbox, tasks) = (setup.rows("inbox"), setup.rows("tasks"));
    let bus = setup.bus();
    // Dropping the cursor delivers every message again, as a crash between commit and ack does.
    bus.disconnect(bus.connections().unwrap()[0].id).unwrap();
    bus.connect("priory", OUTPUT, herdr_bus::Start::Beginning)
        .unwrap();
    assert_eq!(bus.pull("priory", 10).unwrap().len(), 2);

    succeeded(&setup.daemon());

    assert_eq!(setup.rows("inbox"), inbox);
    assert_eq!(setup.rows("tasks"), tasks);
    assert_eq!(bus.connections().unwrap()[0].lag, 0);
}

#[test]
fn a_factory_with_problems_stops_the_daemon() {
    let setup = Setup::new("problems");
    fs::write(
        setup.dir.join("factory/workflows/implement.toml"),
        "start = \"missing\"\nsteps = []\n",
    )
    .unwrap();

    let output = setup.daemon();

    assert_eq!(output.status.code(), Some(1));
    assert!(!setup.dir.join("priory.db").exists());
}

#[test]
fn a_pull_request_event_is_kept_on_the_task_that_owns_its_key() {
    let setup = Setup::new("pull-request-events");
    let source = labeled(42);
    let check = Message::new(
        "github.check_run.completed",
        json!({
            "repo": "owner/repo",
            "pull_request": 42,
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "name": "test",
            "conclusion": "success",
            "github_id": 601,
            "baseline": false,
            "triggers": []
        }),
    );
    for message in [&source, &requested(&source, 42), &check] {
        setup.publish(message);
    }

    succeeded(&setup.daemon());

    assert_eq!(
        routes(&setup),
        [
            route("-", "ignored"),
            route("1", "created"),
            route("1", "kept")
        ]
    );
}

const LANES: &str = r#"fallback = "{team}/misc"

[[rules]]
key = "github:owner/repo#7"
lane = "3D/mobile"

[[rules]]
key = "github:owner/repo#7"
lane = "FND/later"

[[rules]]
project = "Viewer"
lane = "3D/viewer"

[[rules]]
branch = "*desktop*"
lane = "FND/desktop"
"#;

/// The lane of the one task that `request` creates, once `lanes.toml` holds `LANES`.
fn lane_of(name: &str, lanes: Option<&str>, issue: u64, extra: serde_json::Value) -> String {
    let setup = Setup::with_lanes(name, lanes);
    let source = labeled(issue);
    let mut request = requested(&source, issue);
    request
        .data
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    setup.publish(&source);
    setup.publish(&request);
    succeeded(&setup.daemon());
    setup.rows("tasks")[0][6].clone()
}

#[test]
fn a_trigger_lane_wins_over_a_matching_rule() {
    let lane = lane_of(
        "lane-trigger",
        Some(LANES),
        7,
        json!({ "lane": "OPS/chores" }),
    );

    assert_eq!(lane, "OPS/chores");
}

#[test]
fn a_key_rule_gives_the_task_its_lane() {
    assert_eq!(lane_of("lane-key", Some(LANES), 7, json!({})), "3D/mobile");
}

#[test]
fn the_first_matching_rule_wins_over_a_later_one() {
    let lane = lane_of("lane-first", Some(LANES), 7, json!({ "project": "Viewer" }));

    assert_eq!(lane, "3D/mobile");
}

#[test]
fn a_project_rule_matches_the_project_the_source_event_carries() {
    let lane = lane_of(
        "lane-project",
        Some(LANES),
        8,
        json!({ "project": "Viewer" }),
    );

    assert_eq!(lane, "3D/viewer");
}

#[test]
fn the_fallback_fills_team_from_the_event_and_says_none_without_one() {
    let with = lane_of("lane-team", Some(LANES), 8, json!({ "team": "FND" }));
    let without = lane_of("lane-none", Some(LANES), 8, json!({}));

    assert_eq!((with.as_str(), without.as_str()), ("FND/misc", "none/misc"));
}

#[test]
fn a_task_falls_back_to_team_slash_misc_without_a_lanes_file_or_a_fallback() {
    let absent = lane_of("lane-absent", None, 7, json!({ "team": "FND" }));
    let unmatched = lane_of(
        "lane-unmatched",
        Some("[[rules]]\nkey = \"x\"\nlane = \"A/b\"\n"),
        7,
        json!({}),
    );

    assert_eq!(
        (absent.as_str(), unmatched.as_str()),
        ("FND/misc", "none/misc")
    );
}

#[test]
fn tasks_filtered_by_lane_lists_only_that_lane() {
    let setup = Setup::with_lanes("lane-filter", Some(LANES));
    for issue in [7, 8] {
        let source = labeled(issue);
        setup.publish(&source);
        setup.publish(&requested(&source, issue));
    }
    succeeded(&setup.daemon());

    let output = setup.priory(&["tasks", "--lane", "3D/mobile"]);

    succeeded(&output);
    let text = String::from_utf8(output.stdout).unwrap();
    let keys: Vec<_> = text
        .lines()
        .skip(1)
        .map(|line| line.split('\t').nth(1).unwrap())
        .collect();
    assert_eq!(keys, ["github:owner/repo#7"]);
    assert!(!setup.priory(&["tasks", "--lane"]).status.success());
}

/// A review request event for pull request 42 of `owner/repo`, reviewed by `sam`.
fn review_event(kind: &str) -> Message {
    Message::new(
        kind,
        json!({
            "repo": "owner/repo",
            "pull_request": 42,
            "title": "Tidy the parser",
            "url": "https://github.com/owner/repo/pull/42",
            "author": "alice",
            "since": "2026-11-20T09:00:00Z",
            "reviewer": "sam",
            "reviewed": true,
            "time": "2026-11-20T10:00:00Z",
            "baseline": false,
            "triggers": []
        }),
    )
    .subject("owner/repo#42")
}

#[test]
fn a_review_event_goes_to_the_review_task_over_an_older_task_keyed_by_its_pull_request() {
    let setup = Setup::new("review-over-pull");
    let source = labeled(42);
    let key = "github:owner/repo:pulls/42:review:sam";
    let mut review = requested(&source, 42);
    review.data["key"] = json!(key);
    for message in [&source, &requested(&source, 42), &review.subject(key)] {
        setup.publish(message);
    }
    setup.publish(&review_event("github.pull_request.review_request_removed"));

    succeeded(&setup.daemon());

    assert_eq!(routes(&setup)[3], route("2", "kept"));
}

const MY_PRS: &str = r#"
source = "github"
repo = "owner/repo"
on = "pull_request.comment"
filter = { author = "sam" }
workflow = "implement"
"#;

/// A setup whose factory also starts a task for a comment on one of sam's pull requests.
fn with_my_prs(name: &str) -> Setup {
    let setup = Setup::new(name);
    fs::write(setup.dir.join("factory/triggers/my-prs.toml"), MY_PRS).unwrap();
    setup
}

/// A comment by ana on sam's pull request `number`, which the `my-prs` trigger matched.
fn pull_comment(number: u64, id: u64) -> Message {
    Message::new(
        "github.pull_request.comment",
        json!({
            "repo": "owner/repo",
            "pull_request": number,
            "url": format!("https://github.com/owner/repo/pull/{number}#issuecomment-{id}"),
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "actor": "ana",
            "author": "sam",
            "open": true,
            "pull_state": "open",
            "body": "Why this name?",
            "github_id": id,
            "time": "2026-11-23T10:00:00Z",
            "baseline": false,
            "triggers": ["my-prs"]
        }),
    )
    .subject(format!("owner/repo#{number}"))
}

/// The task request the `my-prs` trigger publishes for `comment`.
fn comment_requested(comment: &Message, number: u64) -> Message {
    let mut request = requested(comment, number);
    request.data["trigger"] = json!("my-prs");
    request.data["band"] = json!(null);
    request
}

#[test]
fn a_comment_on_an_unowned_pull_request_starts_one_task_that_later_comments_reach() {
    let setup = with_my_prs("comment-unowned");
    let first = pull_comment(43, 701);
    let second = pull_comment(43, 702);
    for message in [
        &first,
        &comment_requested(&first, 43),
        &second,
        &comment_requested(&second, 43),
    ] {
        setup.publish(message);
    }

    succeeded(&setup.daemon());

    assert_eq!(setup.rows("tasks").len(), 1);
    assert_eq!(setup.rows("tasks")[0][1], "github:owner/repo#43");
    assert_eq!(
        routes(&setup),
        [
            route("-", "ignored"),
            route("1", "created"),
            route("1", "kept"),
            route("1", "coalesced")
        ]
    );
    let task = setup.priory(&["task", "1", "--json"]);
    succeeded(&task);
    let task: serde_json::Value = serde_json::from_slice(&task.stdout).unwrap();
    assert_eq!(task["subscriptions"][0]["resource"], "github:owner/repo#43");
}

#[test]
fn a_comment_on_a_pull_request_another_task_owns_goes_to_that_task_and_starts_none() {
    let setup = with_my_prs("comment-owned");
    let source = labeled(42);
    setup.publish(&source);
    setup.publish(&requested(&source, 42));
    succeeded(&setup.daemon());
    succeeded(&setup.priory(&["subscribe", "1", "github:owner/repo#43"]));
    let comment = pull_comment(43, 701);
    setup.publish(&comment);
    setup.publish(&comment_requested(&comment, 43));

    succeeded(&setup.daemon());

    assert_eq!(setup.rows("tasks").len(), 1);
    assert_eq!(
        routes(&setup)[2..],
        [route("1", "kept"), route("1", "coalesced")]
    );
}

#[test]
fn a_comment_on_a_pull_request_a_task_only_waits_on_starts_its_own_task() {
    let setup = with_my_prs("comment-waited");
    let source = labeled(42);
    setup.publish(&source);
    setup.publish(&requested(&source, 42));
    succeeded(&setup.daemon());
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute_batch(
            "INSERT INTO owns (task, resource) VALUES (1, 'github:owner/repo#43');
             INSERT INTO runs (id, task, step, agent, tmux, session)
               VALUES (1, 1, 's', 'a', 'priory-1', 's');
             INSERT INTO waits (run, task, kind, resource)
               VALUES (1, 1, 'pull_request', 'github:owner/repo#43');",
        )
        .unwrap();
    let comment = pull_comment(43, 701);
    setup.publish(&comment);
    setup.publish(&comment_requested(&comment, 43));

    succeeded(&setup.daemon());

    assert_eq!(
        routes(&setup)[2..],
        [route("1", "kept"), route("2", "created")]
    );
    assert_eq!(setup.rows("tasks")[1][1], "github:owner/repo#43");
}

#[test]
fn a_comment_on_a_pull_request_whose_task_was_dropped_starts_no_new_task() {
    let setup = with_my_prs("comment-dropped");
    let first = pull_comment(43, 701);
    setup.publish(&first);
    setup.publish(&comment_requested(&first, 43));
    succeeded(&setup.daemon());
    // `priory cancel` needs a running daemon.
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE tasks SET state = 'dropped' WHERE id = 1", [])
        .unwrap();
    let second = pull_comment(43, 702);
    setup.publish(&second);
    setup.publish(&comment_requested(&second, 43));

    succeeded(&setup.daemon());

    assert_eq!(setup.rows("tasks").len(), 1);
    // The comment posts a report that names `priory revive 1`.
    assert_eq!(
        routes(&setup)[2..],
        [
            route("-", "ignored"),
            route("-", "report"),
            route("-", "ignored")
        ]
    );
}

#[test]
fn a_comment_that_reopens_a_done_task_coalesces_its_request_into_it() {
    let setup = with_my_prs("comment-reopens");
    let first = pull_comment(43, 701);
    setup.publish(&first);
    setup.publish(&comment_requested(&first, 43));
    succeeded(&setup.daemon());
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE tasks SET state = 'done' WHERE id = 1", [])
        .unwrap();
    // Written after the task was done.
    let later: herdr_bus::Timestamp = "2099-01-01T00:00:00Z".parse().unwrap();
    let mut second = pull_comment(43, 702).time(later);
    second.data["time"] = json!("2099-01-01T00:00:00Z");
    setup.publish(&second);
    setup.publish(&comment_requested(&second, 43));

    succeeded(&setup.daemon());

    assert_eq!(setup.rows("tasks").len(), 1);
    assert_eq!(
        routes(&setup)[2..],
        [route("1", "reopened"), route("1", "coalesced")]
    );
}

/// Sets a header field of the state file and returns what it was.
fn header(setup: &Setup, field: &str, to: i64) -> i64 {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let was = db
        .pragma_query_value(None, field, |row| row.get(0))
        .unwrap();
    db.pragma_update(None, field, to).unwrap();
    was
}

fn version(setup: &Setup) -> i64 {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

#[test]
fn a_command_waits_for_the_daemon_to_migrate_and_never_migrates() {
    let setup = Setup::new("command-waits");
    succeeded(&setup.priory(&["tasks"]));
    let schema = version(&setup);
    header(&setup, "user_version", schema - 1);
    let listing = std::thread::scope(|scope| {
        let listing = scope.spawn(|| setup.priory(&["tasks"]));
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(!listing.is_finished());
        assert_eq!(version(&setup), schema - 1);
        succeeded(&in_home(&setup, &["daemon", "--once"]).output().unwrap());
        listing.join().unwrap()
    });
    succeeded(&listing);
    assert_eq!(version(&setup), schema);
}

/// `priory ARGS` on this setup's factory, state and log, with a home of its own.
fn in_home(setup: &Setup, args: &[&str]) -> std::process::Command {
    let mut command = harness::priory();
    command
        .args(args)
        .env("PRIORY_FACTORY", setup.dir.join("factory"))
        .env("PRIORY_HOME", setup.dir.join("home"))
        .env("HERDR_BUS_DB", setup.dir.join("bus.db"))
        .env("PRIORY_DB", setup.dir.join("priory.db"));
    command
}

/// A state one schema behind this binary, which no daemon migrates.
fn older(name: &str) -> (Setup, i64) {
    let setup = Setup::new(name);
    succeeded(&setup.priory(&["tasks"]));
    let schema = version(&setup);
    header(&setup, "user_version", schema - 1);
    (setup, schema)
}

#[test]
fn another_runners_ask_or_task_goes_to_it_unchecked_at_once_on_an_older_state() {
    let (setup, schema) = older("remote-older");
    for runner in ["a", "b"] {
        let file = setup.dir.join(format!("factory/runners/{runner}.toml"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "platform = { os = \"linux\" }\n").unwrap();
    }
    for args in [
        &["answer", "--revision", "1", "a:5", "yes"][..],
        &["revive", "a:github:owner/repo#1", "--generation", "1"],
    ] {
        let start = std::time::Instant::now();
        let sent = in_home(&setup, args).output().unwrap();
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "{args:?}"
        );
        succeeded(&sent);
        assert!(
            String::from_utf8_lossy(&sent.stdout).contains("sent to a"),
            "{sent:?}"
        );
    }
    assert_eq!(version(&setup), schema - 1);
}

#[test]
fn a_process_waits_for_a_migration_once_then_refuses_at_once() {
    let (setup, _) = older("wait-once");
    for args in [&["intake", "--once"][..], &["pause"]] {
        let start = std::time::Instant::now();
        let refused = in_home(&setup, args).output().unwrap();
        let elapsed = start.elapsed().as_secs();
        let error = String::from_utf8_lossy(&refused.stderr);
        assert!(!refused.status.success(), "{args:?}");
        assert!(
            (30..40).contains(&elapsed),
            "{args:?} took {elapsed} s: {error}"
        );
        assert_eq!(error.matches("waiting up to 30 s").count(), 1, "{error}");
        assert!(error.contains("priory daemon --once"), "{error}");
    }
}

#[test]
fn a_migration_replaces_the_floor_it_found() {
    let (setup, schema) = older("floor-cleared");
    // From before 124, which rebuilds: no binary before it may open the file after it.
    header(&setup, "user_version", 123);
    header(&setup, "application_id", 5);
    succeeded(&in_home(&setup, &["daemon", "--once"]).output().unwrap());
    assert_eq!(version(&setup), schema);
    assert!((124..=schema).contains(&header(&setup, "application_id", 0)));
}

#[test]
fn a_daemon_once_during_an_upgrade_leaves_the_state_file_unopened() {
    let (setup, _) = older("older-barrier");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.pragma_update(None, "journal_mode", "DELETE").unwrap();
    drop(db);
    let home = setup.dir.join("home");
    let journal = json!({
        "op": "t", "phase": "installing", "from": "1", "to": "2", "schema_from": 1,
        "schema_to": 2, "migrates_state": true, "exe": "x", "staged": "x", "sha256": "",
        "asset": "x", "attestations": "x", "own": "x", "kept": "x", "factory": "x",
        "state": "x", "bus": "x", "state_backup": "x", "bus_backup": "x",
        "units": ["a", "b"], "answers_within": 1, "watch": 1,
    });
    fs::create_dir_all(home.join("upgrade")).unwrap();
    fs::write(home.join("upgrade/journal.json"), journal.to_string()).unwrap();

    let refused = in_home(&setup, &["daemon", "--once"]).output().unwrap();

    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(
        error.contains("upgrade of priory is in progress"),
        "{error}"
    );
    let mode: String = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
}

#[test]
fn a_second_daemon_migrates_nothing() {
    for once in [false, true] {
        let setup = Setup::new(&format!("second-daemon-{once}"));
        succeeded(&setup.priory(&["tasks"]));
        let schema = version(&setup);
        header(&setup, "user_version", schema - 1);
        let home = setup.dir.join("home");
        fs::create_dir_all(&home).unwrap();
        let lock = fs::File::create(home.join("daemon.lock")).unwrap();
        lock.lock().unwrap();
        let factory = setup.dir.join("factory");
        let mut command = harness::priory();
        command
            .arg("daemon")
            .arg(&factory)
            .args(once.then_some("--once"))
            .env("PRIORY_HOME", &home)
            .env("HERDR_BUS_DB", setup.dir.join("bus.db"))
            .env("PRIORY_DB", setup.dir.join("priory.db"));
        let refused = command.output().unwrap();
        let error = String::from_utf8_lossy(&refused.stderr).into_owned();
        assert!(error.contains("another daemon holds its lock"), "{error}");
        assert_eq!(version(&setup), schema - 1);
    }
}

#[test]
fn a_newer_state_opens_only_from_its_floor_on() {
    let setup = Setup::new("floor");
    succeeded(&setup.priory(&["tasks"]));
    let schema = version(&setup);
    header(&setup, "user_version", schema + 5);
    for (floor, opens) in [(0, false), (schema + 1, false), (schema, true), (1, true)] {
        header(&setup, "application_id", floor);
        for args in [&["tasks"][..], &["wait", "--since", "-1"]] {
            let output = setup.priory(args);
            assert_eq!(output.status.success(), opens, "{floor} {args:?}");
        }
        assert_eq!(setup.daemon().status.success(), opens, "{floor} daemon");
        assert_eq!(version(&setup), schema + 5);
    }
}

#[test]
fn a_reader_of_a_newer_state_is_told_to_run_the_newer_priory() {
    let setup = Setup::new("read-newer");
    succeeded(&setup.priory(&["tasks"]));
    let schema = version(&setup);
    header(&setup, "user_version", schema + 1);
    header(&setup, "application_id", 0);

    let refused = in_home(&setup, &["memories"]).output().unwrap();

    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(!refused.status.success());
    assert!(
        error.contains(&format!(
            "state schema {} is newer than this priory knows",
            schema + 1
        )),
        "{error}"
    );
    assert!(error.contains("run the newer priory"), "{error}");
}
