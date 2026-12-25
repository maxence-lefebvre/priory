use super::*;

#[test]
fn an_opened_pull_request_that_matches_a_trigger_requests_a_task() {
    let setup = Setup::baseline("pr-opened");
    pr_trigger(&setup, "pr-opened", "on = \"pull_request.opened\"\n");
    setup.answer(&[
        (ISSUES_PATH, json!([pull_issue(43)])),
        (PULLS, pulls(&[pull(43, false, json!([]), json!([]))])),
    ]);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published[1..]),
        ["github.pull_request.opened", "factory.task.requested"]
    );
    let (source, task) = (&published[1].message, &published[2].message);
    assert_eq!(
        source.data,
        json!({
            "repo": "owner/repo",
            "pull_request": 43,
            "title": "Add the thing",
            "url": "https://github.com/owner/repo/pull/43",
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "actor": "dev",
            "time": "2026-11-17T11:00:00Z",
            "github_id": 9043,
            "baseline": false,
            "triggers": ["pr-opened"]
        })
    );
    assert_eq!(source.subject.as_deref(), Some("owner/repo#43"));
    assert_eq!(task.data["key"], "github:owner/repo#43");
    assert_eq!(task.data["trigger"], "pr-opened");
}

#[test]
fn a_labeled_pull_request_requests_a_task_only_for_a_matching_label() {
    let setup = Setup::baseline("pr-labeled");
    pr_trigger(
        &setup,
        "pr-label",
        "on = \"pull_request.labeled\"\nfilter = { label = \"agent\" }\n",
    );
    setup.answer(&[
        (
            EVENTS_PATH,
            json!([
                pull_event(102, 43, "labeled", Some("bug")),
                pull_event(101, 43, "labeled", Some("agent")),
            ]),
        ),
        (PULLS, pulls(&[pull(43, false, json!([]), json!([]))])),
    ]);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published[1..]),
        [
            "github.pull_request.labeled",
            "factory.task.requested",
            "github.pull_request.labeled"
        ]
    );
    assert_eq!(
        published[1].message.data,
        json!({
            "repo": "owner/repo",
            "pull_request": 43,
            "title": "Add the thing",
            "url": "https://github.com/owner/repo/pull/43",
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "label": "agent",
            "actor": "sam",
            "time": "2026-11-17T10:00:00Z",
            "github_id": 101,
            "baseline": false,
            "triggers": ["pr-label"]
        })
    );
    assert_eq!(published[2].message.data["key"], "github:owner/repo#43");
    assert_eq!(published[3].message.data["triggers"], json!([]));
}

#[test]
fn a_merged_pull_request_publishes_closed_with_merged() {
    let setup = Setup::baseline("pr-merged");
    let mut merged = pull(43, true, json!([]), json!([]));
    merged["mergeCommit"] = json!({ "oid": "def456" });
    merged["body"] = json!("Reverts owner/repo#7");
    setup.answer(&[
        (
            EVENTS_PATH,
            json!([
                pull_event(103, 43, "closed", None),
                pull_event(102, 43, "merged", None),
            ]),
        ),
        (PULLS, pulls(&[merged])),
    ]);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(kinds(&published[1..]), ["github.pull_request.closed"]);
    let data = &published[1].message.data;
    assert_eq!(
        (
            &data["pull_request"],
            &data["merged"],
            &data["actor"],
            &data["github_id"]
        ),
        (&json!(43), &json!(true), &json!("sam"), &json!(103))
    );
    assert_eq!(
        (&data["merge_commit"], &data["body"]),
        (&json!("def456"), &json!("Reverts owner/repo#7"))
    );
}

