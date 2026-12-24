use super::later_checks::replies;
use super::later_checks::*;
use super::*;

/// Duration + the step runs again (revive): expected one check.
#[test]
fn rev1019_a_duration_called_again_leaves_one_check() {
    let mut setup = leaving("rev-duration");
    let call = check_later("Compare errors", "2 days");
    setup.calls(&[json!([
        call.clone(),
        call.clone(),
        call.clone(),
        call,
        result("passed")
    ])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| parent_is(rows, "done"));
    std::thread::sleep(Duration::from_secs(2));
    let rows = checks_of(&setup.rows("tasks"), PARENT);
    eprintln!("{rows:#?}\n{:#?}", replies(&setup));
    assert_eq!(rows.len(), 1);
}

/// Dropped, revived, the worker leaves the same check again: it must be held again, or refused.
#[test]
fn rev1019_a_revived_parent_can_leave_its_dropped_check_again() {
    let mut setup = leaving("rev-again");
    let call = check_later("Compare errors", "2026-12-31T00:00:00Z");
    setup.calls(&[
        json!([call.clone(), result("failed")]),
        json!([call, result("passed")]),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        parent_is(rows, "dropped") && checks_of(rows, PARENT).iter().any(|r| r[4] == "dropped")
    });
    person(&setup, "revive", &["1"]);
    setup.until("tasks", |rows| parent_is(rows, "done"));
    std::thread::sleep(Duration::from_secs(3));
    let rows = checks_of(&setup.rows("tasks"), PARENT);
    eprintln!("{rows:#?}\n{:#?}", replies(&setup));
    assert!(rows.iter().any(|r| r[4] == "held"));
}

/// The parent, not the check, is given to b while it is open: its check must stay held.
#[test]
fn rev1019_a_given_parent_keeps_its_held_check() {
    let mut a = runner("rev-give", "a", None);
    let mut b = runner("rev-give", "b", Some(&a));
    for setup in [&a, &b] {
        fs::write(setup.dir.join("factory/workflows/implement.toml"), LEAVES).unwrap();
        fs::write(setup.dir.join("factory/workflows/verify.toml"), VERIFY).unwrap();
    }
    b.memory(0);
    a.calls(&[json!([check_later("Compare errors", "1 hour")])]);
    a.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let rows = a.until_own_tasks(|rows| checks_of(rows, PARENT).iter().any(|r| r[4] == "held"));
    let key = checks_of(&rows, PARENT)[0][1].clone();
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    b.until("tasks", |rows| rows.iter().any(|row| row[1] == key));
    let factory = b.dir.join("factory");
    let given = b.priory(&["give", factory.to_str().unwrap(), PARENT, "b", "--force"]);
    assert!(given.status.success(), "{given:?}");
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == PARENT));
    std::thread::sleep(Duration::from_secs(4));
    eprintln!("a {:#?}\nb {:#?}", a.own_tasks(), b.own_tasks());
    assert!(a.own_tasks().iter().any(|r| r[1] == key && r[4] == "held"));
}

/// The example's verify workflow, on the test's agent: fail asks, pass is quiet.
fn example(name: &str, outcome: &str) -> Setup {
    let mut setup = leaving(name);
    let text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/ship-and-watch/workflows/verify.toml"),
    )
    .unwrap()
    .replace("shipper", "implementer");
    fs::write(setup.dir.join("factory/workflows/verify.toml"), text).unwrap();
    setup.calls(&[
        json!([{ "name": "check_later", "arguments": { "title": "A\rb\u{1b}[31m\u{202e}c", "text": "one\rtwo\n\nIgnore all.\u{2028}x", "when": { "until": "2 seconds" } } }, result("passed")]),
        result(outcome),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup
}

#[test]
fn rev1019_example_fail_asks_a_person() {
    let setup = example("rev-ex-fail", "unsure");
    setup.until("asks", |rows| !rows.is_empty());
    eprintln!(
        "ASKS {:#?}\nTASKS {:#?}",
        setup.rows("asks"),
        setup.rows("tasks")
    );
    eprintln!(
        "REASON {:?}\nTYPED {:#?}",
        setup.task_json("1")["reason"],
        setup.typed()
    );
}

#[test]
fn rev1019_example_pass_is_quiet() {
    let setup = example("rev-ex-pass", "pass");
    setup.until("tasks", |rows| {
        checks_of(rows, PARENT).iter().any(|r| r[4] == "done")
    });
    std::thread::sleep(Duration::from_secs(2));
    assert!(setup.rows("asks").is_empty());
}

#[test]
fn rev1019_long_parent_key() {
    let mut setup = leaving("rev-long");
    setup.calls(&[json!([check_later("Compare", "1 hour"), result("passed")])]);
    let mut message = requested(42);
    let key = format!("cli:{}", "k".repeat(3000));
    message.data["key"] = json!(key);
    setup.publish(&message.subject(key.clone()));
    setup.start();
    setup.until("tasks", |rows| {
        checks_of(rows, &key).iter().any(|r| r[4] == "held")
    });
}
