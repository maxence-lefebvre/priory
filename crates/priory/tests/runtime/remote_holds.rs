use super::deploy_holds::{C, deploy_hold, hours_from_now, status};
use super::give_held::{KEY, give_to_b, queued_on_a};
use super::task_pages::until_page;
use super::*;

const REASON: &str = "held: later, until a person releases it";

/// Runner `b`'s row of `a`'s task `KEY` in `priory <verb> --json`, under `field`.
fn remote_row(b: &Setup, verb: &str, field: &str) -> serde_json::Value {
    let output = b.priory(&[verb, "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    listed[field]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == KEY && row["runner"] == "a")
        .cloned()
        .unwrap_or_else(|| panic!("no row of {KEY} in {listed}"))
}

#[test]
fn another_runners_held_task_shows_its_hold_reason_and_conditions() {
    let (a, b) = queued_on_a("remote-holds", &[1]);
    person(&a, "hold", &["1", "--reason", "later"]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "state": "held",
                "spec": { "reason": "later", "conditions": [{ "kind": "person" }] } }),
    );

    let queue = b.until("queue", |rows| {
        rows.iter()
            .any(|row| row.get(3) == Some(&KEY.into()) && row[6] == "held")
    });
    let row = queue.iter().find(|row| row[3] == KEY).unwrap();
    assert_eq!(row[2], "-", "{queue:?}");
    assert_eq!(row[10], REASON, "{queue:?}");

    let waiting = remote_row(&b, "queue", "waiting");
    assert_eq!(waiting["reason"], REASON, "{waiting}");
    assert_eq!(waiting["conditions"][0]["kind"], "person", "{waiting}");
    let task = remote_row(&b, "tasks", "tasks");
    assert_eq!(task["reason"], REASON, "{task}");
    assert_eq!(task["conditions"], waiting["conditions"], "{task}");
    let tasks = b.rows("tasks");
    let row = tasks.iter().find(|row| row[1] == KEY).unwrap();
    assert_eq!(row[7], REASON, "{tasks:?}");

    for named in [KEY.to_owned(), format!("a:{KEY}")] {
        let text = person(&b, "task", &[&named]);
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with(&format!("task a:{KEY}  owned by runner a, last seen ")),
            "{text}"
        );
        assert!(lines[1].ends_with(", held, hold kept"), "{text}");
        assert_eq!(lines[2], REASON, "{text}");
        assert_eq!(
            lines[3],
            format!("its events and runs are on runner a: run `priory task {KEY}` there"),
            "{text}"
        );
        let json: serde_json::Value =
            serde_json::from_str(&person(&b, "task", &[&named, "--json"])).unwrap();
        assert_eq!(json["runner"], "a", "{json}");
        assert_eq!(json["reason"], REASON, "{json}");
    }
    // Its owner reads the same key as its own task.
    let own = person(&a, "task", &[KEY]);
    assert!(own.starts_with(&format!("task 1  {KEY}\n")), "{own}");
    let missing = b.priory(&["task", "github:owner/repo#9"]);
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("no task github:owner/repo#9"),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );
}

#[test]
fn another_runners_task_page_keeps_its_owners_hold_reason_and_follows_its_new_owner() {
    let mut a = runner("remote-reason", "a", None);
    let mut b = runner("remote-reason", "b", Some(&a));
    with_serve(&b);
    a.publish(&requested(1));
    a.memory(0);
    b.memory(0);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    a.until_own_tasks(|rows| rows.len() == 1);
    let address = start_serving(&mut b, T0);
    person(&a, "hold", &["1", "--reason", "later"]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "state": "held",
                "spec": { "reason": "later", "conditions": [{ "kind": "person" }] } }),
    );
    // A hold whose rebuilt reason, `held: later, until github:owner/repo#9 ends`, is not the
    // owner's words.
    let rebuilt = json!({ "key": KEY, "runner": "a", "hold": "kept", "generation": 1,
        "state": "held", "spec": { "reason": "later",
            "conditions": [{ "kind": "task", "key": "github:owner/repo#9" }] } });
    a.publish(&Message::new("priory.task.held", rebuilt).subject(KEY));

    let page = until_page(&address, "a:github%3Aowner%2Frepo%231", |page| {
        page["state"] == "held" && page["conditions"][0]["kind"] == "task"
    });
    assert_eq!(page["reason"], REASON, "{page}");
    let text = person(&b, "task", &[KEY]);
    assert_eq!(text.lines().nth(2), Some(REASON), "{text}");
    let json: serde_json::Value =
        serde_json::from_str(&person(&b, "task", &[&format!("a:{KEY}"), "--json"])).unwrap();
    assert_eq!(json["reason"], REASON, "{json}");
    assert_eq!(json["conditions"][0]["kind"], "task", "{json}");

    // Once b takes the key, a's old post no longer answers for it.
    give_to_b(&b);
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY));
    let text = person(&b, "task", &[&format!("a:{KEY}")]);
    assert!(!text.contains("owned by runner a"), "{text}");
    assert!(text.starts_with("task "), "{text}");
    assert!(text.lines().next().unwrap().ends_with(KEY), "{text}");
}

