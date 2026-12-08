use super::*;

#[test]
fn a_504_from_the_graphql_query_is_retried_in_the_same_poll() {
    let setup = Setup::baseline("gh-504-once");
    setup.fail_first(
        "graphql",
        1,
        "gh: HTTP 504",
        &[(EVENTS_PATH, json!([labeled(101, 42, "agent")]))],
    );

    succeeded(&setup.intake());

    assert_eq!(setup.calls("graphql"), 2);
    assert_eq!(
        kinds(&setup.published()[1..]),
        ["github.issues.labeled", "factory.task.requested"]
    );
    assert!(reports(&setup.desk()).is_empty());
    assert_eq!(setup.desk()["intake"], serde_json::Value::Null);
}

#[test]
fn a_graphql_timeout_and_a_rest_502_are_retried_too() {
    let setup = Setup::baseline("gh-timeout-once");
    setup.fail_first(
        "graphql",
        1,
        "GraphQL: Something went wrong while executing your query. This may be the result of a timeout, or it could be a GitHub bug.",
        &[],
    );
    succeeded(&setup.intake());
    assert_eq!(setup.calls("graphql"), 2);

    setup.fail_first(EVENTS_PATH, 1, "HTTP 502: Bad Gateway", &[]);
    succeeded(&setup.intake());
    assert_eq!(setup.calls(EVENTS_PATH), 2);
}

#[test]
fn a_504_that_outlasts_the_smaller_pages_and_two_retries_fails_the_poll() {
    let setup = Setup::baseline("gh-504-thrice");
    setup.fail_first("graphql", 6, "gh: HTTP 504", &[]);

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(setup.calls("graphql"), 6, "25, 12, 6, then 3 three times");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("gh api graphql failed: gh: HTTP 504"),
        "{output:?}"
    );
}

/// A fake `gh` with two pages of open pull requests, 43 then 44, whose first call for the second
/// runs `failure`. `gh.log` holds each GraphQL call's `first` and cursor.
fn paged(setup: &Setup, failure: &str) {
    let page = |number, info| {
        let nodes = [pull(number, false, json!([]), json!([]))];
        json!({ "data": { "repository": { "pullRequests": { "pageInfo": info, "nodes": nodes } } } })
    };
    let first = page(43, json!({ "hasNextPage": true, "endCursor": "c1" }));
    let second = page(44, json!({ "hasNextPage": false, "endCursor": "c2" }));
    write(&setup.dir.join("first.json"), &first.to_string());
    write(&setup.dir.join("second.json"), &second.to_string());
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n  \"api graphql -F\"*endCursor=c1*) echo \"$4 c1\" >> '{0}/gh.log'\n    \
         [ -f '{0}/failed' ] || {{ touch '{0}/failed'; {failure}; }}\n    cat '{0}/second.json' ;;\n  \
         \"api graphql -F\"*) echo \"$4\" >> '{0}/gh.log'; cat '{0}/first.json' ;;\n  *) echo '[]' ;;\nesac\n",
        setup.dir.display()
    );
    Setup::fake_gh(&setup.dir, &script);
}

/// The pull requests of the snapshots a poll published, whose heads had no check run.
fn snapshot_pulls(setup: &Setup) -> Vec<serde_json::Value> {
    let published = setup.published();
    let snapshots = published
        .iter()
        .filter(|event| event.message.kind == "github.pull_request.check_runs");
    snapshots
        .map(|event| event.message.data["pull_request"].clone())
        .collect()
}

