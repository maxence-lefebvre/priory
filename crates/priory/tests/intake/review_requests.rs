use super::*;

#[test]
fn a_first_review_request_poll_is_a_baseline_that_requests_no_task() {
    let setup = Setup::reviews("review-baseline", &[("acme/app", 7)]);

    let published = setup.published();
    assert_eq!(kinds(&published), ["github.pull_request.review_requested"]);
    assert_eq!(published[0].message.data["baseline"], true);
    assert_eq!(published[0].message.data["triggers"], json!([]));
    let marker = setup.output().pop().unwrap().message;
    assert_eq!(marker.kind, "factory.intake.baseline");
    assert_eq!(marker.data["stream"], "github.review_requests:sam");
}

const REVIEW_KEY: &str = "github:acme/app:pulls/7:review:sam";

#[test]
fn a_new_review_request_publishes_the_event_and_creates_its_task() {
    let setup = Setup::reviews("review-requested", &[]);
    setup.requested(&[("acme/app", 7)]);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        [
            "github.pull_request.review_requested",
            "factory.task.requested"
        ]
    );
    let (source, task) = (&published[0].message, &published[1].message);
    assert_eq!(source.data["since"], source.data["time"]);
    let mut data = timeless(source);
    data.as_object_mut().unwrap().remove("since");
    assert_eq!(
        data,
        json!({
            "repo": "acme/app",
            "pull_request": 7,
            "title": "Tidy the parser",
            "url": "https://github.com/acme/app/pull/7",
            "author": "alice",
            "reviewer": "sam",
            "baseline": false,
            "triggers": ["review"]
        })
    );
    assert_eq!(source.subject.as_deref(), Some("acme/app#7"));
    assert_eq!(task.data["key"], REVIEW_KEY);
    assert_eq!(task.data["repo"], "acme/app");
    let routed: Vec<[String; 2]> = setup
        .inbox()
        .into_iter()
        .filter(|row| row[1] != "factory.intake.baseline")
        .map(|row| [row[3].clone(), row[4].clone()])
        .collect();
    assert_eq!(
        routed,
        [["-", "ignored"], ["1", "created"]].map(|row| row.map(str::to_owned))
    );
    assert_eq!(
        setup.task_states(),
        [[REVIEW_KEY, "queued"].map(str::to_owned)]
    );
}

/// A review request search answer of `pulls`, out of `total`.
fn search_page(pulls: std::ops::Range<u64>, total: u64) -> serde_json::Value {
    let items: Vec<serde_json::Value> = pulls
        .map(|number| {
            json!({
                "number": number,
                "title": "Tidy the parser",
                "html_url": format!("https://github.com/acme/app/pull/{number}"),
                "repository_url": "https://api.github.com/repos/acme/app",
                "user": { "login": "alice" },
            })
        })
        .collect();
    json!({ "total_count": total, "incomplete_results": false, "items": items })
}

#[test]
fn a_review_request_poll_reads_every_page_of_the_search() {
    let setup = Setup::reviews("review-pages", &[]);
    setup.answer(&[
        (
            &format!("{REVIEW_SEARCH}&page=2"),
            search_page(101..151, 150),
        ),
        (REVIEW_SEARCH, search_page(1..101, 150)),
    ]);

    succeeded(&setup.intake());

    let requested = setup
        .published()
        .iter()
        .filter(|stored| stored.message.kind == "github.pull_request.review_requested")
        .count();
    assert_eq!(requested, 150);
}

#[test]
fn a_review_request_to_a_team_of_the_reviewer_creates_its_task() {
    let setup = Setup::reviews("review-team", &[]);
    write(
        &setup.dir.join("factory/triggers/review.toml"),
        &format!("{REVIEW_TRIGGER}teams = [\"acme/core\"]\n"),
    );
    let team = "search/issues?q=is%3Apr+is%3Aopen+team-review-requested%3Aacme%2Fcore&per_page=100";
    setup.answer(&[
        (team, search_page(7..8, 1)),
        (REVIEW_SEARCH, search_page(0..0, 0)),
    ]);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        [
            "github.pull_request.review_requested",
            "factory.task.requested"
        ]
    );
    assert_eq!(published[1].message.data["key"], REVIEW_KEY);
}