#[test]
fn a_submitted_review_and_a_completed_check_publish_once() {
    let setup = Setup::baseline("pr-review-check");
    let reviews = json!([
        {
            "databaseId": 501,
            "state": "APPROVED",
            "body": "Ship it.",
            "submittedAt": "2026-11-17T12:00:00Z",
            "url": "https://github.com/owner/repo/pull/43#pullrequestreview-501",
            "commit": { "oid": "fff000" },
            "author": { "login": "reviewer" }
        },
        { "databaseId": 502, "state": "PENDING", "submittedAt": null, "url": "u", "author": null }
    ]);
    let checks = json!([
        {
            "__typename": "CheckRun",
            "databaseId": 601,
            "name": "test (ubuntu)",
            "status": "COMPLETED",
            "conclusion": "FAILURE",
            "completedAt": "2026-11-17T12:05:00Z",
            "url": "https://github.com/owner/repo/runs/601",
            "checkSuite": { "app": { "slug": "github-actions" } }
        },
        {
            "__typename": "CheckRun",
            "databaseId": 602,
            "name": "lint",
            "status": "IN_PROGRESS",
            "conclusion": null,
            "completedAt": null,
            "url": "https://github.com/owner/repo/runs/602",
            "checkSuite": { "app": { "slug": "github-actions" } }
        },
        { "__typename": "StatusContext" }
    ]);
    setup.answer(&[(OPEN_PULLS, open_pulls(&[pull(43, false, reviews, checks)]))]);

    succeeded(&setup.intake());
    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published[1..]),
        [
            "github.pull_request_review.submitted",
            "github.pull_request.check_runs",
            "github.check_run.completed"
        ]
    );
    assert_eq!(published[2].message.data["runs"], 2);
    assert_eq!(
        published[1].message.data,
        json!({
            "repo": "owner/repo",
            "pull_request": 43,
            "url": "https://github.com/owner/repo/pull/43#pullrequestreview-501",
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "state": "approved",
            "body": "Ship it.",
            "commit": "fff000",
            "actor": "reviewer",
            "open": true,
            "pull_state": "open",
            "time": "2026-11-17T12:00:00Z",
            "github_id": 501,
            "baseline": false,
            "triggers": []
        })
    );
    assert_eq!(
        published[3].message.data,
        json!({
            "repo": "owner/repo",
            "pull_request": 43,
            "url": "https://github.com/owner/repo/runs/601",
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "name": "test (ubuntu)",
            "conclusion": "failure",
            "app": "github-actions",
            "origin": "run:601",
            "pending": 1,
            "failing": 1,
            "cancelled": 0,
            "time": "2026-11-17T12:05:00Z",
            "github_id": 601,
            "baseline": false,
            "triggers": []
        })
    );
}

/// The check run `id` of `name` in `suite`, of the workflow and event of `origin`, completed with
/// `conclusion` or still running.
fn check_run(
    id: u64,
    name: &str,
    suite: u64,
    origin: Option<(u64, &str)>,
    conclusion: Option<&str>,
) -> serde_json::Value {
    json!({
        "__typename": "CheckRun",
        "databaseId": id,
        "name": name,
        "status": if conclusion.is_some() { "COMPLETED" } else { "IN_PROGRESS" },
        "conclusion": conclusion,
        "completedAt": conclusion.map(|_| "2026-11-17T12:05:00Z"),
        "url": format!("https://github.com/owner/repo/runs/{id}"),
        "checkSuite": {
            "databaseId": suite,
            "app": { "slug": "github-actions" },
            "workflowRun": origin.map(|(workflow, event)| {
                json!({ "event": event, "workflow": { "databaseId": workflow } })
            })
        }
    })
}

/// The id, `pending` and `failing` of each check event a poll of `runs` publishes, then the
/// snapshot's `runs`.
fn polled_checks(name: &str, runs: serde_json::Value) -> (Vec<(u64, u64, u64)>, u64) {
    let setup = Setup::baseline(name);
    setup.answer(&[(OPEN_PULLS, open_pulls(&[pull(43, false, json!([]), runs)]))]);
    succeeded(&setup.intake());
    let published = setup.published();
    let checks = published
        .iter()
        .filter(|event| event.message.kind == "github.check_run.completed")
        .map(|event| {
            let number = |field: &str| event.message.data[field].as_u64().unwrap();
            (number("github_id"), number("pending"), number("failing"))
        })
        .collect();
    let snapshot = published
        .iter()
        .find(|event| event.message.kind == "github.pull_request.check_runs")
        .unwrap();
    (checks, snapshot.message.data["runs"].as_u64().unwrap())
}

const CI: Option<(u64, &str)> = Some((12, "pull_request"));
const FAILURE: Option<&str> = Some("FAILURE");
const SUCCESS: Option<&str> = Some("SUCCESS");