#[test]
fn a_page_github_fails_or_truncates_is_asked_again_with_half_as_many_from_the_same_cursor() {
    for (name, failure) in [
        ("page-504", "echo 'gh: HTTP 504' >&2; exit 1"),
        ("page-502", "echo 'HTTP 502: Bad Gateway' >&2; exit 1"),
        (
            "page-cut-gh",
            "echo 'unexpected end of JSON input' >&2; exit 1",
        ),
        ("page-cut", "echo '{\"data\": {'; exit 0"),
    ] {
        let setup = Setup::baseline(name);
        paged(&setup, failure);
        for page in ["first.json", "second.json"] {
            let old = fs::read_to_string(setup.dir.join(page)).unwrap();
            let old = old.replace("2999-01-01", "2020-01-01");
            write(&setup.dir.join(page), &old);
        }

        succeeded(&setup.intake());

        let log = fs::read_to_string(setup.dir.join("gh.log")).unwrap();
        assert_eq!(log, "first=25\nfirst=25 c1\nfirst=12 c1\n", "{name}");
        assert_eq!(snapshot_pulls(&setup), [43, 44], "{name}");
    }
}

#[test]
fn a_page_that_names_no_next_cursor_fails_the_poll() {
    let setup = Setup::baseline("page-no-cursor");
    paged(&setup, "true");
    let answer = fs::read_to_string(setup.dir.join("second.json")).unwrap();
    let answer = answer.replace("\"hasNextPage\":false", "\"hasNextPage\":true");
    write(
        &setup.dir.join("second.json"),
        &answer.replace("\"c2\"", "\"c1\""),
    );

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    assert!(snapshot_pulls(&setup).is_empty());
}

#[test]
fn a_by_number_query_that_failed_sets_no_page_size_of_the_repository() {
    let setup = Setup::baseline("page-by-number");
    let numbers: Vec<u64> = (43..53).collect();
    let issues: Vec<_> = numbers.iter().map(|number| pull_issue(*number)).collect();
    let named: Vec<_> = numbers
        .iter()
        .map(|number| pull(*number, false, json!([]), json!([])))
        .collect();
    setup.fail_first(
        "graphql -f",
        1,
        "gh: HTTP 504",
        &[(ISSUES_PATH, json!(issues)), (PULLS, pulls(&named))],
    );
    let gh = setup.dir.join("bin/gh");
    let log = setup.dir.join("gh.log");
    let script = fs::read_to_string(&gh).unwrap().replacen(
        "#!/bin/sh\n",
        &format!(
            "#!/bin/sh\n[ \"$2 $3\" = 'graphql -F' ] && echo \"$4\" >> '{}'\n",
            log.display()
        ),
        1,
    );
    Setup::fake_gh(&setup.dir, &script);

    succeeded(&setup.intake());

    assert_eq!(
        setup.calls("graphql -f"),
        3,
        "ten that failed, then five twice"
    );
    assert_eq!(fs::read_to_string(log).unwrap(), "first=25\n");
}

/// A fake `gh` with `pages` pages of one open pull request each, 101 and up, whose call numbers for
/// `failing` answer a 504. `gh.log` holds each GraphQL call's `first`.
fn many_pages(setup: &Setup, pages: u64, failing: &[u64]) {
    for page in 0..pages {
        let info =
            json!({ "hasNextPage": page + 1 < pages, "endCursor": format!("c{}", page + 1) });
        let nodes = [pull(101 + page, false, json!([]), json!([]))];
        let answer = json!({ "data": { "repository": { "pullRequests": { "pageInfo": info, "nodes": nodes } } } });
        write(
            &setup.dir.join(format!("page-c{page}.json")),
            &answer.to_string(),
        );
    }
    let failing = failing.iter().map(u64::to_string).collect::<Vec<_>>();
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n  \"api graphql -F\"*)\n    echo \"${{4#first=}}\" >> '{0}/gh.log'\n    \
         case $(($(wc -l < '{0}/gh.log'))) in {1}) echo 'gh: HTTP 504' >&2; exit 1 ;; esac\n    \
         cursor=c0\n    for arg; do case \"$arg\" in endCursor=*) cursor=${{arg#endCursor=}} ;; esac; done\n    \
         cat \"{0}/page-$cursor.json\" ;;\n  *) echo '[]' ;;\nesac\n",
        setup.dir.display(),
        failing.join("|"),
    );
    Setup::fake_gh(&setup.dir, &script);
}

