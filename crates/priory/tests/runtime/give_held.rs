use super::*;

pub(crate) const KEY: &str = "github:owner/repo#1";

/// Runners `a` and `b` with no room to run, and `a` owning the tasks of `issues`, queued.
pub(crate) fn queued_on_a(test: &str, issues: &[u64]) -> (Setup, Setup) {
    let mut a = runner(test, "a", None);
    let mut b = runner(test, "b", Some(&a));
    for issue in issues {
        a.publish(&requested(*issue));
    }
    a.memory(0);
    b.memory(0);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until_own_tasks(|rows| rows.len() == issues.len());
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    b.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "priory.runner.alive" && row[2] == "b")
    });
    (a, b)
}

/// Gives task `KEY` to `b`, whose owner `a` is alive.
pub(crate) fn give_to_b(b: &Setup) {
    let factory = b.dir.join("factory");
    let given = b.priory(&["give", factory.to_str().unwrap(), KEY, "b", "--force"]);
    assert_eq!(
        String::from_utf8_lossy(&given.stdout),
        format!("{KEY} given to runner b: b takes it and a drops it as each reads the log\n"),
        "{}",
        String::from_utf8_lossy(&given.stderr)
    );
}

/// The state and reason of this runner's task `KEY`, once it has one.
fn own(setup: &Setup) -> [String; 2] {
    let rows = setup.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY));
    let row = rows.iter().rev().find(|row| row[1] == KEY).unwrap();
    [row[4].clone(), row[7].clone()]
}

/// Asserts that `a` dropped its task `KEY` as given, and never made another of it.
fn dropped_on_a(a: &Setup) {
    a.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "dropped"));
    std::thread::sleep(Duration::from_secs(3));
    let keyed: Vec<[String; 2]> = a
        .own_tasks()
        .into_iter()
        .filter(|row| row[1] == KEY)
        .map(|row| [row[4].clone(), row[7].clone()])
        .collect();
    assert_eq!(keyed, [["dropped", "given to runner b"]]);
}

#[test]
fn give_held_a_held_task_moves_held_and_its_old_runner_never_makes_it_again() {
    let (a, b) = queued_on_a("give-held", &[1]);
    person(&a, "hold", &["1", "--reason", "later"]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "hold": "kept",
                "spec": { "reason": "later", "conditions": [{ "kind": "person" }] } }),
    );

    give_to_b(&b);

    let reason = "held: later, until a person releases it";
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "held"));
    assert_eq!(own(&b), ["held", reason]);
    dropped_on_a(&a);
    assert_eq!(own(&b), ["held", reason], "b keeps it held");
    assert_eq!(person(&b, "release", &["1"]), "task 1 is queued\n");
}

#[test]
fn give_held_a_task_held_until_a_time_and_after_another_task_is_released_on_its_new_runner() {
    let (a, b) = queued_on_a("give-after", &[1, 2]);
    let until = (jiff::Timestamp::now() + jiff::SignedDuration::from_secs(45))
        .round(jiff::Unit::Second)
        .unwrap()
        .to_string();
    let stored = until.replace('Z', ".000Z");
    person(
        &a,
        "hold",
        &[
            "1", "--reason", "needs 2", "--until", &until, "--after", "2",
        ],
    );
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "hold": "kept",
                "spec": { "reason": "needs 2", "conditions": [
                    { "kind": "time", "until": stored },
                    { "kind": "task", "key": "github:owner/repo#2" },
                ] } }),
    );

    give_to_b(&b);

    let reason = format!("held: needs 2, until {stored} and until github:owner/repo#2 ends");
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "held"));
    assert_eq!(own(&b), ["held", reason.as_str()]);
    dropped_on_a(&a);

    person(&a, "cancel", &["2"]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "github:owner/repo#2", "runner": "a", "hold": "ended" }),
    );
    let [state, _] = own(&b);
    assert_eq!(state, "held", "its time has not passed yet");
    let tasks = b.within_own_tasks(120, |rows| {
        rows.iter().any(|row| row[1] == KEY && row[4] == "queued")
    });
    assert!(tasks.iter().any(|row| row[1] == KEY), "{tasks:?}");
}

#[test]
fn give_held_a_queued_task_moves_queued() {
    let (a, b) = queued_on_a("give-queued", &[1]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "hold": "waiting", "spec": null }),
    );

    give_to_b(&b);

    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY));
    assert_eq!(own(&b)[0], "queued");
    dropped_on_a(&a);
}