#[test]
fn a_review_request_whose_repository_is_not_owner_slash_name_is_dropped() {
    let setup = Setup::reviews("review-bad-repo", &[]);
    setup.requested(&[("acme/..", 8), ("acme/app", 7)]);

    succeeded(&setup.intake());

    let subjects: Vec<_> = setup
        .published()
        .iter()
        .map(|stored| stored.message.subject.clone().unwrap_or_default())
        .collect();
    assert_eq!(subjects, ["acme/app#7", REVIEW_KEY]);
}

#[test]
fn a_removed_review_request_publishes_the_event_and_withdraws_its_task() {
    let setup = Setup::reviews("review-removed", &[]);
    setup.requested(&[("acme/app", 7)]);
    succeeded(&setup.intake());
    setup.inbox();
    setup.requested(&[]);

    succeeded(&setup.intake());

    let removed = setup.published().pop().unwrap().message;
    assert_eq!(removed.kind, "github.pull_request.review_request_removed");
    assert_eq!(removed.data["reviewer"], "sam");
    assert_eq!(removed.data["triggers"], json!([]));
    let mut inbox = setup.inbox();
    inbox.retain(|row| row[1] != "factory.intake.baseline");
    let last = inbox.pop().unwrap();
    assert_eq!(last[1], "github.pull_request.review_request_removed");
    assert_eq!([&last[3], &last[4]], ["1", "withdrew"]);
    assert_eq!(
        setup.task_states(),
        [[REVIEW_KEY, "dropped"].map(str::to_owned)]
    );
}

#[test]
fn a_review_re_request_reaches_the_same_task() {
    let setup = Setup::reviews("review-re-requested", &[]);
    setup.requested(&[("acme/app", 7), ("acme/app", 8)]);
    succeeded(&setup.intake());
    // Sam reviews 7, which leaves the set, and the author asks again.
    setup.requested_after(&[("acme/app", 8)], &["2999-01-01T00:00:00Z"]);
    succeeded(&setup.intake());
    setup.requested(&[("acme/app", 7), ("acme/app", 8)]);

    succeeded(&setup.intake());

    let routed: Vec<[String; 3]> = setup
        .inbox()
        .into_iter()
        .filter(|row| row[2].starts_with("github:acme/app:pulls/7") || row[2] == "acme/app#7")
        .map(|row| [row[1].clone(), row[3].clone(), row[4].clone()])
        .collect();
    // A queued task has no turn to wake: the request coalesces into it.
    assert_eq!(
        routed[routed.len() - 3..],
        [
            ["github.pull_request.review_request_removed", "1", "kept"],
            ["github.pull_request.review_requested", "1", "kept"],
            ["factory.task.requested", "1", "coalesced"],
        ]
        .map(|row| row.map(str::to_owned))
    );
    let tasks = setup.task_states();
    assert_eq!(tasks.len(), 2, "{tasks:?}");
    assert_eq!(tasks[0], [REVIEW_KEY, "queued"].map(str::to_owned));
}

#[test]
fn a_failed_review_search_publishes_nothing_and_removes_nothing() {
    let setup = Setup::reviews("review-failed", &[("acme/app", 7)]);
    let before = setup.output().len();
    Setup::fake_gh(&setup.dir, "#!/bin/sh\necho 'HTTP 502' >&2\nexit 1\n");

    let output = setup.intake();

    assert!(!output.status.success());
    assert_eq!(setup.output().len(), before);
    setup.requested(&[("acme/app", 7)]);
    succeeded(&setup.intake());
    assert_eq!(setup.output().len(), before, "7 never left the set");
}

#[test]
fn a_review_request_on_a_pull_request_gone_from_github_is_removed_unreviewed() {
    let setup = Setup::reviews("review-gone", &[("acme/app", 7)]);
    let empty = json!({ "total_count": 0, "incomplete_results": false, "items": [] });
    let answer = setup.dir.join("empty-search.json");
    write(&answer, &empty.to_string());
    Setup::fake_gh(
        &setup.dir,
        &format!(
            "#!/bin/sh\ncase \"$*\" in\n  \"api search/\"*) cat '{}' ;;\n  *) echo 'gh: Could not resolve to a Repository with the name acme/app.' >&2; exit 1 ;;\nesac\n",
            answer.display()
        ),
    );

    succeeded(&setup.intake());

    let removed = setup.published().pop().unwrap().message;
    assert_eq!(removed.kind, "github.pull_request.review_request_removed");
    assert_eq!(removed.data["reviewed"], false);
}

