//! A person's review comments over HTTP: drafts, one send with an answer, the undo, the agent's
//! message and the copy on GitHub (docs/daemon/reviews.md).

use super::diffs::Repo;
use super::*;

/// The factory, with a short command timeout so a hung post ends within a test.
const SETTINGS: &str = "name = \"demo\"\ncommand_timeout = \"3s\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n";

const CALL: &str = "0a1b2c3d-0000-4000-8000-0000000000b1";
const OTHER: &str = "0a1b2c3d-0000-4000-8000-0000000000b2";

/// Task 1 asleep on ask 1, with its pull request #7 changed and pushed, and `gh` signed in as sam.
fn reviewed(name: &str) -> (Setup, Repo, String) {
    let setup = Setup::new(name, SETTINGS);
    setup.asleep_on_ask();
    let repo = Repo::new(&setup);
    let head = repo.change();
    fs::write(setup.dir.join("fake/gh-user"), "sam").unwrap();
    (setup, repo, head)
}

/// The daemon, serving, with GitHub's address served by the test's bare repositories.
fn daemon(setup: &mut Setup) -> String {
    let mut command = setup.command();
    command
        .env("GIT_CONFIG_COUNT", "1")
        .env(
            "GIT_CONFIG_KEY_0",
            format!(
                "url.file://{}/.insteadOf",
                setup.dir.join("github").display()
            ),
        )
        .env("GIT_CONFIG_VALUE_0", "https://github.com/")
        .args(["daemon", &setup.factory()]);
    setup.listen(command)
}

