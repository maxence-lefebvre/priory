use super::*;

#[test]
fn a_labeled_event_that_matches_a_trigger_requests_a_task() {
    let setup = Setup::baseline("labeled-match");
    let mut event = labeled(101, 42, "agent");
    event["issue"]["body"] = json!("  Steps to reproduce\n");
    setup.answer(&[(EVENTS_PATH, json!([event, labeled(100, 41, "bug")]))]);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published[1..]),
        ["github.issues.labeled", "factory.task.requested"]
    );
    let (source, task) = (&published[1].message, &published[2].message);
    assert_eq!(
        source.data,
        json!({
            "repo": "owner/repo",
            "issue": 42,
            "title": "Fix the thing",
            "url": "https://github.com/owner/repo/issues/42",
            "issue_description": "Steps to reproduce",
            "label": "agent",
            "actor": "sam",
            "time": "2026-11-17T10:00:00Z",
            "github_id": 101,
            "baseline": false,
            "triggers": ["agent-label"]
        })
    );
    assert_eq!(
        task.data,
        json!({
            "workflow": "implement",
            "key": "github:owner/repo#42",
            "subjects": ["github:owner/repo#42"],
            "band": "today",
            "lane": null,
            "trigger": "agent-label",
            "source": source.id.to_string()
        })
    );
}

#[test]
fn a_first_poll_is_a_baseline_that_requests_no_task() {
    let setup = Setup::new(
        "baseline",
        &[(EVENTS_PATH, json!([labeled(101, 42, "agent")]))],
    );

    succeeded(&setup.intake());

    let output = setup.output();
    assert_eq!(
        kinds(&output),
        [
            "factory.intake.baseline",
            "factory.intake.baseline",
            "github.issues.labeled",
            "factory.intake.baseline",
            "factory.intake.baseline"
        ]
    );
    assert_eq!(output[2].message.data["baseline"], true);
    assert_eq!(output[2].message.data["triggers"], json!([]));
    assert_eq!(
        output[3].message.data,
        json!({ "repo": "owner/repo", "stream": "github.issues.labeled", "position": 101 })
    );
}

#[test]
fn a_restart_after_a_baseline_publishes_nothing() {
    let setup = Setup::new(
        "baseline-restart",
        &[(EVENTS_PATH, json!([labeled(101, 42, "agent")]))],
    );
    succeeded(&setup.intake());
    setup.answer(&[]);

    succeeded(&setup.intake());

    assert_eq!(kinds(&setup.published()), ["github.issues.labeled"]);
}

#[test]
fn a_label_that_matches_no_trigger_publishes_only_the_source_event() {
    let setup = Setup::baseline("labeled-no-match");
    setup.answer(&[(EVENTS_PATH, json!([labeled(101, 42, "bug")]))]);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(kinds(&published[1..]), ["github.issues.labeled"]);
    assert_eq!(published[1].message.data["triggers"], json!([]));
}

#[test]
fn a_second_poll_of_the_same_events_publishes_nothing_new() {
    let setup = Setup::new(
        "repeat",
        &[(
            EVENTS_PATH,
            json!([labeled(102, 43, "agent"), labeled(101, 42, "agent")]),
        )],
    );
    succeeded(&setup.intake());
    let first = setup.published();

    succeeded(&setup.intake());

    assert_eq!(first.len(), 2);
    assert_eq!(setup.published().len(), first.len());
}

#[test]
fn events_publish_oldest_first() {
    let setup = Setup::new(
        "order",
        &[(
            EVENTS_PATH,
            json!([labeled(102, 43, "bug"), labeled(101, 42, "bug")]),
        )],
    );

    succeeded(&setup.intake());

    let issues: Vec<_> = setup
        .published()
        .iter()
        .map(|m| m.message.data["issue"].clone())
        .collect();
    assert_eq!(issues, [json!(42), json!(43)]);
}

#[test]
fn a_failing_gh_exits_non_zero_and_publishes_nothing() {
    let setup = Setup::new("gh-fails", &[]);
    Setup::fake_gh(
        &setup.dir,
        "#!/bin/sh\necho 'HTTP 404: Not Found' >&2\nexit 1\n",
    );

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("priory intake: gh api {EVENTS_PATH} failed: HTTP 404: Not Found\n")
    );
    assert!(setup.published().is_empty());
}