/// The sizes `gh.log` holds, each with how many calls in a row asked for it.
fn asked_sizes(setup: &Setup) -> Vec<(u64, u64)> {
    let log = fs::read_to_string(setup.dir.join("gh.log")).unwrap();
    let mut asked: Vec<(u64, u64)> = Vec::new();
    for size in log.lines().map(|size| size.parse().unwrap()) {
        match asked.last_mut() {
            Some((last, calls)) if *last == size => *calls += 1,
            _ => asked.push((size, 1)),
        }
    }
    asked
}

#[test]
fn a_smaller_page_rises_again_after_20_pages_that_answer() {
    let setup = Setup::baseline("page-raised");
    many_pages(&setup, 65, &[1, 2, 3]);

    succeeded(&setup.intake());

    let asked = [
        (25, 1),
        (12, 1),
        (6, 1),
        (3, 21),
        (7, 20),
        (15, 20),
        (25, 4),
    ];
    assert_eq!(asked_sizes(&setup), asked);
}

#[test]
fn a_raised_page_that_fails_shrinks_again_for_20_more() {
    let setup = Setup::baseline("page-raise-fails");
    many_pages(&setup, 43, &[1, 2, 3, 25]);

    succeeded(&setup.intake());

    let asked = [(25, 1), (12, 1), (6, 1), (3, 21), (7, 1), (3, 21), (7, 1)];
    assert_eq!(asked_sizes(&setup), asked);
}

#[test]
fn a_client_error_is_not_retried() {
    let setup = Setup::baseline("gh-404-no-retry");
    setup.fail_first(EVENTS_PATH, 1, "HTTP 404: Not Found", &[]);

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(setup.calls(EVENTS_PATH), 1);
}

#[test]
fn a_failed_poll_and_its_recovery_move_the_revision_and_a_repeated_good_poll_does_not() {
    let setup = Setup::new("intake-revision", &[]);
    succeeded(&setup.intake());
    let revision = || setup.desk()["revision"].as_i64().unwrap();
    let polled = revision();

    succeeded(&setup.intake());
    let repeated = revision();
    Setup::fake_gh(&setup.dir, "#!/bin/sh\necho 'HTTP 502' >&2\nexit 1\n");
    setup.intake();
    let failed = revision();
    setup.answer(&[]);
    succeeded(&setup.intake());
    let recovered = revision();

    assert_eq!(repeated, polled);
    assert!(failed > repeated, "{failed} after {repeated}");
    assert!(recovered > failed, "{recovered} after {failed}");
}

#[test]
fn an_intake_that_has_not_polled_for_five_minutes_shows_a_banner() {
    let setup = Setup::new("intake-stopped", &[]);

    succeeded(&setup.intake_at("2026-01-01T00:00:00Z"));

    assert_eq!(
        setup.desk()["intake"],
        "the intake has not polled since 2026-01-01T00:00:00Z: waits on GitHub, Linear and Slack cannot fire"
    );
}

impl Setup {
    /// A runner whose local intake was retired on 2026-12-02 with a failing Slack source, and
    /// whose intake now runs elsewhere and publishes its polls on the log.
    fn retired_local_intake(name: &str) -> Self {
        let setup = Setup::new(name, &[]);
        succeeded(&setup.intake_at("2026-12-02T08:11:27Z"));
        rusqlite::Connection::open(setup.dir.join("priory.db"))
            .unwrap()
            .execute(
                "INSERT INTO intake_sources (host, source, polled, error, failing_since)
                 VALUES ('runner', 'slack', '2026-12-02T08:11:27Z', 'not_authed', '2026-12-02T08:00:00Z')",
                [],
            )
            .unwrap();
        assert_eq!(
            setup.desk()["intake"],
            "the intake has not polled since 2026-12-02T08:11:27Z: waits on GitHub, Linear and Slack cannot fire"
        );
        setup
    }