/// Keeps a draft on `line` of a.txt, which reads `quote` at `head`, and returns its id.
fn draft(address: &str, head: &str, line: i64, quote: &str, body: &str) -> i64 {
    let sent = json!({
        "head": head, "path": "a.txt", "side": "RIGHT", "first": line, "last": line,
        "quote": quote, "body": body,
    });
    let (status, reply) = post(address, "/api/tasks/1/review/drafts", "", &sent.to_string());
    assert_eq!(status, 200, "{reply}");
    let said = serde_json::from_str::<Value>(&reply).unwrap()["ok"].clone();
    let said = said.as_str().unwrap();
    said["draft ".len()..]
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

fn send(address: &str, body: Value) -> (u16, String) {
    post(address, "/api/tasks/1/review", "", &body.to_string())
}

fn undo(address: &str, call: &str) -> (u16, String) {
    raw(
        address,
        &format!(
            "DELETE /api/tasks/1/review/{call} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\n\r\n"
        ),
    )
}

/// The reviews the fake GitHub took, oldest first.
fn posted(setup: &Setup) -> Vec<Value> {
    let posted = fs::read_to_string(setup.dir.join("fake/reviews-posted")).unwrap_or_default();
    posted
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The prompts that hold `text`.
fn prompts(setup: &Setup, text: &str) -> i64 {
    setup
        .db()
        .query_row(
            "SELECT count(*) FROM outbox WHERE text LIKE '%' || ?1 || '%'",
            [text],
            |row| row.get(0),
        )
        .unwrap()
}

fn github(setup: &Setup, call: &str) -> String {
    setup
        .db()
        .query_row(
            "SELECT github FROM reviews WHERE call = ?1",
            [call],
            |row| row.get(0),
        )
        .unwrap_or_default()
}

#[test]
fn a_review_and_its_answer_wait_out_the_undo_then_reach_the_agent_and_github_once() {
    let (mut setup, _repo, head) = reviewed("review-sends");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.\n> not a quote");
    let outside = draft(&address, &head, 30, "30", "Unchanged, but odd.");
    // A restart, then another device: the drafts are on the server.
    let address = daemon(&mut setup);
    let read = api(&address, "/api/tasks/1/review");

    let drafts = read["drafts"].as_array().unwrap();
    assert_eq!(
        drafts
            .iter()
            .map(|draft| (&draft["id"], &draft["place"]["state"]))
            .collect::<Vec<_>>(),
        [
            (&json!(on_ten), &json!("same")),
            (&json!(outside), &json!("outside"))
        ],
        "{read}"
    );
    assert_eq!(
        (&read["login"], &read["head"]),
        (&json!("sam"), &json!(head))
    );
    assert_eq!(read["waits"]["ask"], 1, "{read}");

    let review = json!({
        "drafts": [on_ten, outside], "summary": "Close.", "head": head, "call": CALL,
        "answer": { "ask": 1, "revision": 2, "option": "left" }, "hold_ms": 1500,
    });
    let sent = send(&address, review.clone());
    let again = send(&address, review);
    let held = api(&address, "/api/tasks/1/review");

    assert_eq!((sent.0, again.0), (200, 200), "{} {}", sent.1, again.1);
    assert_eq!(held["held"]["call"], CALL, "{held}");
    assert_eq!(held["drafts"], json!([]));
    assert_eq!(
        prompts(&setup, "Comment 1"),
        0,
        "nothing goes before the hold ends"
    );
    eventually("the review to reach GitHub", || {
        github(&setup, CALL) == "posted"
    });
    assert_eq!(prompts(&setup, "Answer to ask 1 (revision 2): left"), 1);
    assert_eq!(
        prompts(
            &setup,
            "Comment 1, on a.txt line 10 (the head's side) at commit"
        ),
        1
    );
    assert_eq!(
        prompts(&setup, "| > not a quote"),
        1,
        "the person's lines are framed"
    );
    let copies = posted(&setup);
    assert_eq!(copies.len(), 1, "{copies:?}");
    let copy = &copies[0];
    let mark = format!("<!-- priory-review:{CALL} -->");
    assert_eq!(
        (&copy["event"], &copy["commit_id"]),
        (&json!("COMMENT"), &json!(head))
    );
    assert_eq!(
        copy["comments"],
        json!([{ "path": "a.txt", "line": 10, "side": "RIGHT",
                 "body": format!("Name it.\n> not a quote\n\n{mark}") }])
    );
    let body = copy["body"].as_str().unwrap();
    assert!(
        body.starts_with("Close.\n\n`a.txt` line 30, outside the diff:"),
        "{body}"
    );
    assert!(body.ends_with(&mark), "{body}");
    let read = api(&address, "/api/tasks/1/review");
    assert_eq!(read["sent"][0]["github"]["login"], "sam", "{read}");
    // Another runner's task keeps its review there.
    let (status, why) = get(&address, "/api/tasks/far:docs-9/review", Some(TOKEN));
    assert_eq!(status, 404);
    assert!(why.contains("stays on runner far"), "{why}");
}

#[test]
fn a_post_that_timed_out_after_github_took_it_is_found_by_its_mark_and_never_posted_twice() {
    let (mut setup, _repo, head) = reviewed("review-unsure");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    fs::write(setup.dir.join("fake/review-post-hang"), "").unwrap();

    let sent = send(
        &address,
        json!({ "drafts": [on_ten], "head": head, "call": CALL }),
    );

    assert_eq!(sent.0, 200, "{}", sent.1);
    eventually("the post to time out", || github(&setup, CALL) == "unsure");
    eventually("the read to find the copy", || {
        github(&setup, CALL) == "posted"
    });
    assert_eq!(posted(&setup).len(), 1);
    let listed = fs::read_to_string(setup.dir.join("fake/gh.log")).unwrap();
    assert!(listed.contains("reviews?per_page=100&page=1"), "{listed}");
}

#[test]
fn a_restart_in_the_hold_and_in_the_post_sends_the_review_once() {
    let (mut setup, _repo, head) = reviewed("review-restart");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");

    let sent = send(
        &address,
        json!({ "drafts": [on_ten], "head": head, "call": CALL, "hold_ms": 3000 }),
    );
    // `stop` sends SIGKILL, as a crash would.
    setup.stop();
    fs::write(setup.dir.join("fake/review-post-hang"), "").unwrap();
    daemon(&mut setup);
    eventually("the post to start", || github(&setup, CALL) == "posting");
    setup.stop();
    daemon(&mut setup);

    assert_eq!(sent.0, 200, "{}", sent.1);
    eventually("the copy to be found", || github(&setup, CALL) == "posted");
    assert_eq!(prompts(&setup, "Comment 1, on a.txt line 10"), 1);
    assert_eq!(posted(&setup).len(), 1);
}

#[test]
fn an_undo_at_the_last_moment_either_takes_the_review_back_or_comes_too_late_never_both() {
    let (mut setup, _repo, head) = reviewed("review-undo");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");

    let sent = send(
        &address,
        json!({ "drafts": [on_ten], "head": head, "call": CALL, "hold_ms": 1 }),
    );
    let undone = undo(&address, CALL);
    // An undo that comes before its review leaves a mark: the review is refused when it arrives.
    let early = undo(&address, OTHER);
    let late = send(
        &address,
        json!({ "drafts": [], "summary": "x", "head": head, "call": OTHER }),
    );

    assert_eq!(sent.0, 200, "{}", sent.1);
    assert_eq!((early.0, late.0), (200, 409), "{} {}", early.1, late.1);
    std::thread::sleep(Duration::from_secs(8));
    let drafts = api(&address, "/api/tasks/1/review")["drafts"].clone();
    match undone.0 {
        200 => {
            assert_eq!(
                drafts.as_array().unwrap().len(),
                1,
                "the comment is a draft again"
            );
            assert_eq!(prompts(&setup, "Comment 1"), 0);
            assert_eq!(posted(&setup).len(), 0);
        }
        409 => {
            assert_eq!(drafts, json!([]));
            assert_eq!(prompts(&setup, "Comment 1"), 1);
            assert_eq!(posted(&setup).len(), 1);
        }
        other => panic!("undo answered {other}: {}", undone.1),
    }
}

#[test]
fn two_devices_that_send_the_same_drafts_at_once_send_one_review() {
    let (mut setup, _repo, head) = reviewed("review-race");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");

    let sends: Vec<_> = [CALL, OTHER]
        .map(|call| {
            let address = address.clone();
            let body = json!({ "drafts": [on_ten], "head": head, "call": call, "hold_ms": 2000 });
            std::thread::spawn(move || send(&address, body))
        })
        .into_iter()
        .map(|sending| sending.join().unwrap())
        .collect();

    let mut statuses: Vec<u16> = sends.iter().map(|sent| sent.0).collect();
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409], "{sends:?}");
    eventually("one review to reach GitHub", || posted(&setup).len() == 1);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(prompts(&setup, "Comment 1, on a.txt"), 1);
}