#[test]
fn a_failing_poll_reports_once_past_15_minutes_and_a_good_poll_clears_the_report_and_banner() {
    let setup = Setup::new("gh-fails-desk", &[]);
    Setup::fake_gh(
        &setup.dir,
        "#!/bin/sh\necho 'HTTP 401: Bad credentials' >&2\nexit 1\n",
    );
    let error = format!("gh api {EVENTS_PATH} failed: HTTP 401: Bad credentials");

    setup.intake_at(&minutes_ago(16));
    setup.intake_at(&minutes_ago(1));
    setup.intake_at(&minutes_ago(0));

    let desk = setup.desk();
    assert_eq!(
        reports(&desk),
        [format!("intake: github on {}: {error}", host())]
    );
    let banner = desk["intake"].as_str().unwrap();
    assert!(
        banner.starts_with(&format!(
            "the intake on {} fails to poll github since ",
            host()
        )) && banner.ends_with(&format!(": {error}")),
        "{banner}"
    );
    setup.answer(&[]);
    succeeded(&setup.intake());
    let desk = setup.desk();
    assert_eq!(desk["intake"], serde_json::Value::Null);
    assert!(reports(&desk).is_empty(), "{desk}");
}

#[test]
fn a_poll_failing_for_less_than_15_minutes_posts_no_alarm_and_shows_a_calm_banner() {
    let setup = Setup::new("gh-fails-briefly", &[]);
    Setup::fake_gh(
        &setup.dir,
        "#!/bin/sh\necho 'HTTP 401: Bad credentials' >&2\nexit 1\n",
    );
    let error = format!("gh api {EVENTS_PATH} failed: HTTP 401: Bad credentials");
    let since = minutes_ago(14);

    setup.intake_at(&since);
    setup.intake_at(&minutes_ago(0));

    let desk = setup.desk();
    assert!(reports(&desk).is_empty(), "{desk}");
    assert_eq!(desk["next"], serde_json::Value::Null, "{desk}");
    assert_eq!(
        desk["intake"],
        format!(
            "the intake on {} retries github since {since}: {error}",
            host()
        )
    );
    setup.answer(&[]);
    succeeded(&setup.intake());
    assert_eq!(setup.desk()["intake"], serde_json::Value::Null);
}

#[test]
fn intake_alarm_after_sets_how_long_a_poll_fails_before_it_reports() {
    let setup = Setup::new("gh-fails-alarm-after", &[]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\nalarm_after = \"2m\"\n",
    );
    Setup::fake_gh(
        &setup.dir,
        "#!/bin/sh\necho 'HTTP 401: Bad credentials' >&2\nexit 1\n",
    );

    setup.intake_at(&minutes_ago(3));
    let calm = setup.desk()["revision"].as_i64().unwrap();
    setup.intake_at(&minutes_ago(0));

    let alarmed = setup.desk()["revision"].as_i64().unwrap();
    assert!(alarmed > calm, "{alarmed} after {calm}");
    let error = format!("gh api {EVENTS_PATH} failed: HTTP 401: Bad credentials");
    assert_eq!(
        reports(&setup.desk()),
        [format!("intake: github on {}: {error}", host())]
    );
}

#[test]
fn an_intake_on_a_machine_the_factory_does_not_name_refuses_to_start_and_publishes_nothing() {
    let setup = Setup::new("intake-elsewhere", &[]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\nhost = \"diocese-elsewhere\"\n",
    );

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!(
            "priory intake: the factory runs the intake on `diocese-elsewhere` ([intake] host), \
             and this machine is `{}`: stop this machine's intake, such as its priory-intake unit\n",
            host()
        )
    );
    assert!(setup.output().is_empty());

    write(
        &setup.dir.join("factory/factory.toml"),
        &format!("name = \"demo\"\n\n[intake]\nhost = \"{}\"\n", host()),
    );
    succeeded(&setup.intake());
}