#[test]
fn a_red_check_carries_its_first_error_line_and_a_green_or_unread_one_carries_none() {
    let setup = Setup::baseline("pr-check-error");
    let mut titled = check_run(703, "build", 30, CI, FAILURE);
    titled["title"] = json!("\n2 errors\nmore");
    let runs = json!([
        check_run(701, "test", 10, CI, FAILURE),
        check_run(702, "lint", 20, CI, SUCCESS),
        titled,
        check_run(704, "docs", 40, CI, FAILURE),
    ]);
    let failure = json!([
        { "annotation_level": "warning", "message": "Node.js 16 actions are deprecated." },
        { "annotation_level": "failure", "message": "Process completed with exit code 101." },
        { "annotation_level": "failure", "message": "test a::b panicked\nat src/a.rs:3" }
    ]);
    setup.answer(&[
        (OPEN_PULLS, open_pulls(&[pull(43, false, json!([]), runs)])),
        (
            "repos/owner/repo/check-runs/701/annotations",
            failure.clone(),
        ),
        ("repos/owner/repo/check-runs/702/annotations", failure),
        ("repos/owner/repo/check-runs/703/annotations", json!([])),
        (
            "repos/owner/repo/check-runs/704/annotations",
            json!({ "message": "Not Found" }),
        ),
    ]);

    succeeded(&setup.intake());

    let errors: Vec<(u64, serde_json::Value)> = setup
        .published()
        .iter()
        .filter(|event| event.message.kind == "github.check_run.completed")
        .map(|event| {
            let data = &event.message.data;
            (data["github_id"].as_u64().unwrap(), data["error"].clone())
        })
        .collect();
    assert_eq!(
        errors,
        [
            (701, json!("test a::b panicked")),
            (702, serde_json::Value::Null),
            (703, json!("2 errors")),
            (704, serde_json::Value::Null),
        ]
    );
}

#[test]
fn a_job_cancelled_past_its_time_limit_publishes_as_timed_out_and_failing_with_its_line() {
    let setup = Setup::baseline("pr-check-timed-out");
    let cancelled = Some("CANCELLED");
    let runs = json!([
        check_run(801, "test (4)", 10, CI, cancelled),
        check_run(802, "test (5)", 20, CI, cancelled),
        check_run(803, "test (6)", 30, CI, cancelled),
    ]);
    setup.answer(&[
        (OPEN_PULLS, open_pulls(&[pull(43, false, json!([]), runs)])),
        (
            "repos/owner/repo/check-runs/801/annotations",
            json!([
                { "annotation_level": "failure",
                  "message": "The job has exceeded the maximum execution time of 6h0m0s" },
                { "annotation_level": "failure", "message": "The operation was canceled." }
            ]),
        ),
        (
            "repos/owner/repo/check-runs/802/annotations",
            json!([{ "annotation_level": "failure",
                     "message": "Canceling since a higher priority waiting request for CI-43 exists" }]),
        ),
        (
            "repos/owner/repo/check-runs/803/annotations",
            json!({ "message": "Not Found" }),
        ),
    ]);

    succeeded(&setup.intake());

    let checks: Vec<serde_json::Value> = setup
        .published()
        .iter()
        .filter(|event| event.message.kind == "github.check_run.completed")
        .map(|event| {
            let data = &event.message.data;
            json!([
                data["github_id"],
                data["conclusion"],
                data["pending"],
                data["failing"],
                data["cancelled"],
                data["error"]
            ])
        })
        .collect();
    let counts = |id: u64, conclusion: &str, error: serde_json::Value| {
        json!([id, conclusion, 0, 1, 2, error])
    };
    assert_eq!(
        checks,
        [
            counts(
                801,
                "timed_out",
                json!("The job has exceeded the maximum execution time of 6h0m0s")
            ),
            counts(
                802,
                "cancelled",
                json!("Canceling since a higher priority waiting request for CI-43 exists")
            ),
            counts(803, "cancelled", serde_json::Value::Null),
        ]
    );
}

