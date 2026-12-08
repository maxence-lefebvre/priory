use super::*;

fn slack_message(ts: &str, user: &str, text: &str) -> serde_json::Value {
    json!({ "type": "message", "ts": ts, "user": user, "text": text })
}

#[test]
fn a_failing_slack_channel_still_lets_the_others_publish() {
    let left = SLACK_TRIGGER.replace("C0123", "C0999");
    let setup = Setup::linear(
        "slack-one-fails",
        &[("deploys", SLACK_TRIGGER), ("left", &left)],
    );
    setup.answer_slack(&[slack_message("1763500000.000100", "U0PERSON", "deploy")]);
    let curl = setup.dir.join("bin/curl");
    let script = fs::read_to_string(&curl).unwrap().replace(
        "case \"$*\" in\n",
        "case \"$*\" in\n  *channel=C0999*) echo '{\"ok\":false,\"error\":\"not_in_channel\"}' ;;\n",
    );
    write(&curl, &script);

    let output = setup.slack_intake();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("not_in_channel"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(kinds(&setup.published()), ["slack.message.posted"]);
}

#[test]
fn a_slack_trigger_requests_one_task_per_matching_message_and_drops_a_duplicate() {
    let setup = Setup::linear("slack-trigger", &[("deploys", SLACK_TRIGGER)]);
    setup.answer_slack(&[slack_message(
        "1763500000.000100",
        "U0PERSON",
        "deploy of old",
    )]);
    succeeded(&setup.slack_intake());
    assert!(
        kinds(&setup.published()) == ["slack.message.posted"],
        "a first poll is a baseline: {:?}",
        kinds(&setup.published())
    );
    setup.answer_slack(&[
        slack_message("1763500003.000100", "U0BOT", "I deploy nothing"),
        slack_message("1763500002.000100", "U0PERSON", "lunch?"),
        slack_message("1763500001.000200", "U0PERSON", "Please DEPLOY the API"),
        slack_message("1763500001.000100", "U0PERSON", "deploy the web app"),
        slack_message("1763500000.000100", "U0PERSON", "deploy of old"),
    ]);

    succeeded(&setup.slack_intake());
    succeeded(&setup.slack_intake());

    let requested: Vec<serde_json::Value> = setup
        .published()
        .iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .map(|stored| stored.message.data["key"].clone())
        .collect();
    assert_eq!(
        requested,
        [
            json!("slack:C0123:1763500001.000100"),
            json!("slack:C0123:1763500001.000200")
        ]
    );
    assert_eq!(
        kinds(&setup.published()),
        [
            "slack.message.posted",
            "slack.message.posted",
            "factory.task.requested",
            "slack.message.posted",
            "factory.task.requested",
            "slack.message.posted",
        ]
    );
    setup.inbox();
    let tasks = harness::priory()
        .arg("tasks")
        .env("PRIORY_DB", setup.dir.join("priory.db"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(tasks.stdout).unwrap().lines().count(), 3);
}
