use super::*;

fn queued() -> serde_json::Value {
    json!({
        "__typename": "CheckRun",
        "databaseId": 601,
        "name": "test",
        "status": "QUEUED",
        "conclusion": null,
        "completedAt": null,
        "url": "u",
        "checkSuite": null
    })
}

#[test]
fn a_head_with_no_check_runs_past_the_grace_period_publishes_a_snapshot_once() {
    let setup = Setup::baseline("pr-no-checks");
    let mut pull = pull(
        43,
        false,
        json!([]),
        json!([{ "__typename": "StatusContext" }]),
    );
    pull["updatedAt"] = json!("2026-11-17T12:00:00Z");
    setup.answer(&[(OPEN_PULLS, open_pulls(&[pull]))]);

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(kinds(&published[1..]), ["github.pull_request.check_runs"]);
    let message = &published[1].message;
    assert_eq!(message.subject.as_deref(), Some("owner/repo#43"));
    let mut data = message.data.clone();
    let time = data.as_object_mut().unwrap().remove("time").unwrap();
    assert_eq!(time.as_str(), Some(message.time.to_string().as_str()));
    assert_eq!(
        data,
        json!({
            "repo": "owner/repo",
            "pull_request": 43,
            "url": "https://github.com/owner/repo/pull/43",
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "runs": 0,
            "cancelled": 0,
            "updated_at": "2026-11-17T12:00:00Z",
            "baseline": false,
            "triggers": []
        })
    );
}

#[test]
fn a_head_with_no_check_runs_within_the_grace_period_publishes_nothing_until_it_passes() {
    let setup = Setup::baseline("pr-no-checks-grace");
    let mut pull = pull(43, false, json!([]), json!([]));
    pull["updatedAt"] = ago(4 * 60);
    setup.answer(&[(OPEN_PULLS, open_pulls(std::slice::from_ref(&pull)))]);

    succeeded(&setup.intake());
    assert_eq!(kinds(&setup.published()[1..]), Vec::<&str>::new());

    pull["updatedAt"] = ago(6 * 60);
    setup.answer(&[(OPEN_PULLS, open_pulls(&[pull]))]);
    succeeded(&setup.intake());
    let published = setup.published();
    assert_eq!(kinds(&published[1..]), ["github.pull_request.check_runs"]);
    assert_eq!(published[1].message.data["runs"], 0);
}

#[test]
fn a_check_run_appearing_after_a_snapshot_of_none_publishes_a_snapshot_of_some() {
    let setup = Setup::baseline("pr-queued-check");
    let mut pull = pull(43, false, json!([]), json!([]));
    pull["updatedAt"] = ago(6 * 60);
    setup.answer(&[(OPEN_PULLS, open_pulls(std::slice::from_ref(&pull)))]);
    succeeded(&setup.intake());

    pull["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"] =
        json!({ "totalCount": 1, "nodes": [queued()] });
    setup.answer(&[(OPEN_PULLS, open_pulls(std::slice::from_ref(&pull)))]);
    succeeded(&setup.intake());
    succeeded(&setup.intake());

    let published = setup.published();
    let runs: Vec<_> = published[1..]
        .iter()
        .map(|stored| stored.message.data["runs"].clone())
        .collect();
    assert_eq!(runs, [json!(0), json!(1)]);
}

#[test]
fn a_poll_judges_a_pull_request_on_its_open_snapshot_when_an_event_names_it_too() {
    let setup = Setup::baseline("pr-two-snapshots");
    let mut named = pull(43, false, json!([]), json!([]));
    named["updatedAt"] = ago(6 * 60);
    let mut open = named.clone();
    open["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"] =
        json!({ "totalCount": 1, "nodes": [queued()] });
    setup.answer(&[
        (
            EVENTS_PATH,
            json!([pull_event(103, 43, "labeled", Some("bug"))]),
        ),
        (PULLS, pulls(&[named])),
        (OPEN_PULLS, open_pulls(&[open])),
    ]);

    succeeded(&setup.intake());

    let snapshots: Vec<_> = setup
        .published()
        .iter()
        .filter(|stored| stored.message.kind == "github.pull_request.check_runs")
        .map(|stored| stored.message.data["runs"].clone())
        .collect();
    assert_eq!(snapshots, [json!(1)]);
}

/// The `base_sha` and `baseline` of each conflict event the intake published.
fn conflicts(setup: &Setup) -> Vec<(serde_json::Value, serde_json::Value)> {
    setup
        .published()
        .iter()
        .filter(|stored| stored.message.kind == "github.pull_request.conflicted")
        .map(|stored| {
            let data = &stored.message.data;
            (data["base_sha"].clone(), data["baseline"].clone())
        })
        .collect()
}

/// Pull request 43, whose `mergeable` GitHub reads as `mergeable` against base tip `base`.
fn merging(mergeable: &str, base: &str) -> serde_json::Value {
    let mut pull = pull(43, false, json!([]), json!([]));
    pull["mergeable"] = json!(mergeable);
    pull["baseRef"] = json!({ "target": { "oid": base } });
    pull
}