#[test]
fn a_timed_out_job_whose_annotations_a_first_poll_could_not_read_publishes_again_as_timed_out() {
    let setup = Setup::baseline("pr-check-timed-out-late");
    let runs = json!([
        check_run(801, "test (4)", 10, CI, Some("CANCELLED")),
        check_run(802, "lint", 20, CI, SUCCESS),
    ]);
    let annotations = "repos/owner/repo/check-runs/801/annotations";
    setup.answer(&[
        (
            OPEN_PULLS,
            open_pulls(&[pull(43, false, json!([]), runs.clone())]),
        ),
        (annotations, json!({ "message": "Server Error" })),
    ]);
    succeeded(&setup.intake());
    setup.answer(&[
        (OPEN_PULLS, open_pulls(&[pull(43, false, json!([]), runs)])),
        (
            annotations,
            json!([{ "annotation_level": "failure",
                     "message": "The job has exceeded the maximum execution time of 6h0m0s" }]),
        ),
    ]);
    succeeded(&setup.intake());

    let checks: Vec<serde_json::Value> = setup
        .published()
        .iter()
        .filter(|event| event.message.kind == "github.check_run.completed")
        .filter(|event| event.message.data["github_id"] == 801)
        .map(|event| {
            let data = &event.message.data;
            json!([
                data["conclusion"],
                data["pending"],
                data["failing"],
                data["cancelled"],
                data["error"]
            ])
        })
        .collect();
    assert_eq!(
        checks,
        [
            json!(["cancelled", 1, 0, 1, null]),
            json!([
                "timed_out",
                0,
                1,
                0,
                "The job has exceeded the maximum execution time of 6h0m0s"
            ]),
        ]
    );
}

#[test]
fn a_cancel_whose_job_wrote_an_error_of_its_own_names_no_line() {
    let setup = Setup::baseline("pr-check-own-error");
    let runs = json!([check_run(901, "test (4)", 10, CI, Some("CANCELLED"))]);
    setup.answer(&[
        (OPEN_PULLS, open_pulls(&[pull(43, false, json!([]), runs)])),
        (
            "repos/owner/repo/check-runs/901/annotations",
            json!([
                { "annotation_level": "failure", "message": "error: the server never came up" },
                { "annotation_level": "failure", "message": "The operation was canceled." }
            ]),
        ),
    ]);

    succeeded(&setup.intake());

    let errors: Vec<serde_json::Value> = setup
        .published()
        .iter()
        .filter(|event| event.message.kind == "github.check_run.completed")
        .map(|event| event.message.data["error"].clone())
        .collect();
    assert_eq!(errors, [serde_json::Value::Null]);
}

#[test]
fn a_rerun_check_of_a_duplicate_workflow_run_counts_once_as_its_newest_run() {
    let runs = json!([
        check_run(1, "gate", 10, CI, FAILURE),
        check_run(2, "gate", 20, CI, FAILURE),
        check_run(3, "gate", 20, CI, SUCCESS),
    ]);
    assert_eq!(polled_checks("check-rerun", runs), (vec![(3, 0, 0)], 1));
}

#[test]
fn a_failure_nothing_superseded_stays_red() {
    let runs = json!([
        check_run(1, "gate", 10, CI, FAILURE),
        check_run(2, "lint", 10, CI, FAILURE),
        check_run(3, "gate", 20, CI, SUCCESS),
    ]);
    assert_eq!(
        polled_checks("check-real-red", runs),
        (vec![(2, 0, 1), (3, 0, 1)], 2)
    );
}

#[test]
fn a_cancelled_run_after_a_success_fails_nothing() {
    let runs = json!([
        check_run(1, "gate", 10, CI, SUCCESS),
        check_run(2, "gate", 20, CI, Some("CANCELLED")),
    ]);
    assert_eq!(
        polled_checks("check-newest-cancelled", runs),
        (vec![(1, 0, 0)], 1)
    );
}

#[test]
fn a_check_name_two_workflows_or_two_events_share_counts_apart() {
    for (name, other) in [
        ("check-workflows", (13, "pull_request")),
        ("check-events", (12, "push")),
    ] {
        let runs = json!([
            check_run(1, "gate", 10, CI, FAILURE),
            check_run(2, "gate", 20, Some(other), SUCCESS),
        ]);
        assert_eq!(
            polled_checks(name, runs),
            (vec![(1, 0, 1), (2, 0, 1)], 2),
            "{name}"
        );
    }
}