    /// The remote intake's poll `ago` back, as it publishes it, then this runner's daemon reading
    /// the log. Returns the poll's time as the banner prints it.
    fn remote_polled(&self, ago: jiff::SignedDuration, sources: serde_json::Value) -> String {
        let at = jiff::Timestamp::now() - ago;
        let second = at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
        let polled = Message::new(
            "factory.intake.polled",
            json!({ "host": "diocese", "sources": sources }),
        )
        .subject("intake")
        .time(second.parse().unwrap());
        conform::conforms(&serde_json::to_value(&polled).unwrap());
        Bus::open(&self.dir.join("bus.db"))
            .unwrap()
            .publish("factory.intake", &polled)
            .unwrap();
        let daemon = harness::priory()
            .args(["daemon", "--once"])
            .arg(self.dir.join("factory"))
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .output()
            .unwrap();
        succeeded(&daemon);
        second
    }
}

#[test]
fn a_runner_fed_by_a_remote_intake_shows_no_banner_for_its_retired_local_intake() {
    let setup = Setup::retired_local_intake("remote-intake-polls");

    setup.remote_polled(
        jiff::SignedDuration::ZERO,
        json!({ "github": null, "linear": null }),
    );

    assert_eq!(setup.desk()["intake"], serde_json::Value::Null);
}

#[test]
fn a_remote_intake_that_stopped_polling_shows_a_banner() {
    let setup = Setup::retired_local_intake("remote-intake-stopped");

    let at = setup.remote_polled(
        jiff::SignedDuration::from_mins(10),
        json!({ "github": null }),
    );

    assert_eq!(
        setup.desk()["intake"],
        format!(
            "the intake has not polled since {at}: waits on GitHub, Linear and Slack cannot fire"
        )
    );
}

#[test]
fn a_remote_intake_failing_to_poll_github_shows_a_banner() {
    let setup = Setup::retired_local_intake("remote-intake-fails");

    let at = setup.remote_polled(
        jiff::SignedDuration::ZERO,
        json!({ "github": "HTTP 502: Bad Gateway" }),
    );

    assert_eq!(
        setup.desk()["intake"],
        format!("the intake on diocese retries github since {at}: HTTP 502: Bad Gateway")
    );
}

#[test]
fn a_gh_call_past_the_command_timeout_is_killed_and_the_poll_fails() {
    let setup = Setup::new("gh-hangs", &[]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\ncommand_timeout = \"1s\"\n",
    );
    // A child that ignores TERM keeps stdout open, so only killing the whole group ends the call.
    Setup::fake_gh(
        &setup.dir,
        "#!/bin/sh\n(trap '' TERM; sleep 60) & sleep 60\n",
    );
    let started = std::time::Instant::now();

    let output = setup.intake();

    assert!(
        started.elapsed() < std::time::Duration::from_secs(30),
        "took {:?}: {output:?}",
        started.elapsed()
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("priory intake: gh api {EVENTS_PATH} timed out after 1s\n")
    );
    assert!(setup.published().is_empty());
}

#[test]
fn a_failing_repository_still_lets_the_others_publish() {
    let setup = Setup::new("gh-one-fails", &[]);
    write(
        &setup.dir.join("factory/triggers/other.toml"),
        &TRIGGER.replace("owner/repo", "other/repo"),
    );
    let events = setup.dir.join("other-events.json");
    write(
        &events,
        &json!([labeled(100, 41, "agent")])
            .to_string()
            .replace("owner/repo", "other/repo"),
    );
    Setup::fake_gh(
        &setup.dir,
        &format!(
            "#!/bin/sh\ncase \"$*\" in\n  *owner/repo*) echo 'HTTP 404: Not Found' >&2; exit 1 ;;\n  *other/repo/issues/events*) cat '{}' ;;\n  *) echo '[]' ;;\nesac\n",
            events.display()
        ),
    );

    let output = setup.intake();

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("priory intake: gh api {EVENTS_PATH} failed: HTTP 404: Not Found\n")
    );
    let subjects: Vec<_> = setup
        .published()
        .into_iter()
        .map(|stored| stored.message.subject.unwrap_or_default())
        .collect();
    assert_eq!(subjects, ["other/repo#41"]);
}

