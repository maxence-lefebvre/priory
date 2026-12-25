//! Keep busy: a pool trigger's events fill a pool, and the picker requests one item's task while
//! the queue is idle and the factory has headroom (docs/daemon/runs.md#keep-busy).

use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

mod desk;
mod recheck;
pub(crate) mod shared;
mod subjects;
mod walk;
mod zones;

pub(crate) const POOL_TRIGGER: &str = r#"
source = "linear.view"
view = "6b3c2f9a1d4e"
on = "issue.entered"
repo = "owner/repo"
workflow = "implement"
key = "issue.identifier"
pool = "backlog"
"#;

pub(crate) const KEEP_BUSY: &str = "depth = 1\n\n[[pools]]\nname = \"backlog\"\n";

/// How long a test waits to see that the picker requested nothing.
const QUIET: Duration = Duration::from_millis(3000);

impl Setup {
    /// A factory whose `backlog` trigger fills the `backlog` pool of `KEEP_BUSY`.
    fn pooled(name: &str) -> Setup {
        let setup = Setup::new(name);
        for (path, content) in [
            ("factory/triggers/backlog.toml", POOL_TRIGGER),
            ("factory/keep-busy.toml", KEEP_BUSY),
        ] {
            fs::write(setup.dir.join(path), content).unwrap();
        }
        setup
    }

    /// Publishes Linear issue `issue` entering the view with `labels`, and the request its pool
    /// trigger makes, with `extra` fields. Returns the request.
    fn enter(&self, issue: &str, labels: &[&str], extra: serde_json::Value) -> Message {
        self.enter_with(issue, json!({ "labels": labels }), extra)
    }

    /// Publishes Linear issue `issue` entering the view with the event fields `fields`, and the
    /// request its pool trigger makes, with `extra` fields. Returns the request.
    fn enter_with(
        &self,
        issue: &str,
        mut fields: serde_json::Value,
        extra: serde_json::Value,
    ) -> Message {
        fields["view"] = json!("Backlog");
        let source = linear_event("linear.issue.entered", issue, fields);
        let key = format!("linear:{issue}");
        let mut data = json!({
            "workflow": "implement",
            "key": key,
            "band": null,
            "lane": null,
            "trigger": "backlog",
            "source": source.id.to_string(),
        });
        data.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        self.publish(&source);
        let request = Message::new("factory.task.requested", data).subject(key);
        self.publish(&request);
        request
    }

