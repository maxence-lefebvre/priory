use super::*;

/// Task 1 in its first turn, held before the turn's `calls`, as `priory say` finds a working agent.
fn in_turn(name: &str, calls: serde_json::Value) -> Setup {
    let mut setup = Setup::new(name);
    setup.calls(&[calls]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");
    setup
}

/// Says `text` to task 1 during its turn, and returns the prompt id the reply names.
fn say(setup: &Setup, text: &str) -> String {
    let said = setup.priory(&["say", "1", text]);
    assert!(said.status.success(), "{said:?}");
    let out = String::from_utf8_lossy(&said.stdout).into_owned();
    assert!(
        out.starts_with("task 1 is in a turn: its agent sees it on its next tool call"),
        "{out}"
    );
    let at = out.find("(prompt ").unwrap() + "(prompt ".len();
    out[at..].split(';').next().unwrap().to_owned()
}

fn context(reply: &serde_json::Value) -> Option<&str> {
    reply["hookSpecificOutput"]["additionalContext"].as_str()
}

/// The says of task 1 that `priory task` lists, by state.
fn heard(setup: &Setup) -> Vec<(String, String)> {
    let shown = setup.priory(&["task", "1", "--json"]);
    let task: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    task["heard"]
        .as_array()
        .unwrap_or_else(|| panic!("{task}"))
        .iter()
        .map(|say| {
            let said = say["said"].as_str().unwrap().to_owned();
            (said, say["state"].as_str().unwrap().to_owned())
        })
        .collect()
}

#[test]
fn a_say_during_a_turn_shows_on_the_next_call_once_and_is_not_typed_at_its_end() {
    let setup = in_turn(
        "heard-next-call",
        json!([bash("ls"), bash("ls"), result("passed")]),
    );
    say(&setup, "Use the cache.");
    let said = Instant::now();

    setup.release("hold-call");

    let replies = setup.replied(2);
    let shown = said.elapsed();
    let first = context(&replies[0]).unwrap_or_else(|| panic!("{}", replies[0]));
    assert!(first.contains("A person says: Use the cache."), "{first}");
    assert!(first.contains("[Priory message "), "{first}");
    assert!(
        context(&replies[1]).is_none_or(|second| !second.contains("Use the cache")),
        "{}",
        replies[1]
    );
    setup.until("tasks", |rows| rows[0][4] == "done");
    assert!(
        !setup
            .typed()
            .iter()
            .any(|typed| typed.contains("Use the cache")),
        "{:?}",
        setup.typed()
    );
    assert_eq!(
        heard(&setup),
        [(
            "A person says: Use the cache.".to_owned(),
            "read".to_owned()
        )]
    );
    println!(
        "a say reached the agent {} ms after it was queued",
        shown.as_millis()
    );
}

#[test]
fn two_says_during_a_turn_show_in_the_order_sent() {
    let setup = in_turn("heard-order", json!([bash("ls"), result("passed")]));
    say(&setup, "First, read the design note.");
    say(&setup, "Then keep the diff small.");

    setup.release("hold-call");

    let replies = setup.replied(1);
    let shown = context(&replies[0]).unwrap_or_else(|| panic!("{}", replies[0]));
    let first = shown.find("First, read the design note.").expect(shown);
    let then = shown.find("Then keep the diff small.").expect(shown);
    assert!(first < then, "{shown}");
    assert_eq!(shown.matches("[Priory message ").count(), 2, "{shown}");
}

#[test]
fn a_say_whose_hook_output_never_reached_the_agent_is_typed_after_the_turn() {
    let setup = in_turn(
        "heard-lost",
        json!([bash("ls"), bash("ls"), result("passed")]),
    );
    // The daemon answers the hook, and Claude never takes its output, as when it kills the hook.
    fs::write(setup.dir.join("fake/lost-context"), "").unwrap();
    say(&setup, "Use the cache.");

    setup.release("hold-call");

    let replies = setup.replied(2);
    assert!(context(&replies[0]).is_some_and(|shown| shown.contains("Use the cache")));
    assert!(context(&replies[1]).is_none(), "{}", replies[1]);
    setup.typed_with("A person says: Use the cache.");
    assert_eq!(
        heard(&setup),
        [(
            "A person says: Use the cache.".to_owned(),
            "typed".to_owned()
        )]
    );
}

#[test]
fn a_say_to_a_turn_that_makes_no_more_calls_is_typed_at_its_end() {
    let setup = in_turn("heard-no-call", json!([result("passed")]));
    say(&setup, "Use the cache.");

    setup.release("hold-call");

    setup.typed_with("A person says: Use the cache.");
    assert!(setup.replies().iter().all(|reply| context(reply).is_none()));
}

#[test]
fn unsay_takes_back_a_say_until_a_call_showed_it() {
    let setup = in_turn(
        "heard-unsay",
        json!([bash("ls"), bash("ls"), result("passed")]),
    );
    let dropped = say(&setup, "Never mind this one.");
    let unsaid = setup.priory(&["unsay", "1", &dropped]);
    assert!(unsaid.status.success(), "{unsaid:?}");
    let kept = say(&setup, "Use the cache.");

    setup.release("hold-call");

    let replies = setup.replied(1);
    let shown = context(&replies[0]).unwrap_or_else(|| panic!("{}", replies[0]));
    assert!(shown.contains("Use the cache."), "{shown}");
    assert!(!shown.contains("Never mind"), "{shown}");
    let refused = setup.priory(&["unsay", "1", &kept]);
    assert!(!refused.status.success(), "{refused:?}");
    let why = String::from_utf8_lossy(&refused.stderr);
    assert!(why.contains("cannot be taken back"), "{why}");
    setup.until("tasks", |rows| rows[0][4] == "done");
    assert!(
        !setup
            .typed()
            .iter()
            .any(|typed| typed.contains("Never mind")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_say_too_long_for_a_call_is_typed_once_after_the_turn_and_never_read_during_it() {
    let setup = in_turn(
        "heard-too-long",
        json!([bash("ls"), bash("ls"), result("passed")]),
    );
    let long = format!("Read this review. {}", "The cache misses. ".repeat(600));
    let said = setup.priory(&["say", "1", &long]);
    let out = String::from_utf8_lossy(&said.stdout);
    assert!(
        said.status.success() && !out.contains("next tool call"),
        "{out}"
    );

    setup.release("hold-call");

    setup.typed_with("Read this review.");
    let typed = setup.typed();
    assert_eq!(
        typed
            .iter()
            .filter(|typed| typed.contains("Read this review."))
            .count(),
        1
    );
    assert!(
        setup.replies().iter().all(|reply| {
            context(reply).is_none_or(|shown| !shown.contains("Read this review."))
        })
    );
    assert_eq!(heard(&setup)[0].1, "typed");
}

#[test]
fn two_says_that_fit_a_call_only_one_at_a_time_both_arrive_in_order() {
    let setup = in_turn(
        "heard-one-at-a-time",
        json!([bash("ls"), bash("ls"), bash("ls"), result("passed")]),
    );
    let first = format!("First. {}", "a".repeat(5_000));
    let then = format!("Then. {}", "b".repeat(5_000));
    say(&setup, &first);
    say(&setup, &then);

    setup.release("hold-call");

    let replies = setup.replied(2);
    let shown = |at: usize| context(&replies[at]).unwrap_or_else(|| panic!("{}", replies[at]));
    assert!(
        shown(0).contains(&first) && !shown(0).contains("Then."),
        "{}",
        shown(0)
    );
    assert!(
        shown(1).contains(&then) && !shown(1).contains("First."),
        "{}",
        shown(1)
    );
    setup.until("tasks", |rows| rows[0][4] == "done");
    assert!(
        !setup
            .typed()
            .iter()
            .any(|typed| typed.contains("First.") || typed.contains("Then.")),
        "{:?}",
        setup.typed()
    );
    let states: Vec<String> = heard(&setup).into_iter().map(|(_, state)| state).collect();
    assert_eq!(states, ["read", "read"]);
}