#[test]
fn a_review_request_a_crash_left_without_its_marker_still_leaves_and_asks_again() {
    let setup = Setup::reviews("review-crash", &[]);
    // The crash stopped after the event of pull request 7, before its task request and marker.
    seed(
        &setup,
        &Message::new(
            "github.pull_request.review_requested",
            json!({
                "repo": "acme/app",
                "pull_request": 7,
                "title": "Tidy the parser",
                "url": "https://github.com/acme/app/pull/7",
                "author": "alice",
                "since": "2026-11-20T09:00:00Z",
                "reviewer": "sam",
                "time": "2026-11-20T09:00:00Z",
                "baseline": false,
                "triggers": ["review"]
            }),
        )
        .subject("acme/app#7"),
    );
    setup.requested(&[]);

    succeeded(&setup.intake());
    setup.requested(&[("acme/app", 7)]);
    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        [
            "github.pull_request.review_requested",
            "factory.task.requested",
            "github.pull_request.review_request_removed",
            "github.pull_request.review_requested",
            "factory.task.requested",
        ]
    );
    assert_eq!(published[1].message.data["key"], REVIEW_KEY);
    assert_eq!(published[2].message.data["since"], "2026-11-20T09:00:00Z");
}

#[test]
fn a_review_request_trigger_with_repos_starts_tasks_only_in_those_repositories() {
    let setup = Setup::new("review-repos", &[]);
    fs::remove_file(setup.dir.join("factory/triggers/agent-label.toml")).unwrap();
    write(
        &setup.dir.join("factory/triggers/review.toml"),
        &format!("{REVIEW_TRIGGER}backfill = true\nrepos = [\"Acme/Widgets\"]\n"),
    );
    setup.requested(&[("acme/widgets", 1), ("other/thing", 2)]);
    succeeded(&setup.intake());
    setup.requested(&[
        ("acme/widgets", 1),
        ("acme/widgets", 3),
        ("other/thing", 2),
        ("other/thing", 4),
    ]);

    succeeded(&setup.intake());

    let tasks: Vec<_> = setup
        .published()
        .iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .map(|stored| stored.message.data["key"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        tasks,
        [
            "github:acme/widgets:pulls/1:review:sam",
            "github:acme/widgets:pulls/3:review:sam"
        ]
    );
    let requests = setup
        .published()
        .iter()
        .filter(|stored| stored.message.kind == "github.pull_request.review_requested")
        .count();
    assert_eq!(requests, 4);
}

#[test]
fn a_team_review_request_outside_the_triggers_repos_starts_no_task() {
    let setup = Setup::new("review-team-repos", &[]);
    fs::remove_file(setup.dir.join("factory/triggers/agent-label.toml")).unwrap();
    write(
        &setup.dir.join("factory/triggers/review.toml"),
        &format!("{REVIEW_TRIGGER}teams = [\"acme/core\"]\nrepos = [\"acme/widgets\"]\n"),
    );
    let team = "search/issues?q=is%3Apr+is%3Aopen+team-review-requested%3Aacme%2Fcore&per_page=100";
    let page = |pulls: &[(&str, u64)]| {
        let items: Vec<_> = pulls
            .iter()
            .map(|(repo, number)| {
                json!({
                    "number": number,
                    "title": "Tidy the parser",
                    "html_url": format!("https://github.com/{repo}/pull/{number}"),
                    "repository_url": format!("https://api.github.com/repos/{repo}"),
                    "user": { "login": "alice" },
                })
            })
            .collect();
        json!({ "total_count": items.len(), "incomplete_results": false, "items": items })
    };
    let reviews =
        json!({ "data": { "repository": { "pullRequest": { "reviews": { "nodes": [] } } } } });
    setup.answer(&[
        (team, page(&[])),
        (REVIEW_SEARCH, page(&[])),
        ("graphql", reviews.clone()),
    ]);
    succeeded(&setup.intake());
    setup.answer(&[
        (team, page(&[("other/thing", 2), ("acme/widgets", 1)])),
        (REVIEW_SEARCH, page(&[])),
        ("graphql", reviews),
    ]);

    succeeded(&setup.intake());

    let published = setup.published();
    let tasks: Vec<_> = published
        .iter()
        .filter(|stored| stored.message.kind == "factory.task.requested")
        .map(|stored| stored.message.data["key"].as_str().unwrap())
        .collect();
    assert_eq!(tasks, ["github:acme/widgets:pulls/1:review:sam"]);
    let requests = published
        .iter()
        .filter(|stored| stored.message.kind == "github.pull_request.review_requested")
        .count();
    assert_eq!(requests, 2);
}