#[test]
fn after_a_push_a_comment_keeps_its_moved_line_or_goes_in_the_body_as_on_an_older_commit() {
    let (mut setup, repo, head) = reviewed("review-push");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    let on_end = draft(&address, &head, 52, "52", "Off by one?");
    // A line goes in above line 10, and line 52 changes.
    let pushed = (1..=52)
        .map(|line| match line {
            1 => "top\n1\n".to_owned(),
            10 => "ten\n".to_owned(),
            52 => "fifty-two\n".to_owned(),
            line => format!("{line}\n"),
        })
        .collect::<String>();
    let moved = repo.commit(&repo.worktree, &[("a.txt", pushed.as_bytes())], "push");
    repo.push();
    let data = json!({ "repo": "owner/repo", "pull_request": 7, "head_sha": moved });
    setup
        .db()
        .execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
               ('pushed', 'github.pull_request.synchronize', 'owner/repo#7',
                '2026-11-17T11:00:00Z', ?1, '[]', 'ignored')",
            [data.to_string()],
        )
        .unwrap();

    let read = api(&address, "/api/tasks/1/review");
    let places: Vec<_> = read["drafts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|draft| draft["place"].clone())
        .collect();
    let sent = send(
        &address,
        json!({ "drafts": [on_ten, on_end], "head": moved, "call": CALL }),
    );

    assert_eq!(read["head"], moved, "{read}");
    assert_eq!(
        places,
        [
            json!({ "state": "moved", "first": 11, "last": 11 }),
            json!({ "state": "older", "first": null, "last": null }),
        ]
    );
    assert_eq!(sent.0, 200, "{}", sent.1);
    eventually("the review to reach GitHub", || posted(&setup).len() == 1);
    let copy = &posted(&setup)[0];
    assert_eq!(copy["commit_id"], moved);
    assert_eq!(copy["comments"][0]["line"], 11, "{copy}");
    let body = copy["body"].as_str().unwrap();
    assert!(
        body.starts_with("`a.txt` line 52, on an older commit:\n\n> 52\n\nOff by one?"),
        "{body}"
    );
}

#[test]
fn an_answer_that_lets_an_irreversible_step_run_is_refused_when_the_head_moved() {
    let (mut setup, _repo, head) = reviewed("review-merge");
    let db = setup.db();
    db.execute(
        "UPDATE asks SET command = '{\"runs\": [\"merge\"]}' WHERE id = 1",
        [],
    )
    .unwrap();
    let data = json!({ "repo": "owner/repo", "pull_request": 7, "head_sha": "f".repeat(40) });
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           ('pushed', 'github.pull_request.synchronize', 'owner/repo#7',
            '2026-11-17T11:00:00Z', ?1, '[]', 'ignored')",
        [data.to_string()],
    )
    .unwrap();
    drop(db);
    let address = daemon(&mut setup);

    let sent = send(
        &address,
        json!({ "summary": "Ship it.", "head": head, "call": CALL,
                "answer": { "ask": 1, "revision": 2, "option": "left", "run": true } }),
    );

    assert_eq!(sent.0, 409, "{}", sent.1);
    assert!(sent.1.contains("moved to ffff"), "{}", sent.1);
    assert_eq!(api(&address, "/api/asks")["asks"][0]["state"], "open");
}
