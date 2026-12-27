//! A task's pull request description over HTTP (docs/reference/serve.md, "Description").

use super::*;

/// Task 1 opened pull request owner/repo#43 from its branch, at head `abc`. Task 2 only owns #44,
/// which it opened from no branch of its own.
fn opened(setup: &mut Setup) -> String {
    let db = setup.db();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source, repo, branch) VALUES
           (1, 'cli:docs-1', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-1', 'owner/repo', 'priory/1'),
           (2, 'cli:docs-2', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-2', 'owner/repo', 'priory/2');
         INSERT INTO owns (task, resource) VALUES (1, 'github:owner/repo#43'), (2, 'github:owner/repo#44');
         INSERT INTO pull_requests (task, resource, branch, base) VALUES (1, 'github:owner/repo#43', 'priory/1', 'main');",
    )
    .unwrap();
    let opened = json!({ "repo": "owner/repo", "pull_request": 43, "head_sha": "abc", "title": "Fix the docs" });
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES ('opened', 'github.pull_request.opened', 'owner/repo#43', '2026-11-17T10:00:00Z', ?1, '[]', 'ignored')",
        [opened.to_string()],
    )
    .unwrap();
    let other = json!({ "repo": "owner/repo", "pull_request": 44, "head_sha": "def", "title": "Not task 2's" });
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES ('other', 'github.pull_request.opened', 'owner/repo#44', '2026-11-17T10:00:00Z', ?1, '[]', 'ignored')",
        [other.to_string()],
    )
    .unwrap();
    setup.start(&["serve", &setup.factory()])
}

fn pull(setup: &Setup, body: &str) {
    let read =
        json!({ "body": body, "head": { "sha": "abc" }, "updated_at": "2026-11-17T10:05:00Z" });
    fs::write(setup.dir.join("fake/pull"), read.to_string()).unwrap();
}

fn calls(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("fake/gh.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains("repos/owner/repo/pulls/43"))
        .count()
}

#[test]
fn an_open_pull_requests_description_comes_from_github_and_is_read_again_after_a_minute_at_most() {
    let mut setup = Setup::new("description-open", SERVE);
    let address = opened(&mut setup);
    pull(
        &setup,
        "## Summary\n\n<img src=x onerror=alert(1)> stays text for the page.",
    );

    let read = api(&address, "/api/tasks/1/description");
    assert_eq!(read["state"], "ready", "{read}");
    assert_eq!(read["source"], "github");
    assert_eq!(
        read["body"],
        "## Summary\n\n<img src=x onerror=alert(1)> stays text for the page."
    );
    assert_eq!(
        (read["head"].as_str(), read["at"].as_str()),
        (Some("abc"), Some("2026-11-17T10:05:00Z"))
    );
    assert_eq!(
        (
            read["repo"].as_str(),
            read["number"].as_u64(),
            read["cut"].as_bool()
        ),
        (Some("owner/repo"), Some(43), Some(false))
    );
    assert_eq!(read["url"], "https://github.com/owner/repo/pull/43");

    pull(&setup, "changed");
    assert_eq!(
        api(&address, "/api/tasks/cli%3Adocs-1/description")["body"],
        read["body"],
        "by its key, from memory"
    );
    assert_eq!(calls(&setup), 1, "one read of GitHub");

    let none = api(&address, "/api/tasks/2/description");
    assert_eq!(
        none,
        json!({ "state": "none", "reason": "the task has no pull request" }),
        "#44 is not of task 2's branch, so its description never sits over task 2's diff"
    );
    let (status, _) = get(&address, "/api/tasks/9/description", Some(TOKEN));
    assert_eq!(status, 404);
    let (status, _) = get(&address, "/api/tasks/1/description?full=1", Some(TOKEN));
    assert_eq!(status, 400);
}

#[test]
fn a_failed_github_read_says_so_and_a_long_body_is_cut_on_a_character() {
    let mut setup = Setup::new("description-failed", SERVE);
    let address = opened(&mut setup);
    fs::write(setup.dir.join("fake/pull-fail"), "").unwrap();

    let failed = api(&address, "/api/tasks/1/description");
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(
        failed["reason"],
        "GitHub did not answer with the description"
    );
    assert_eq!(failed["title"], "Fix the docs");

    // The pull request merged: the body the intake stored with its close answers, with no GitHub read.
    let body = "é".repeat(40_000);
    let closed = json!({ "repo": "owner/repo", "pull_request": 43, "head_sha": "def", "merged": true, "body": body });
    setup
        .db()
        .execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES ('closed', 'github.pull_request.closed', 'owner/repo#43', '2026-11-18T09:00:00Z', ?1, '[]', 'ignored')",
            [closed.to_string()],
        )
        .unwrap();
    let before = calls(&setup);
    let stored = api(&address, "/api/tasks/1/description");
    assert_eq!(
        (
            stored["source"].as_str(),
            stored["head"].as_str(),
            stored["at"].as_str()
        ),
        (Some("stored"), Some("def"), Some("2026-11-18T09:00:00Z"))
    );
    assert_eq!(stored["cut"], true);
    assert_eq!(stored["body"].as_str().unwrap().len(), 64 * 1024);
    assert_eq!(calls(&setup), before);
}