#[test]
fn give_held_a_task_given_to_a_runner_never_alive_stays_given_when_its_old_runner_restarts() {
    let mut a = runner("give-away", "a", None);
    let mut b = runner("give-away", "b", Some(&a));
    a.publish(&requested(1));
    a.memory(0);
    b.memory(0);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until_own_tasks(|rows| rows.len() == 1);
    person(&a, "hold", &["1", "--reason", "later"]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "hold": "kept" }),
    );

    let factory = a.dir.join("factory");
    let given = a.priory(&["give", factory.to_str().unwrap(), KEY, "b", "--force"]);
    assert!(
        given.status.success(),
        "{}",
        String::from_utf8_lossy(&given.stderr)
    );
    a.until_own_tasks(|rows| rows[0][4] == "dropped");
    // b has sent no alive message yet, so it holds no lease when a restarts and says it is alive.
    a.crash();
    a.start_with(exe, &[("PRIORY_NOW", "2026-11-21T10:02:00Z")]);
    a.until("inbox", |rows| {
        rows.iter()
            .filter(|row| row[1] == "priory.runner.alive" && row[2] == "a")
            .count()
            == 2
    });
    dropped_on_a(&a);
    let taken_back = a
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 1000,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| {
            stored.message.kind == "priory.task.claimed" && stored.message.data["runner"] == "a"
        })
        .count();
    assert_eq!(
        taken_back, 1,
        "a claimed the key once, when it was requested"
    );

    b.start_with(exe, &[("PRIORY_NOW", "2026-11-21T10:03:00Z")]);
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "held"));
    assert_eq!(own(&b), ["held", "held: later, until a person releases it"]);
}

#[test]
fn give_held_a_task_held_after_a_task_given_away_waits_until_that_task_ends_on_its_new_runner() {
    let (a, b) = queued_on_a("give-before", &[1, 2]);
    person(&a, "hold", &["1", "--reason", "later"]);
    person(&a, "hold", &["2", "--reason", "after 1", "--after", "1"]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "hold": "kept" }),
    );

    give_to_b(&b);

    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "held"));
    dropped_on_a(&a);
    let second = |a: &Setup| -> String {
        let rows = a.own_tasks();
        let row = rows.iter().find(|row| row[1] == "github:owner/repo#2");
        row.unwrap()[4].clone()
    };
    assert_eq!(second(&a), "held", "task 1 goes on, on b");

    person(&b, "cancel", &["1"]);
    a.until_own_tasks(|rows| {
        rows.iter()
            .any(|row| row[1] == "github:owner/repo#2" && row[4] == "queued")
    });
}

#[test]
fn give_held_a_task_held_after_a_key_its_new_runner_never_saw_end_stays_held() {
    let (a, b) = queued_on_a("give-unknown", &[1]);
    person(&a, "hold", &["1", "--reason", "later"]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "hold": "kept",
                "spec": { "reason": "later", "conditions": [{ "kind": "person" }] } }),
    );
    let unknown = json!({ "key": KEY, "runner": "a", "hold": "kept", "generation": 1,
        "spec": { "reason": "later",
                  "conditions": [{ "kind": "task", "key": "github:owner/repo#9" }] } });
    a.publish(&Message::new("priory.task.held", unknown).subject(KEY));

    give_to_b(&b);

    let reason = "held: later, until github:owner/repo#9 ends";
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "held"));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(own(&b), ["held", reason], "no runner said #9 ended");
}

#[test]
fn give_held_a_task_held_on_a_deploy_releases_itself_on_its_new_runner_after_the_deploy() {
    use super::deploy_holds::{C, deploy_hold, hours_from_now, status};
    let (a, b) = queued_on_a("give-deploy", &[1]);
    deploy_hold(&a, &format!("owner/repo@{C}"), "1h");
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "state": "held" }),
    );

    give_to_b(&b);

    let reason =
        format!("held: check the error rate, waits for owner/repo {C} in production, then 1 h");
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "held"));
    assert_eq!(own(&b), ["held", reason.as_str()]);
    dropped_on_a(&a);

    b.publish(&status(5, "success", &hours_from_now(-2), &[C]));
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "queued"));
}
