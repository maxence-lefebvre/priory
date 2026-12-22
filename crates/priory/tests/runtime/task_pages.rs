use super::*;

/// Reads `/api/tasks/<named>` on `address` until `done` holds for its body, or a minute passes.
pub(crate) fn until_page(
    address: &str,
    named: &str,
    done: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, page) = runner_http(address, "GET", &format!("/api/tasks/{named}"), "");
        if status == 200 && done(&page) {
            return page;
        }
        assert!(Instant::now() < deadline, "{status} {page}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn a_linear_tasks_brief_names_its_issues_newest_state() {
    let mut setup = Setup::new("issue-state");
    setup.memory(0);
    setup.publish(&linear_requested("ENG-11", "source"));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    person(&setup, "hold", &["1", "--reason", "waits for a person"]);

    setup.publish(&linear_event(
        "linear.issue.state_changed",
        "ENG-11",
        json!({ "linear_id": "ENG-11-review", "from": "In Progress", "to": "In Review", "to_type": "started" }),
    ));
    setup.until("inbox", |rows| rows.len() == 2);

    let task = setup.priory(&["task", "1", "--json"]);
    let task: serde_json::Value = serde_json::from_slice(&task.stdout).unwrap();
    assert_eq!(task["brief"]["issue_state"]["name"], "In Review", "{task}");
    assert!(task["brief"]["issue_state"]["at"].is_string(), "{task}");
}

#[test]
fn another_runners_task_page_serves_its_posted_story_runs_and_asks() {
    let (_a, _b, ask, address) = asked_on_a("remote-page");
    let named = "a:github%3Aowner%2Frepo%231";

    let page = until_page(&address, named, |page| {
        page["brief"].is_object() && page["asks"].as_array().is_some_and(|asks| !asks.is_empty())
    });

    assert_eq!(page["id"], json!(null), "{page}");
    assert_eq!(page["runner"], "a", "{page}");
    assert_eq!(page["key"], ASKED_KEY, "{page}");
    assert_eq!(page["workflow"], "approve", "{page}");
    assert_eq!(page["hold"], "kept", "{page}");
    assert!(page["last_seen"].is_string(), "{page}");
    assert!(page["posted"].is_string(), "{page}");
    assert_ne!(
        page["state"], "queued",
        "a post follows each change: {page}"
    );
    // Its asks take their names on this runner, so a link opens them here.
    assert_eq!(page["asks"][0]["id"], format!("a:{ask}"), "{page}");
    assert!(page["runs"].is_array(), "{page}");

    let (status, missing) = runner_http(
        &address,
        "GET",
        "/api/tasks/a:github%3Aowner%2Frepo%2399",
        "",
    );
    assert_eq!(status, 404, "{missing}");
}

#[test]
fn a_task_post_skips_every_inbox_and_follows_a_band_move_and_a_check_run() {
    let (a, b, _ask, address) = asked_on_a("repost");
    let named = "a:github%3Aowner%2Frepo%231";
    until_page(&address, named, |page| page["brief"].is_object());

    person(&a, "move", &["1", "--band", "blocker"]);
    until_page(&address, named, |page| page["band"] == "blocker");

    let check = Message::new(
        "github.check_run.completed",
        json!({ "repo": "owner/repo", "pull_request": 1, "name": "test", "conclusion": "success",
                "head_sha": "abc", "github_id": 9, "pending": 0, "failing": 0 }),
    )
    .subject("owner/repo#1");
    a.publish(&check);
    let page = until_page(&address, named, |page| {
        page["pull_request"]["checks"]
            .as_array()
            .is_some_and(|checks| !checks.is_empty())
    });
    assert_eq!(page["pull_request"]["checks"][0]["name"], "test", "{page}");

    for setup in [&a, &b] {
        let posts = setup.rows("inbox");
        assert!(
            posts.iter().all(|row| row[1] != "priory.task.posted"),
            "{posts:?}"
        );
    }
}