#[test]
fn a_running_newest_run_is_pending_and_a_running_superseded_one_is_not() {
    let runs = json!([
        check_run(1, "gate", 10, CI, FAILURE),
        check_run(2, "gate", 20, CI, None),
        check_run(3, "lint", 10, CI, None),
        check_run(4, "lint", 20, CI, SUCCESS),
    ]);
    assert_eq!(polled_checks("check-running", runs), (vec![(4, 1, 0)], 2));
}

#[test]
fn a_token_refused_the_workflows_still_polls_and_counts_suites_apart() {
    let setup = Setup::baseline("check-refused");
    let runs = json!([
        check_run(1, "gate", 10, None, FAILURE),
        check_run(2, "gate", 20, None, FAILURE),
        check_run(3, "gate", 20, None, SUCCESS),
    ]);
    let answer = setup.dir.join("pulls.json");
    write(
        &answer,
        &open_pulls(&[pull(43, false, json!([]), runs)]).to_string(),
    );
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n  *workflowRun*) echo 'gh: Resource not accessible by personal access token' >&2; exit 1 ;;\n  \"api graphql -F\"*) cat '{}' ;;\n  *) echo '[]' ;;\nesac\n",
        answer.display()
    );
    Setup::fake_gh(&setup.dir, &script);

    succeeded(&setup.intake());

    let published = setup.published();
    let checks: Vec<_> = published
        .iter()
        .filter(|event| event.message.kind == "github.check_run.completed")
        .map(|event| {
            (
                &event.message.data["github_id"],
                &event.message.data["origin"],
            )
        })
        .collect();
    assert_eq!(
        checks,
        [
            (&json!(1), &json!("suite:10")),
            (&json!(3), &json!("suite:20"))
        ]
    );
    assert_eq!(published.last().unwrap().message.data["failing"], 1);
}

#[test]
fn a_skipped_or_neutral_run_supersedes_nothing_that_ran() {
    for other in ["SKIPPED", "NEUTRAL"] {
        let other = Some(other);
        let polled = |name: &str, conclusions: &[Option<&str>]| {
            let runs = (1..).zip(conclusions);
            let runs = runs.map(|(id, conclusion)| check_run(id, "gate", id, CI, *conclusion));
            polled_checks(&format!("check-{name}"), runs.collect())
        };
        let red = polled("skip-red", &[FAILURE, other]);
        assert_eq!(red, (vec![(1, 0, 1)], 1));
        let green = polled("skip-green", &[FAILURE, SUCCESS, other]);
        assert_eq!(green, (vec![(2, 0, 0)], 1));
        let running = polled("skip-running", &[None, other]);
        assert_eq!(running, (vec![], 1));
        let alone = polled("skip-alone", &[other]);
        assert_eq!(alone, (vec![(1, 0, 0)], 1));
    }
}

#[test]
fn a_workflow_without_an_id_counts_as_its_suite() {
    let setup = Setup::baseline("check-null-workflow");
    let mut run = check_run(1, "gate", 10, CI, FAILURE);
    run["checkSuite"]["workflowRun"]["workflow"]["databaseId"] = json!(null);
    let mut no_suite = check_run(2, "lint", 10, None, FAILURE);
    no_suite["checkSuite"]["databaseId"] = json!(null);
    let open = open_pulls(&[pull(43, false, json!([]), json!([run, no_suite]))]);
    setup.answer(&[(OPEN_PULLS, open)]);

    succeeded(&setup.intake());

    let published = setup.published();
    let origins: Vec<_> = published
        .iter()
        .filter(|event| event.message.kind == "github.check_run.completed")
        .map(|event| event.message.data["origin"].clone())
        .collect();
    assert_eq!(origins, ["suite:10", "run:2"]);
}