    /// `priory pools --json`.
    fn pools(&self) -> serde_json::Value {
        let output = self.priory(&[
            "pools",
            self.dir.join("factory").to_str().unwrap(),
            "--json",
        ]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// `priory pools --json`, once `done` holds of it.
    fn until_pools(&self, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let pools = self.pools();
            if done(&pools) {
                return pools;
            }
            assert!(Instant::now() < deadline, "{pools}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The pool's items as key and skip reason, once `done` holds of them.
    fn until_items(&self, done: impl Fn(&[(String, String)]) -> bool) -> Vec<(String, String)> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let pools = self.pools();
            let items: Vec<(String, String)> = pools["pools"][0]["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| {
                    (
                        item["key"].as_str().unwrap().to_owned(),
                        item["skipped"].as_str().unwrap_or("-").to_owned(),
                    )
                })
                .collect();
            if done(&items) {
                return items;
            }
            assert!(Instant::now() < deadline, "{pools}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Each task's key, state, band, intervention and labels, from the state file.
    fn picked(&self) -> Vec<[String; 5]> {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        db.prepare(
            "SELECT key, state, coalesce(band, '-'), coalesce(intervention, '-'),
               coalesce(labels, '-') FROM tasks ORDER BY id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok([
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ])
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    /// The task keys, once `done` holds of them.
    fn until_keys(&self, done: impl Fn(&[String]) -> bool) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let keys: Vec<String> = self.picked().into_iter().map(|[key, ..]| key).collect();
            if done(&keys) {
                return keys;
            }
            assert!(Instant::now() < deadline, "{keys:?}");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Asserts that the tasks stay `keys` for a while.
    fn keys_stay(&self, keys: &[&str]) {
        std::thread::sleep(QUIET);
        let now: Vec<String> = self.picked().into_iter().map(|[key, ..]| key).collect();
        assert_eq!(now, keys);
    }
}

#[test]
fn a_pool_event_makes_no_task_and_the_pool_lists_its_item() {
    let mut setup = Setup::pooled("pool-fills");
    // No room: the picker requests nothing, so the item stays in its pool.
    setup.memory(0);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();

    let items = setup.until_items(|items| !items.is_empty());

    assert_eq!(items, [("linear:ENG-5".to_owned(), "-".to_owned())]);
    let pools = setup.pools();
    assert_eq!(
        pools["next"],
        json!({ "pool": "backlog", "key": "linear:ENG-5" })
    );
    assert_eq!(pools["pools"][0]["items"][0]["title"], "Fix the thing");
    setup.keys_stay(&[]);
}

#[test]
fn an_idle_queue_picks_the_one_yellow_item_and_never_a_red_unzoned_double_or_green_one() {
    let mut setup = Setup::pooled("pool-picks-yellow");
    setup.calls(&[result("passed")]);
    for (issue, labels) in [
        ("ENG-1", &["zone:red"][..]),
        ("ENG-2", &["bug"]),
        ("ENG-3", &["zone:green"]),
        ("ENG-4", &["zone:yellow", "zone:green"]),
        ("ENG-5", &["zone:yellow"]),
    ] {
        setup.enter(issue, labels, json!({}));
    }
    setup.start();

    setup.until_keys(|keys| keys.len() == 1);

    let tasks = setup.picked();
    assert_eq!(
        tasks[0],
        [
            "linear:ENG-5",
            tasks[0][1].as_str(),
            "later",
            "plan",
            r#"{"pool":"backlog","zone":"yellow"}"#
        ]
        .map(str::to_owned)
    );
    let items = setup.until_items(|items| items.len() == 4);
    assert_eq!(
        items,
        [
            ("linear:ENG-1", "zone red: never picked"),
            ("linear:ENG-2", "zone red: never picked"),
            ("linear:ENG-3", "zone green: never picked"),
            ("linear:ENG-4", "zone red: never picked"),
        ]
        .map(|(key, skip)| (key.to_owned(), skip.to_owned()))
    );
    setup.keys_stay(&["linear:ENG-5"]);
}

#[test]
fn a_startable_queued_task_starts_before_the_picker_requests_one() {
    let mut setup = Setup::pooled("pool-queued-first");
    setup.calls(&[result("passed"), result("passed")]);
    setup.publish(&requested(42));
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();

    setup.until_keys(|keys| keys.len() == 2);

    let runs = setup.rows("runs");
    assert_eq!(runs[0][1], "1", "the queued task ran first: {runs:?}");
    assert_eq!(setup.picked()[0][0], "github:owner/repo#42");
}

#[test]
fn the_pause_picks_nothing_until_unpause() {
    let mut setup = Setup::pooled("pool-paused");
    setup.calls(&[result("passed")]);
    assert!(setup.priory(&["pause"]).status.success());
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();
    setup.until_items(|items| items.len() == 1);

    setup.keys_stay(&[]);

    assert!(setup.priory(&["unpause"]).status.success());
    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
}

#[test]
fn a_lane_at_its_review_limit_picks_nothing() {
    let mut setup = Setup::pooled("pool-review-limit");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[queue]\nreview_limit = 1\n",
    )
    .unwrap();
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute_batch(
        "INSERT INTO pull_requests (task, resource, branch, base)
         VALUES (1, 'github:owner/repo#7', 'priory/1', 'main')",
    )
    .unwrap();

    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.until_items(|items| items.len() == 1);

    setup.keys_stay(&["github:owner/repo#42"]);
}

#[test]
fn a_reached_spend_cap_picks_nothing() {
    let mut setup = Setup::pooled("pool-spend-cap");
    setup.caps("[caps]\nday = 50.0\n");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    // Task 1 spends $101 of the day's $50.
    setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| ["done", "held"].contains(&row[4].as_str()))
    });

    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.until_items(|items| items.len() == 1);

    setup.keys_stay(&["github:owner/repo#42"]);
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A plan snapshot of 12 percent of the seven-day window, taken `ago` seconds back.
fn plan(ago: u64) -> String {
    format!(
        r#"{{"at": {}, "five_hour": null, "seven_day": {{"used_percentage": 12, "resets_at": {}}}}}"#,
        now() - ago,
        now() + 3600
    )
}

#[test]
fn a_missing_or_stale_usage_reading_picks_nothing_and_a_fresh_one_picks() {
    let mut setup = Setup::pooled("pool-usage");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\nmax_age = \"10m\"\n",
    )
    .unwrap();
    let home = setup.dir.join("home");
    let file = home.join(".cache/over9k/usage/claude.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    setup.calls(&[result("passed")]);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("HOME", home.to_str().unwrap())]);
    setup.until_items(|items| items.len() == 1);

    // No reading.
    setup.keys_stay(&[]);

    // A reading an hour old, past `max_age`.
    fs::write(&file, plan(3600)).unwrap();
    setup.keys_stay(&[]);

    fs::write(&file, plan(30)).unwrap();
    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
}

#[test]
fn depth_bounds_the_picked_tasks_that_have_not_started() {
    let mut setup = Setup::pooled("pool-depth");
    setup.calls(&[result("passed"), result("passed")]);
    // Each picked task is held until a person releases it, so it does not start.
    let held = json!({ "hold": { "reason": "waits for a person" } });
    setup.enter("ENG-5", &["zone:yellow"], held.clone());
    setup.enter("ENG-6", &["zone:yellow"], held);
    setup.start();

    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
    setup.keys_stay(&["linear:ENG-5"]);

    assert!(setup.priory(&["release", "1"]).status.success());
    setup.until_keys(|keys| keys == ["linear:ENG-5", "linear:ENG-6"]);
}

#[test]
fn an_active_key_and_an_open_pull_request_skip_an_item() {
    let mut setup = Setup::pooled("pool-dedupe");
    let mut active = requested(42);
    active.data["key"] = json!("linear:ENG-5");
    active.data["hold"] = json!({ "reason": "waits for a person" });
    setup.publish(&active);
    fs::write(
        setup.dir.join("fake/prs"),
        r#"[{"number":9,"url":"https://github.com/owner/repo/pull/9","title":"Fix ENG-6"}]"#,
    )
    .unwrap();
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.enter("ENG-6", &["zone:yellow"], json!({}));
    setup.start();

    let items = setup.until_items(|items| items.len() == 2 && items[1].1 != "-");

    assert_eq!(
        items,
        [
            ("linear:ENG-5", "task 1 has its key"),
            (
                "linear:ENG-6",
                "pull request https://github.com/owner/repo/pull/9 is open"
            ),
        ]
        .map(|(key, skip)| (key.to_owned(), skip.to_owned()))
    );
    setup.keys_stay(&["linear:ENG-5"]);
}

#[test]
fn a_picked_item_leaves_its_pool_and_returns_only_when_its_issue_enters_again() {
    let mut setup = Setup::pooled("pool-returns");
    setup.calls(&[result("passed"), result("passed")]);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();
    setup.until_keys(|keys| keys.len() == 1);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    assert!(setup.until_items(|items| items.is_empty()).is_empty());
    setup.keys_stay(&["linear:ENG-5"]);

    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.until_keys(|keys| keys == ["linear:ENG-5", "linear:ENG-5"]);
}

#[test]
fn an_issue_that_leaves_the_view_leaves_its_pool() {
    let mut setup = Setup::pooled("pool-left");
    setup.memory(0);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();
    setup.until_items(|items| items.len() == 1);

    setup.publish(&linear_event(
        "linear.issue.left",
        "ENG-5",
        json!({ "view": "Backlog" }),
    ));

    setup.until_items(|items| items.is_empty());
}

#[test]
fn a_persons_drop_keeps_the_item_out_until_a_person_unskips_it() {
    let mut setup = Setup::pooled("pool-drop");
    setup.calls(&[result("passed")]);
    let held = json!({ "hold": { "reason": "waits for a person" } });
    setup.enter("ENG-5", &["zone:yellow"], held);
    setup.start();
    setup.until_keys(|keys| keys.len() == 1);
    assert!(setup.priory(&["cancel", "1"]).status.success());

    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    let items = setup.until_items(|items| items.len() == 1);
    assert_eq!(
        items[0].1,
        "a person dropped task 1: `priory pools unskip linear:ENG-5` or a zone change puts it back"
    );
    setup.keys_stay(&["linear:ENG-5"]);

    let unskip = setup.priory(&["pools", "unskip", "linear:ENG-5"]);
    assert_eq!(
        String::from_utf8_lossy(&unskip.stdout),
        "linear:ENG-5 unskipped: the picker may take it again once it is in a pool\n"
    );
    setup.until_keys(|keys| keys == ["linear:ENG-5", "linear:ENG-5"]);
}

#[test]
fn an_open_pull_request_whose_branch_names_the_issue_skips_its_item() {
    let mut setup = Setup::pooled("pool-branch");
    fs::write(
        setup.dir.join("fake/branches"),
        r#"[{"number":11,"url":"https://github.com/owner/repo/pull/11","headRefName":"fix/eng-6-login"}]"#,
    )
    .unwrap();
    setup.enter("ENG-6", &["zone:yellow"], json!({}));
    setup.start();

    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");

    assert_eq!(
        items[0].1,
        "pull request https://github.com/owner/repo/pull/11 is open"
    );
    setup.keys_stay(&[]);
    // The search found nothing, so only the branch list could name it. It searched the quoted id.
    let calls = fs::read_to_string(setup.dir.join("fake/gh.log")).unwrap();
    assert!(calls.contains(r#""--search","\"ENG-6\"""#), "{calls}");
}

#[test]
fn a_pull_request_that_names_a_longer_id_leaves_the_item_pickable() {
    let mut setup = Setup::pooled("pool-longer-id");
    setup.calls(&[result("passed")]);
    // The search and the branch list both print it: it names ENG-60 and the words ENG and 6.
    let pull = r#"[{"number":12,"url":"https://github.com/owner/repo/pull/12","title":"Fix ENG-60",
        "body":"An ENG task, step 6","headRefName":"fix/eng-60-login"}]"#;
    fs::write(setup.dir.join("fake/searched"), pull).unwrap();
    fs::write(setup.dir.join("fake/branches"), pull).unwrap();
    setup.enter("ENG-6", &["zone:yellow"], json!({}));
    setup.start();

    setup.until_keys(|keys| keys == ["linear:ENG-6"]);
}

#[test]
fn a_pull_request_that_only_mentions_the_issue_leaves_it_pickable() {
    let mut setup = Setup::pooled("pool-mention");
    setup.calls(&[result("passed")]);
    let pull = r#"[{"number":13,"url":"https://github.com/owner/repo/pull/13","title":"Fix ENG-5",
        "body":"Closes ENG-5.\n\nNot working yet: opening a model (ENG-6)","headRefName":"fix/eng-5"}]"#;
    fs::write(setup.dir.join("fake/searched"), pull).unwrap();
    fs::write(setup.dir.join("fake/branches"), pull).unwrap();
    setup.enter("ENG-6", &["zone:yellow"], json!({}));
    setup.start();

    setup.until_keys(|keys| keys == ["linear:ENG-6"]);
}

/// Gives runner `setup` the backlog trigger and a pool that `pinned` fills and picks.
fn pinned_pool(setup: &Setup, pinned: &str) {
    let keep_busy = format!("{KEEP_BUSY}runner = \"{pinned}\"\n");
    for (path, content) in [
        ("factory/triggers/backlog.toml", POOL_TRIGGER),
        ("factory/keep-busy.toml", keep_busy.as_str()),
    ] {
        fs::write(setup.dir.join(path), content).unwrap();
    }
}

/// The inbox outcomes of the backlog trigger's requests, in log order.
fn backlog_outcomes(setup: &Setup) -> Vec<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.prepare(
        "SELECT outcome FROM inbox WHERE type = 'factory.task.requested'
           AND json_extract(data, '$.trigger') = 'backlog' ORDER BY seq",
    )
    .unwrap()
    .query_map([], |row| row.get(0))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[test]
fn a_pool_pinned_to_one_runner_of_two_fills_and_picks_only_there() {
    let mut a = runner("pool-pinned", "a", None);
    let mut b = runner("pool-pinned", "b", Some(&a));
    pinned_pool(&a, "b");
    pinned_pool(&b, "b");
    b.calls(&[result("passed")]);
    a.enter("ENG-5", &["zone:yellow"], json!({}));
    a.start();
    b.start();

    b.until_keys(|keys| keys == ["linear:ENG-5"]);

    let deadline = Instant::now() + Duration::from_secs(60);
    while backlog_outcomes(&a).len() < 2 {
        assert!(Instant::now() < deadline, "{:?}", backlog_outcomes(&a));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(backlog_outcomes(&a), ["pooled elsewhere", "elsewhere"]);
    assert_eq!(backlog_outcomes(&b)[0], "pooled");
    a.keys_stay(&[]);
}

#[test]
fn a_pick_whose_key_another_runner_holds_frees_its_depth() {
    let mut a = runner("pool-held-elsewhere", "a", None);
    let mut b = runner("pool-held-elsewhere", "b", Some(&a));
    pinned_pool(&a, "b");
    pinned_pool(&b, "b");
    b.calls(&[result("passed")]);
    let mut held = requested(42);
    held.data["key"] = json!("linear:ENG-5");
    held.data["hold"] = json!({ "reason": "waits for a person" });
    a.publish(&held);
    a.start();
    a.until_keys(|keys| keys == ["linear:ENG-5"]);
    logged(
        &a,
        "priory.task.claimed",
        json!({ "key": "linear:ENG-5", "runner": "a" }),
    );
    b.start();

    a.enter("ENG-5", &["zone:yellow"], json!({}));
    a.enter("ENG-6", &["zone:yellow"], json!({}));

    b.until_keys(|keys| keys == ["linear:ENG-6"]);
}

#[test]
fn a_hung_pull_request_lookup_holds_the_loop_no_longer_than_the_loop_timeout() {
    let mut setup = Setup::pooled("pool-lookup-hangs");
    fs::write(setup.dir.join("fake/pr-list-hang"), "").unwrap();
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start();
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.dir.join("fake/pr-list-hang").exists() {
        assert!(
            Instant::now() < deadline,
            "the picker never looked up ENG-5"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    setup.publish(&requested(42));

    setup.until_keys(|keys| keys.iter().any(|key| key.ends_with("#42")));
}

/// A pool whose `[zones]` is `zones`, whose trigger names a lead and whose green workflow is `ship`.
fn zoned(name: &str, zones: &str) -> Setup {
    let setup = Setup::pooled(name);
    for (path, content) in [
        (
            "factory/triggers/backlog.toml",
            format!("{POOL_TRIGGER}lead = \"lead\"\n"),
        ),
        ("factory/keep-busy.toml", format!("{KEEP_BUSY}\n{zones}")),
        ("factory/workflows/ship.toml", WORKFLOW.to_owned()),
        ("factory/agents/lead/agent.md", LEAD.to_owned()),
    ] {
        fs::create_dir_all(setup.dir.join(path).parent().unwrap()).unwrap();
        fs::write(setup.dir.join(path), content).unwrap();
    }
    setup
}

/// Linear's answer to who set the label `label`: `actor` added it, after the issue's creation.
fn set_by(setup: &Setup, label: &str, actor: &str) {
    let answer = json!({ "data": {
        "viewer": { "id": "factory" },
        "issue": {
            "creator": { "id": "person" },
            "labels": { "nodes": [{ "id": "l-1", "name": label }] },
            "history": { "nodes": [
                { "createdAt": "2026-12-01T00:00:00Z", "actor": { "id": actor }, "addedLabelIds": ["l-1"] },
            ] },
        },
    } });
    fs::write(setup.dir.join("fake/linear"), answer.to_string()).unwrap();
}

/// Each task's key, workflow, intervention and labels, in task order.
fn zone_fields(setup: &Setup) -> Vec<[String; 4]> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.prepare(
        "SELECT key, workflow, coalesce(intervention, '-'), coalesce(labels, '-')
         FROM tasks ORDER BY id",
    )
    .unwrap()
    .query_map([], |row| {
        Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?])
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn linear_key() -> [(&'static str, &'static str); 1] {
    [("LINEAR_API_KEY", "lin_api_test")]
}

#[test]
fn each_zone_picks_with_its_intervention_workflow_and_label_and_a_person_makes_green() {
    let mut setup = zoned(
        "zones-fields",
        "[zones]\nprefix = \"agent:\"\n\n[zones.green]\nworkflow = \"ship\"\n",
    );
    set_by(&setup, "agent:green", "person");
    setup.calls(&[result("passed"), result("passed")]);
    setup.enter("ENG-1", &["agent:green"], json!({}));
    setup.enter("ENG-2", &["agent:yellow"], json!({}));
    setup.enter("ENG-3", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    setup.until_keys(|keys| keys.len() == 2);

    assert_eq!(
        zone_fields(&setup),
        [
            [
                "linear:ENG-1",
                "ship",
                "hands-off",
                r#"{"pool":"backlog","zone":"green"}"#
            ],
            [
                "linear:ENG-2",
                "implement",
                "plan",
                r#"{"pool":"backlog","zone":"yellow"}"#
            ],
        ]
        .map(|row| row.map(str::to_owned))
    );
    let items = setup.until_items(|items| items.len() == 1);
    assert_eq!(items[0].1, "zone red: never picked");
}

#[test]
fn a_green_label_the_factorys_own_login_set_last_is_picked_as_yellow() {
    let mut setup = zoned(
        "zones-factory-green",
        "[zones.green]\nworkflow = \"ship\"\n",
    );
    set_by(&setup, "zone:green", "factory");
    setup.calls(&[result("passed")]);
    setup.enter("ENG-1", &["zone:green"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    setup.until_keys(|keys| keys.len() == 1);

    assert_eq!(
        zone_fields(&setup)[0],
        [
            "linear:ENG-1",
            "implement",
            "plan",
            r#"{"pool":"backlog","zone":"yellow"}"#
        ]
        .map(str::to_owned)
    );
    assert!(linear_log(&setup).contains("query ZoneSetter"));
    assert_eq!(setup.pools()["green"], "person");
}

/// Each body the daemon sent to Linear's API, one per line.
fn linear_log(setup: &Setup) -> String {
    fs::read_to_string(setup.dir.join("fake/linear.log")).unwrap_or_default()
}

#[test]
fn a_green_label_any_setter_added_is_picked_as_green_with_no_read_when_green_trusts_any() {
    let mut setup = zoned(
        "zones-trust-any",
        "[zones.green]\nworkflow = \"ship\"\ntrust = \"any\"\n",
    );
    set_by(&setup, "zone:green", "factory");
    setup.calls(&[result("passed")]);
    setup.enter("ENG-1", &["zone:green"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    setup.until_keys(|keys| keys.len() == 1);

    assert_eq!(
        zone_fields(&setup)[0],
        [
            "linear:ENG-1",
            "ship",
            "hands-off",
            r#"{"pool":"backlog","zone":"green"}"#
        ]
        .map(str::to_owned)
    );
    assert!(!linear_log(&setup).contains("ZoneSetter"));
    assert_eq!(setup.pools()["green"], "any");
    let text = setup.priory(&["pools", setup.dir.join("factory").to_str().unwrap()]);
    assert!(
        String::from_utf8_lossy(&text.stdout)
            .lines()
            .any(|line| line == "green: picked as green whoever set its label")
    );
}

#[test]
fn a_failed_read_of_who_set_green_keeps_the_item_out() {
    let mut setup = zoned("zones-read-failed", "[zones.green]\nworkflow = \"ship\"\n");
    fs::write(
        setup.dir.join("fake/linear"),
        r#"{"errors":[{"message":"rate limited"}]}"#,
    )
    .unwrap();
    setup.enter("ENG-1", &["zone:green"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");

    assert_eq!(
        items[0].1,
        "the read of who set its zone failed: it is tried again within the hour"
    );
    setup.keys_stay(&[]);
}

#[test]
fn a_zone_from_a_field_picks_yellow_and_a_green_field_as_yellow() {
    let mut setup = zoned(
        "zones-field",
        "[zones]\nfrom = \"field\"\nfield = \"zone\"\n\n[zones.green]\nintervention = \"plan\"\nworkflow = \"ship\"\n",
    );
    setup.calls(&[result("passed")]);
    setup.enter_with("ENG-1", json!({ "zone": "green" }), json!({}));
    setup.enter_with("ENG-2", json!({ "zone": "red" }), json!({}));
    setup.enter("ENG-3", &["zone:yellow"], json!({}));
    setup.start();

    setup.until_keys(|keys| keys.len() == 1);

    assert_eq!(
        zone_fields(&setup)[0],
        [
            "linear:ENG-1",
            "implement",
            "plan",
            r#"{"pool":"backlog","zone":"yellow"}"#
        ]
        .map(str::to_owned)
    );
    let items = setup.until_items(|items| items.len() == 2);
    assert_eq!(
        items,
        [
            ("linear:ENG-2", "zone red: never picked"),
            ("linear:ENG-3", "zone red: never picked"),
        ]
        .map(|(key, skip)| (key.to_owned(), skip.to_owned()))
    );
    setup.keys_stay(&["linear:ENG-1"]);
}

#[test]
fn a_zone_change_after_the_pick_changes_no_task() {
    let mut setup = Setup::pooled("zones-change");
    let held = json!({ "hold": { "reason": "waits for a person" } });
    setup.enter("ENG-5", &["zone:yellow"], held);
    setup.start();
    setup.until_keys(|keys| keys.len() == 1);
    let picked = zone_fields(&setup);

    setup.enter("ENG-5", &["zone:red"], json!({}));

    let items = setup.until_items(|items| items.len() == 1);
    assert_eq!(items[0].1, "zone red: never picked");
    assert_eq!(zone_fields(&setup), picked);
    assert_eq!(picked[0][2], "plan");
}

/// A keep-busy runner with an empty queue, held by a kept 64% that the snapshot's 0% doubts: the
/// probe runs with no task waiting, reads the reset, and the pool requests work again.
#[test]
fn rev_empty_queue_after_a_reset() {
    let mut setup = Setup::pooled("rev-pool-reset");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
    )
    .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let resets = now + 3600;
    let home = setup.dir.join("home");
    let file = home.join(".cache/over9k/usage/claude.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::create_dir_all(home.join("usage")).unwrap();
    fs::write(
        &file,
        format!(r#"{{"at": {now}, "seven_day": {{"used_percentage": 0, "resets_at": {resets}}}}}"#),
    )
    .unwrap();
    fs::write(
        home.join("usage/default.json"),
        format!(
            r#"{{"at": {}, "seven_day": {{"used_percentage": 64, "resets_at": {resets}, "source": "run", "refuted": [{{"used": 42.0, "at": {now}}}], "pending": [{{"used": 12.0, "from": "run"}}], "reset": {{"at": {now}, "from": 70.0, "to": 1.0}}}}}}"#,
            now - 60
        ),
    )
    .unwrap();
    fs::write(
        setup.dir.join("fake/rate-limit-info"),
        format!(
            r#"{{"rateLimitType": "seven_day", "resetsAt": {resets}, "status": "allowed", "unifiedWindows": {{"seven_day": {{"utilization": 0}}}}}}"#
        ),
    )
    .unwrap();
    setup.calls(&[result("passed")]);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("HOME", home.to_str().unwrap())]);
    setup.until_items(|items| items.len() == 1);

    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
    let kept: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(home.join("usage/default.json")).unwrap())
            .unwrap();
    assert_eq!(
        [
            &kept["seven_day"]["used_percentage"],
            &kept["seven_day"]["source"]
        ],
        [&json!(0.0), &json!("probe")],
        "{kept}"
    );
}

/// A keep-busy factory whose usage cap holds for want of any reading, with a probe that reads
/// 0%, and `items` in its pool.
fn stale_pool(name: &str, items: &[&str]) -> Setup {
    let mut setup = Setup::pooled(name);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
    )
    .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    fs::write(
        setup.dir.join("fake/rate-limit-info"),
        format!(
            r#"{{"rateLimitType": "seven_day", "resetsAt": {}, "status": "allowed", "unifiedWindows": {{"seven_day": {{"utilization": 0}}}}}}"#,
            now + 3600
        ),
    )
    .unwrap();
    setup.calls(&[result("passed")]);
    for item in items {
        setup.enter(item, &["zone:yellow"], json!({}));
    }
    let home = setup.dir.join("home");
    fs::create_dir_all(&home).unwrap();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("HOME", home.to_str().unwrap())]);
    setup
}

fn probes(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("fake/usage-probe.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == "---")
        .count()
}

#[test]
fn a_stale_usage_cap_probes_for_a_pool_item_it_could_start() {
    let setup = stale_pool("pool-stale-item", &["ENG-5"]);
    setup.until_items(|items| items.len() == 1);
    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
    assert_eq!(probes(&setup), 1);
}

#[test]
fn a_stale_usage_cap_never_probes_for_an_empty_pool() {
    let setup = stale_pool("pool-stale-empty", &[]);
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(probes(&setup), 0);
}
