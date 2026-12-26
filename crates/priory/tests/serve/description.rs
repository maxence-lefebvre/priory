//! A task's pull request description over HTTP (docs/reference/serve.md, "Description").

use super::*;

/// Task 1 owns pull request owner/repo#43, opened at head `abc`.
fn opened(setup: &mut Setup) -> String {
    let db = setup.db();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source, repo) VALUES
           (1, 'cli:docs-1', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-1', 'owner/repo'),
           (2, 'cli:docs-2', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-2', 'owner/repo');
         INSERT INTO owns (task, resource) VALUES (1, 'github:owner/repo#43');",
    )
    .unwrap();
    let opened = json!({ "repo": "owner/repo", "pull_request": 43, "head_sha": "abc", "title": "Fix the docs" });
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES ('opened', 'github.pull_request.opened', 'owner/repo#43', '2026-11-17T10:00:00Z', ?1, '[]', 'ignored')",
        [opened.to_string()],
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
        json!({ "state": "none", "reason": "the task has no pull request" })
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