#[test]
fn a_hung_github_answers_within_its_deadline_and_two_reads_share_one_call() {
    let mut setup = Setup::new("description-hung", SERVE);
    let address = opened(&mut setup);
    pull(&setup, "never read");
    fs::write(setup.dir.join("fake/pull-hang"), "").unwrap();

    let started = Instant::now();
    let reads: Vec<_> = (0..2)
        .map(|_| {
            let address = address.clone();
            std::thread::spawn(move || api(&address, "/api/tasks/1/description"))
        })
        .collect();
    for read in reads {
        let read = read.join().unwrap();
        assert_eq!(read["state"], "failed", "{read}");
        assert_eq!(read["reason"], "GitHub did not answer with the description");
    }
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "GitHub was given about 10 s, not the command timeout: {:?}",
        started.elapsed()
    );
    assert_eq!(calls(&setup), 1, "the second read waited for the first");
}

#[test]
fn a_task_of_two_pull_requests_reads_the_one_of_its_own_branch() {
    let mut setup = Setup::new("description-own", SERVE);
    let db = setup.db();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source, repo, branch) VALUES
           (1, 'cli:docs-1', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-1', 'owner/repo', 'priory/1');
         INSERT INTO pull_requests (task, resource, branch, base) VALUES
           (1, 'github:owner/repo#43', 'priory/1', 'main'),
           (1, 'github:owner/repo#44', 'priory/1-docs', 'priory/1');",
    )
    .unwrap();
    for (number, branch) in [(43, "priory/1"), (44, "priory/1-docs")] {
        let opened = json!({ "repo": "owner/repo", "pull_request": number, "head_sha": format!("h{number}"), "head_branch": branch, "title": format!("Pull {number}") });
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (?1, 'github.pull_request.opened', ?2, '2026-11-17T10:00:00Z', ?3, '[]', 'ignored')",
            [format!("opened-{number}"), format!("owner/repo#{number}"), opened.to_string()],
        )
        .unwrap();
    }
    drop(db);
    let address = setup.start(&["serve", &setup.factory()]);
    pull(&setup, "the body");

    let read = api(&address, "/api/tasks/1/description");
    assert_eq!(
        (read["number"].as_u64(), read["title"].as_str()),
        (Some(43), Some("Pull 43")),
        "{read}"
    );
    let task = api(&address, "/api/tasks/1");
    assert_eq!(
        task["pull_request"]["number"], 44,
        "the detail lists the newest first"
    );
    assert_eq!(
        task["own_pull_request"]["number"], 43,
        "the review reads its own branch's"
    );
}