#[test]
fn two_pull_requests_with_one_head_count_their_suites_apart() {
    let setup = Setup::baseline("check-shared-head");
    let runs = json!([
        check_run(1, "gate", 10, CI, FAILURE),
        check_run(2, "gate", 20, CI, SUCCESS),
    ]);
    let mut other = pull(44, false, json!([]), runs.clone());
    other["baseRefName"] = json!("release");
    let open = open_pulls(&[pull(43, false, json!([]), runs), other]);
    setup.answer(&[(OPEN_PULLS, open)]);

    succeeded(&setup.intake());

    let published = setup.published();
    let failing: Vec<_> = published
        .iter()
        .filter(|event| event.message.kind == "github.check_run.completed")
        .map(|event| event.message.data["failing"].clone())
        .collect();
    assert_eq!(failing, [1, 1, 1, 1]);
}

#[test]
fn a_check_counts_the_runs_past_the_first_page_as_pending() {
    let setup = Setup::baseline("pr-check-page");
    let completed = json!({
        "__typename": "CheckRun",
        "databaseId": 601,
        "name": "test",
        "status": "COMPLETED",
        "conclusion": "SUCCESS",
        "completedAt": "2026-11-17T12:05:00Z",
        "url": "u",
        "checkSuite": null
    });
    let mut pull = pull(43, false, json!([]), json!([completed]));
    pull["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["totalCount"] =
        json!(101);
    setup.answer(&[(OPEN_PULLS, open_pulls(&[pull]))]);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(published[1].message.data["runs"], 101);
    assert_eq!(published[2].message.data["pending"], 100);
    assert_eq!(published[2].message.data["failing"], 0);
}

#[test]
fn a_restart_requests_the_task_a_crash_left_out_for_a_pull_request() {
    let setup = Setup::new("pr-recover", &[]);
    succeeded(&setup.intake());
    let url = "https://github.com/owner/repo/pull/43";
    let source = Message::new(
        "github.pull_request.labeled",
        json!({
            "repo": "owner/repo",
            "pull_request": 43,
            "title": "Pull request 43",
            "url": url,
            "head_branch": "feature",
            "head_sha": "abc123",
            "base_branch": "main",
            "label": "agent",
            "actor": "someone",
            "time": "2026-11-17T10:00:00Z",
            "github_id": 101,
            "baseline": false,
            "triggers": ["agent-label"]
        }),
    )
    .subject("owner/repo#43")
    .link("pull_request", url);
    seed(&setup, &source);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(kinds(&published[1..]), ["factory.task.requested"]);
    assert_eq!(published[1].message.data["key"], "github:owner/repo#43");
}

#[test]
fn a_failing_graphql_query_publishes_nothing() {
    let setup = Setup::baseline("graphql-fails");
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n  \"api graphql\"*) echo 'GraphQL: rate limited' >&2; exit 1 ;;\n  \"api {EVENTS_PATH}\") echo '{}' ;;\n  *) echo '[]' ;;\nesac\n",
        json!([labeled(101, 42, "agent")])
    );
    Setup::fake_gh(&setup.dir, &script);

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(setup.published().len(), 1);
}

#[test]
fn only_the_last_close_of_a_merged_pull_request_is_merged() {
    let setup = Setup::baseline("pr-reopened");
    setup.answer(&[
        (
            EVENTS_PATH,
            json!([
                pull_event(103, 43, "closed", None),
                pull_event(102, 43, "reopened", None),
                pull_event(101, 43, "closed", None),
            ]),
        ),
        (PULLS, pulls(&[pull(43, true, json!([]), json!([]))])),
    ]);

    succeeded(&setup.intake());

    let merged: Vec<_> = setup.published()[1..]
        .iter()
        .map(|m| m.message.data["merged"].clone())
        .collect();
    assert_eq!(merged, [json!(false), json!(true)]);
}

#[test]
fn reviews_publish_before_the_close_that_ends_their_polling() {
    let setup = Setup::baseline("pr-close-order");
    let review = json!([{
        "databaseId": 501,
        "state": "APPROVED",
        "submittedAt": "2026-11-17T12:00:00Z",
        "url": "u",
        "author": null
    }]);
    setup.answer(&[
        (EVENTS_PATH, json!([pull_event(103, 43, "closed", None)])),
        (PULLS, pulls(&[pull(43, true, review, json!([]))])),
    ]);

    succeeded(&setup.intake());

    assert_eq!(
        kinds(&setup.published()[1..]),
        [
            "github.pull_request_review.submitted",
            "github.pull_request.closed"
        ]
    );
}
