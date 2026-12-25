use super::*;

/// `message`, written 20 minutes ago: past the 15 minutes a task has to take a comment.
fn written_earlier(message: Message) -> Message {
    message.time(herdr_bus::Timestamp::now() - jiff::SignedDuration::from_mins(20))
}

/// A comment by the person on pull request `pull_request`, as their own login posts it.
fn own_comment(pull_request: u64) -> Message {
    let mut message = comment_on(pull_request);
    message.data["own"] = json!(true);
    message.data["actor"] = json!("person");
    message.data["url"] = json!(format!(
        "https://github.com/owner/repo/pull/{pull_request}#issuecomment-1"
    ));
    written_earlier(message)
}

fn comment_on(pull_request: u64) -> Message {
    let mut message = off_branch(commented());
    message.data["pull_request"] = json!(pull_request);
    message.subject = Some(format!("owner/repo#{pull_request}"));
    message
}

/// A comment trigger's request for `comment`, keyed by its pull request.
fn requested_for(comment: &Message) -> Message {
    let key = format!(
        "github:owner/repo#{}",
        comment.data["pull_request"].as_u64().unwrap()
    );
    let mut request = requested(0);
    request.data["key"] = json!(key);
    request.data["trigger"] = json!("feedback");
    request.data["source"] = json!(comment.id.to_string());
    request.subject(key)
}

/// The desk's `comment` items.
fn unanswered(setup: &Setup) -> Vec<serde_json::Value> {
    let output = setup.priory(&["desk", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let desk: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let items = desk["items"].as_array().unwrap();
    items
        .iter()
        .filter(|item| item["kind"] == "comment")
        .cloned()
        .collect()
}

#[test]
fn a_comment_that_wakes_its_task_shows_no_desk_item() {
    let setup = subscribed("unanswered-woke");

    setup.publish(&written_earlier(commented()));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(unanswered(&setup), Vec::<serde_json::Value>::new());
}

#[test]
fn a_teammates_comment_on_a_dropped_tasks_pull_request_shows_until_it_closes() {
    let setup = asleep_on(
        "unanswered-ended",
        json!({ "type": "time", "until": "1 hour" }),
    );
    person(&setup, "cancel", &["1"]);
    let mut teammate = comment_on(42);
    teammate.data["url"] = json!("https://github.com/owner/repo/pull/42#issuecomment-2");
    let teammate = teammate.time(herdr_bus::Timestamp::now() - jiff::SignedDuration::from_mins(25));

    // The person dropped the task, so their own comment after it needs no agent.
    setup.publish(&teammate);
    setup.publish(&own_comment(42));

    setup.until("inbox", |rows| rows.len() == 3);
    let items = unanswered(&setup);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["priority"], "warning");
    assert_eq!(items[0]["task"], 1);
    assert_eq!(
        items[0]["what"],
        "owner/repo#42: a comment, the newest by ana, reached no agent: task 1 ended dropped; \
         https://github.com/owner/repo/pull/42#issuecomment-2"
    );

    let merged = on_pull(
        "github.pull_request.closed",
        json!({ "pull_request": 42, "merged": true }),
    );
    setup.publish(&merged.subject("owner/repo#42"));
    setup.until("inbox", |rows| rows.len() == 4);
    assert_eq!(unanswered(&setup), Vec::<serde_json::Value>::new());
}

#[test]
fn a_comment_whose_trigger_request_no_task_took_shows_an_item_and_an_outsiders_none() {
    let mut setup = Setup::new("unanswered-unowned");
    setup.start();
    person(&setup, "pause", &[]);
    let comment = own_comment(9);
    let mut outsider = own_comment(11);
    outsider.data["write_access"] = json!(false);
    for event in [&comment, &outsider] {
        setup.publish(event);
        setup.publish(&requested_for(event));
    }

    setup.until("tasks", |rows| rows.len() == 2);
    let items = unanswered(&setup);
    assert_eq!(items.len(), 1, "{items:?}");
    let what = items[0]["what"].as_str().unwrap();
    assert!(
        what.starts_with("owner/repo#9: a comment, the newest by person, reached no agent: task ")
            && what.contains(" waits in the queue"),
        "{what}"
    );
}

/// A task held back by another task's pull request, as an overlap hold does, keeps the person's
/// comment and runs no agent until a person releases it.
#[test]
fn a_comment_on_a_held_tasks_pull_request_shows_until_the_released_task_runs() {
    let mut setup = Setup::new("unanswered-held");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.start();
    person(&setup, "pause", &[]);
    setup.publish(&requested(42));
    setup.until("tasks", |rows| rows.len() == 1);
    person(&setup, "hold", &["1", "--reason", "overlaps task 9"]);
    person(&setup, "unpause", &[]);

    setup.publish(&own_comment(42));

    setup.until("inbox", |rows| rows.len() == 2);
    let items = unanswered(&setup);
    assert_eq!(items.len(), 1, "{items:?}");
    let what = items[0]["what"].as_str().unwrap();
    assert!(
        what.contains("reached no agent: task 1 is held: overlaps task 9"),
        "{what}"
    );

    person(&setup, "release", &["1"]);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert_eq!(unanswered(&setup), Vec::<serde_json::Value>::new());
}