/// `priory queue --json` on `setup` at `T0`, the time the runners' alive messages say, so their
/// leases have not lapsed.
fn queue_at_t0(setup: &Setup) -> serde_json::Value {
    let output = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["queue", "--json"])
        .env("PRIORY_NOW", T0)
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

/// Waits until `setup`'s queue at `T0` lists `a`'s task `key` under `field` as `done` says, and
/// returns its row.
fn until_remote(
    setup: &Setup,
    field: &str,
    key: &str,
    done: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let queue = queue_at_t0(setup);
        let row = queue[field].as_array().and_then(|rows| {
            rows.iter()
                .find(|row| row["key"] == key && row["runner"] == "a")
                .cloned()
        });
        if let Some(row) = row.filter(|row| done(row)) {
            return row;
        }
        assert!(Instant::now() < deadline, "timed out on {queue}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn another_runners_deploy_hold_shows_its_phase_on_a_runner_and_a_view_only_machine() {
    let (a, b) = queued_on_a("remote-deploy-hold", &[1]);
    let mut laptop = runner("remote-deploy-hold", "laptop", Some(&a));
    with_serve(&laptop);
    laptop.start_viewing(T0);
    deploy_hold(&a, &format!("owner/repo@{C}"), "24h");

    let deployed = hours_from_now(-1);
    let until: herdr_bus::Timestamp = deployed.parse().unwrap();
    let until = herdr_bus::Timestamp::from_second(until.as_second() + 24 * 3600).unwrap();
    let phases = [
        format!("held: check the error rate, waits for owner/repo {C} in production, then 24 h"),
        format!("held: check the error rate, waits until {until}, deployed at {deployed}"),
    ];
    for (phase, reason) in phases.iter().enumerate() {
        if phase == 1 {
            a.publish(&status(5, "success", &deployed, &[C]));
        }
        for setup in [&b, &laptop] {
            let row = until_remote(setup, "waiting", KEY, |row| row["reason"] == *reason);
            assert_eq!(row["turn"]["party"], "world", "{row}");
            assert_eq!(row["conditions"][0]["kind"], "deploy", "{row}");
        }
    }
}

#[test]
fn another_runners_asleep_task_says_an_ask_only_when_it_has_an_open_one() {
    let on = |row: &serde_json::Value| row["turn"]["on"]["kind"].clone();
    let (_a, b, _ask, _address) = asked_on_a("remote-asleep-ask");
    until_remote(&b, "asleep", ASKED_KEY, |row| on(row) == "ask");
    let printed = b
        .command(env!("CARGO_BIN_EXE_priory"))
        .arg("queue")
        .env("PRIORY_NOW", T0)
        .output()
        .unwrap();
    let printed = String::from_utf8(printed.stdout).unwrap();
    assert!(printed.contains(&format!("\t{ASKED_KEY}\t")), "{printed}");
    assert!(
        printed.lines().any(|line| line.ends_with("\tan ask on a")),
        "{printed}"
    );

    let (a, b) = queued_on_a("remote-asleep", &[1]);
    let asleep = json!({ "key": KEY, "runner": "a", "hold": "kept", "generation": 1,
        "state": "asleep", "spec": null });
    a.publish(&Message::new("priory.task.held", asleep).subject(KEY));
    until_remote(&b, "asleep", KEY, |row| on(row) == "claim");
    let printed = b
        .command(env!("CARGO_BIN_EXE_priory"))
        .arg("queue")
        .env("PRIORY_NOW", T0)
        .output()
        .unwrap();
    let printed = String::from_utf8(printed.stdout).unwrap();
    assert!(
        printed.lines().any(|line| line.ends_with("\tasleep on a")),
        "{printed}"
    );
}