#[test]
fn a_conflict_publishes_once_however_the_base_moves_and_unknown_publishes_nothing() {
    let setup = Setup::baseline("pr-conflicts");
    let poll = |mergeable: &str, base: &str| {
        setup.answer(&[(OPEN_PULLS, open_pulls(&[merging(mergeable, base)]))]);
        succeeded(&setup.intake());
    };

    poll("UNKNOWN", "b1");
    assert_eq!(conflicts(&setup), []);
    poll("CONFLICTING", "b1");
    poll("CONFLICTING", "b1");
    poll("CONFLICTING", "b1b");
    poll("UNKNOWN", "b2");
    poll("MERGEABLE", "b2");
    poll("CONFLICTING", "b3");

    let seen = conflicts(&setup);
    let bases: Vec<_> = seen.iter().map(|(base, _)| base.clone()).collect();
    assert_eq!(bases, [json!("b1"), json!("b3")]);
    let message = &setup
        .published()
        .into_iter()
        .find(|stored| stored.message.kind == "github.pull_request.conflicted")
        .unwrap()
        .message;
    assert_eq!(message.subject.as_deref(), Some("owner/repo#43"));
    assert_eq!(
        [&message.data["head_sha"], &message.data["base_branch"]],
        ["abc123", "main"]
    );
}

#[test]
fn a_conflict_publishes_on_the_first_poll_too() {
    let setup = Setup::new("pr-conflicts-baseline", &[]);
    setup.answer(&[(OPEN_PULLS, open_pulls(&[merging("CONFLICTING", "b1")]))]);

    succeeded(&setup.intake());

    assert_eq!(conflicts(&setup), [(json!("b1"), json!(true))]);
}

/// The `runs` of each check run snapshot the intake published.
fn snapshots(setup: &Setup) -> Vec<serde_json::Value> {
    setup
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind == "github.pull_request.check_runs")
        .map(|stored| stored.message.data["runs"].clone())
        .collect()
}

#[test]
fn a_head_that_reads_unknown_holds_its_snapshot_of_no_check_run_for_15_minutes() {
    let setup = Setup::baseline("pr-unknown-none");
    let mut quiet = merging("UNKNOWN", "b1");
    quiet["updatedAt"] = ago(6 * 60);
    setup.answer(&[(OPEN_PULLS, open_pulls(std::slice::from_ref(&quiet)))]);
    succeeded(&setup.intake());
    assert_eq!(snapshots(&setup), Vec::<serde_json::Value>::new());

    quiet["updatedAt"] = ago(16 * 60);
    setup.answer(&[(OPEN_PULLS, open_pulls(&[quiet]))]);
    succeeded(&setup.intake());
    assert_eq!(snapshots(&setup), [json!(0)]);
}

/// The kind and `base_sha` of each conflict or conflict end the intake published.
fn merge_news(setup: &Setup) -> Vec<(String, serde_json::Value)> {
    setup
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind.contains("conflict"))
        .map(|stored| {
            (
                stored.message.kind.clone(),
                stored.message.data["base_sha"].clone(),
            )
        })
        .collect()
}

#[test]
fn a_conflict_ends_once_when_the_pull_request_reads_mergeable_or_changes_its_base() {
    let setup = Setup::baseline("pr-conflict-ends");
    let poll = |pull: serde_json::Value| {
        setup.answer(&[(OPEN_PULLS, open_pulls(&[pull]))]);
        succeeded(&setup.intake());
    };
    let mut retargeted = merging("UNKNOWN", "b4");
    retargeted["baseRefName"] = json!("release");

    poll(merging("CONFLICTING", "b1"));
    poll(merging("MERGEABLE", "b2"));
    poll(merging("MERGEABLE", "b3"));
    poll(merging("CONFLICTING", "b3"));
    poll(retargeted);

    let ended = "github.pull_request.conflict_ended".to_owned();
    let conflicted = "github.pull_request.conflicted".to_owned();
    assert_eq!(
        merge_news(&setup),
        [
            (conflicted.clone(), json!("b1")),
            (ended.clone(), json!("b2")),
            (conflicted, json!("b3")),
            (ended, json!("b4")),
        ]
    );
}

/// #43 conflicts on main, is retargeted away and back, and main has not moved.
#[test]
fn a_conflict_that_returns_at_the_same_head_and_tip_is_published_again() {
    let setup = Setup::baseline("pr-conflict-returns");
    let poll = |pull: serde_json::Value| {
        setup.answer(&[(OPEN_PULLS, open_pulls(&[pull]))]);
        succeeded(&setup.intake());
    };
    let mut away = merging("MERGEABLE", "r1");
    away["baseRefName"] = json!("release");

    poll(merging("CONFLICTING", "b1"));
    poll(away);
    poll(merging("CONFLICTING", "b1"));

    let kinds: Vec<_> = merge_news(&setup)
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(
        kinds,
        [
            "github.pull_request.conflicted",
            "github.pull_request.conflict_ended",
            "github.pull_request.conflicted",
        ]
    );
}