#[test]
fn a_backfill_trigger_requests_tasks_for_the_first_poll() {
    let setup = Setup::new(
        "opened",
        &[(
            ISSUES_PATH,
            json!([{
                "id": 9042,
                "number": 42,
                "title": "Fix the thing",
                "html_url": "https://github.com/owner/repo/issues/42",
                "user": { "login": "sam" },
                "created_at": "2026-11-17T09:00:00Z"
            }, {
                "id": 9041,
                "number": 41,
                "title": "A pull request",
                "html_url": "https://github.com/owner/repo/pull/41",
                "user": { "login": "sam" },
                "created_at": "2026-11-17T08:00:00Z",
                "pull_request": { "url": "https://api.github.com/repos/owner/repo/pulls/41" }
            }]),
        )],
    );

    write(
        &setup.dir.join("factory/triggers/opened.toml"),
        "source = \"github\"\nrepo = \"owner/repo\"\non = \"issues.opened\"\nworkflow = \"implement\"\nbackfill = true\n",
    );

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        [
            "github.pull_request.opened",
            "github.issues.opened",
            "factory.task.requested"
        ]
    );
    assert_eq!(published[2].message.data["trigger"], "opened");
    assert_eq!(
        published[1].message.data,
        json!({
            "repo": "owner/repo",
            "issue": 42,
            "title": "Fix the thing",
            "url": "https://github.com/owner/repo/issues/42",
            "actor": "sam",
            "time": "2026-11-17T09:00:00Z",
            "github_id": 9042,
            "baseline": true,
            "triggers": ["opened"]
        })
    );
}

#[test]
fn polling_resumes_where_it_stopped() {
    let setup = Setup::new("resume", &[(EVENTS_PATH, json!([labeled(101, 42, "bug")]))]);
    succeeded(&setup.intake());
    let full: Vec<_> = (0..100).map(|n| labeled(300 - n, 60, "bug")).collect();
    let second = json!([labeled(200, 50, "bug"), labeled(101, 42, "bug")]);
    let page_two = "repos/owner/repo/issues/events?per_page=100&page=2";
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n  \"api {EVENTS_PATH}\") echo '{}' ;;\n  \"api {page_two}\") echo '{}' ;;\n  *) echo '[]' ;;\nesac\n",
        json!(full),
        second
    );
    Setup::fake_gh(&setup.dir, &script);

    succeeded(&setup.intake());

    assert_eq!(setup.published().len(), 102);
}

#[test]
fn a_restart_requests_the_tasks_a_crash_left_out() {
    let setup = Setup::new("recover", &[]);
    succeeded(&setup.intake());
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    let source = labeled_source(101, false, json!(["agent-label"]));
    bus.publish("factory.intake", &source).unwrap();

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        ["github.issues.labeled", "factory.task.requested"]
    );
    assert_eq!(published[1].message.data["source"], source.id.to_string());
    assert_eq!(published[1].message.data["key"], "github:owner/repo#42");
}

#[test]
fn a_trigger_added_later_gets_no_task_for_events_already_dispatched() {
    let setup = Setup::baseline("added-trigger");
    setup.answer(&[(
        EVENTS_PATH,
        json!([labeled(101, 42, "agent"), labeled(100, 41, "bug")]),
    )]);
    succeeded(&setup.intake());
    let before = setup.published().len();
    write(
        &setup.dir.join("factory/triggers/agent-label-too.toml"),
        TRIGGER,
    );
    setup.answer(&[]);

    succeeded(&setup.intake());

    assert_eq!(setup.published().len(), before);
}

#[test]
fn a_first_poll_with_no_events_still_sets_the_baseline() {
    let setup = Setup::new("empty-baseline", &[]);
    succeeded(&setup.intake());
    setup.answer(&[(EVENTS_PATH, json!([labeled(101, 42, "agent")]))]);

    succeeded(&setup.intake());

    let tasks = kinds(&setup.published())
        .into_iter()
        .filter(|kind| *kind == "factory.task.requested")
        .count();
    assert_eq!(tasks, 1);
}
