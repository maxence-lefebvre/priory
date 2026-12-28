//! A person's review of a pull request no task holds: drafts, Comment, Approve and Request
//! changes, sent once to GitHub in their name after the hold, and never by a run
//! (docs/daemon/reviews.md, "A pull request no task holds").

use super::diffs::{Repo, git};
use super::*;

/// A factory that names owner/repo, with a short command timeout so a hung post ends in a test.
const NAMED: &str = "name = \"demo\"\ncommand_timeout = \"3s\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n\n[repos.\"owner/repo\"]\n";

const PULL: &str = "/api/pulls/owner/repo/12";
const CALL: &str = "0a1b2c3d-0000-4000-8000-0000000000c1";
const OTHER: &str = "0a1b2c3d-0000-4000-8000-0000000000c2";
const THIRD: &str = "0a1b2c3d-0000-4000-8000-0000000000c3";

/// GitHub's read of pull request #12, `feature` into `main`, by `author`.
fn pull(setup: &Setup, head: &str, state: &str, merged: bool, author: &str) {
    let read = json!({
        "body": "Retry the failed emails.",
        "head": { "sha": head, "ref": "feature" },
        "base": { "ref": "main" },
        "updated_at": "2026-11-17T10:05:00Z",
        "title": "Retry the failed emails",
        "state": state,
        "merged": merged,
        "user": { "login": author },
        "html_url": "https://github.com/owner/repo/pull/12",
    });
    fs::write(setup.dir.join("fake/pull"), read.to_string()).unwrap();
}

/// A teammate's open pull request #12 on GitHub, `gh` signed in as sam, and its head.
fn teammates(name: &str) -> (Setup, Repo, String) {
    let setup = Setup::new(name, NAMED);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    repo.push_as(&["priory/1:refs/heads/feature", "priory/1:refs/pull/12/head"]);
    pull(&setup, &head, "open", false, "teammate");
    fs::write(setup.dir.join("fake/gh-user"), "sam").unwrap();
    (setup, repo, head)
}

/// The daemon, serving, with GitHub's address served by the test's bare repositories, once the
/// page's first read pinned the pull request's diff.
fn daemon(setup: &mut Setup) -> String {
    let address = setup.listen(daemon_command(setup));
    eventually("the diff to be pinned", || {
        api(&address, PULL)["diff"]["state"] == "ready"
    });
    address
}

fn daemon_command(setup: &Setup) -> Command {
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
    command
}

/// Keeps a draft on line `line` of a.txt, which reads `quote` at `head`, and returns its id.
fn draft(address: &str, head: &str, line: i64, quote: &str, body: &str) -> i64 {
    let sent = json!({
        "head": head, "path": "a.txt", "side": "RIGHT", "first": line, "last": line,
        "quote": quote, "body": body,
    });
    let (status, reply) = post(
        address,
        &format!("{PULL}/review/drafts"),
        "",
        &sent.to_string(),
    );
    assert_eq!(status, 200, "{reply}");
    let said = serde_json::from_str::<Value>(&reply).unwrap()["ok"].clone();
    said.as_str().unwrap()["draft ".len()..]
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

/// Sends `body` as the page does, naming the login it showed: sam's, unless `body` names another.
fn send(address: &str, mut body: Value) -> (u16, String) {
    if body.get("login").is_none() {
        body["login"] = json!("sam");
    }
    post(address, &format!("{PULL}/review"), "", &body.to_string())
}

fn why(reply: &(u16, String)) -> String {
    serde_json::from_str::<Value>(&reply.1).unwrap()["error"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The reviews the fake GitHub took, oldest first.
fn posted(setup: &Setup) -> Vec<Value> {
    let posted = fs::read_to_string(setup.dir.join("fake/reviews-posted")).unwrap_or_default();
    posted
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn column(setup: &Setup, call: &str, column: &str) -> String {
    setup
        .db()
        .query_row(
            &format!("SELECT coalesce(CAST({column} AS TEXT), '') FROM reviews WHERE call = ?1"),
            [call],
            |row| row.get(0),
        )
        .unwrap_or_default()
}

fn drafts(address: &str) -> Vec<(i64, String)> {
    let read = api(address, &format!("{PULL}/review"));
    read["drafts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|draft| {
            let body = draft["body"].as_str().unwrap().to_owned();
            (draft["id"].as_i64().unwrap(), body)
        })
        .collect()
}

#[test]
fn each_end_goes_to_github_once_after_the_hold_with_its_event_on_the_head_read() {
    let (mut setup, _repo, head) = teammates("pull-review-ends");
    let address = daemon(&mut setup);
    let read = api(&address, &format!("{PULL}/review"));
    assert_eq!(
        (&read["login"], &read["author"], &read["waits"]),
        (&json!("sam"), &json!("teammate"), &json!(null)),
        "{read}"
    );
    for end in ["comment", "approve", "request_changes"] {
        assert_eq!(read["ends"][end]["open"], true, "{read}");
    }
    assert_eq!(read["ends"]["merges"], json!(null));

    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    let comment = send(
        &address,
        json!({ "drafts": [on_ten], "head": head, "call": CALL, "hold_ms": 800 }),
    );
    let held = api(&address, &format!("{PULL}/review"));
    assert_eq!(
        (&held["held"]["call"], &held["held"]["event"]),
        (&json!(CALL), &json!("COMMENT"))
    );
    assert!(
        posted(&setup).is_empty(),
        "nothing leaves before the hold ends"
    );
    eventually("the comment to reach GitHub", || {
        column(&setup, CALL, "github") == "posted"
    });
    let approve = send(
        &address,
        json!({ "head": head, "call": OTHER, "hold_ms": 300, "event": "APPROVE" }),
    );
    eventually("the approval to reach GitHub", || {
        column(&setup, OTHER, "github") == "posted"
    });
    let changes = send(
        &address,
        json!({ "summary": "Retry once, not forever.", "head": head, "call": THIRD,
                "hold_ms": 300, "event": "REQUEST_CHANGES" }),
    );
    eventually("the request to reach GitHub", || {
        column(&setup, THIRD, "github") == "posted"
    });

    assert_eq!(
        (comment.0, approve.0, changes.0),
        (200, 200, 200),
        "{comment:?} {approve:?} {changes:?}"
    );
    let copies = posted(&setup);
    let ends: Vec<(&Value, &Value)> = copies
        .iter()
        .map(|copy| (&copy["event"], &copy["commit_id"]))
        .collect();
    assert_eq!(
        ends,
        [
            (&json!("COMMENT"), &json!(head)),
            (&json!("APPROVE"), &json!(head)),
            (&json!("REQUEST_CHANGES"), &json!(head)),
        ]
    );
    assert_eq!(copies[0]["comments"][0]["line"], 10, "{copies:?}");
    let sent = api(&address, &format!("{PULL}/review"))["sent"].clone();
    assert_eq!(sent[0]["event"], "REQUEST_CHANGES", "{sent}");
    assert_eq!(sent[0]["agent"]["unheard"], json!(null), "no agent to tell");
    let prompts: i64 = setup
        .db()
        .query_row(
            "SELECT count(*) FROM outbox WHERE text LIKE '%owner/repo#12%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(prompts, 0, "no task hears a teammate's review");
}

#[test]
fn an_approval_stops_on_a_push_at_the_press_and_at_the_end_of_the_hold() {
    let (mut setup, _repo, head) = teammates("pull-review-push");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    let newer = "b".repeat(40);

    // At the press: GitHub names a newer head than the page read.
    pull(&setup, &newer, "open", false, "teammate");
    let pressed = send(
        &address,
        json!({ "drafts": [on_ten], "head": head, "call": CALL, "hold_ms": 300, "event": "APPROVE" }),
    );
    assert_eq!(pressed.0, 409, "{pressed:?}");
    assert_eq!(
        why(&pressed),
        "A push came: head bbbbbbb. Show it before you approve."
    );
    let shown = api(&address, PULL);
    assert_eq!(shown["head"], newer, "the page's next read shows the push");

    // During the hold: the push comes after the press, and the post reads the head again.
    pull(&setup, &head, "open", false, "teammate");
    let held = send(
        &address,
        json!({ "drafts": [on_ten], "head": head, "call": OTHER, "hold_ms": 1500, "event": "APPROVE" }),
    );
    assert_eq!(held.0, 200, "{held:?}");
    pull(&setup, &newer, "open", false, "teammate");
    eventually("the approval to stop", || {
        column(&setup, OTHER, "outcome") == "refused"
    });

    assert!(posted(&setup).is_empty(), "no approval of an older head");
    assert_eq!(
        column(&setup, OTHER, "why"),
        "A push came: head bbbbbbb. Show it before you approve."
    );
    assert_eq!(
        drafts(&address),
        [(on_ten, "Name it.".to_owned())],
        "the draft is back as it was"
    );
}

#[test]
fn an_approval_that_may_merge_takes_a_second_tap_and_an_unread_gate_counts_as_one() {
    let (mut setup, _repo, head) = teammates("pull-review-merges");
    let gates = json!({"data": {"repository": {"isArchived": false, "viewerPermission": "WRITE",
        "pullRequest": {"autoMergeRequest": {"enabledAt": "2026-11-17T10:00:00Z"},
        "isInMergeQueue": false, "locked": false}}}});
    fs::write(setup.dir.join("fake/gates"), gates.to_string()).unwrap();
    let address = daemon(&mut setup);

    let read = api(&address, &format!("{PULL}/review"));
    let once = send(
        &address,
        json!({ "head": head, "call": CALL, "hold_ms": 300, "event": "APPROVE" }),
    );
    fs::write(setup.dir.join("fake/gates-fail"), "").unwrap();
    let tapped = api(&address, &format!("{PULL}/review/merges"));
    let twice = send(
        &address,
        json!({ "head": head, "call": OTHER, "hold_ms": 300, "event": "APPROVE", "merges": true }),
    );
    eventually("the approval to reach GitHub", || {
        column(&setup, OTHER, "github") == "posted"
    });

    assert_eq!(read["ends"]["merges"], "auto-merge is on", "{read}");
    assert_eq!(once.0, 409, "{once:?}");
    assert!(why(&once).contains("Tap Approve again"), "{once:?}");
    assert_eq!(
        tapped["merges"], "GitHub did not say whether auto-merge is on",
        "the first tap reads GitHub again"
    );
    assert_eq!(twice.0, 200, "{twice:?}");
    assert_eq!(posted(&setup).len(), 1);
    assert_eq!(
        column(&setup, CALL, "call"),
        "",
        "a refused press stores nothing"
    );
}

#[test]
fn a_post_that_timed_out_and_a_restart_in_the_hold_each_send_the_review_once() {
    let (mut setup, _repo, head) = teammates("pull-review-once");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    fs::write(setup.dir.join("fake/review-post-hang"), "").unwrap();

    let timed_out = send(
        &address,
        json!({ "drafts": [on_ten], "head": head, "call": CALL, "event": "APPROVE" }),
    );
    eventually("the post to time out", || {
        column(&setup, CALL, "github") == "unsure"
    });
    eventually("the read to find the copy", || {
        column(&setup, CALL, "github") == "posted"
    });
    let summary = json!({ "summary": "Looks right.", "head": head, "call": OTHER,
        "hold_ms": 3000, "event": "COMMENT" });
    let restarted = send(&address, summary);
    // `stop` sends SIGKILL, as a crash would.
    setup.stop();
    setup.listen(daemon_command(&setup));
    eventually("the held review to reach GitHub", || {
        column(&setup, OTHER, "github") == "posted"
    });

    assert_eq!(
        (timed_out.0, restarted.0),
        (200, 200),
        "{timed_out:?} {restarted:?}"
    );
    let copies = posted(&setup);
    let events: Vec<&Value> = copies.iter().map(|copy| &copy["event"]).collect();
    assert_eq!(events, [&json!("APPROVE"), &json!("COMMENT")]);
}

#[test]
fn two_tabs_or_devices_that_send_the_same_drafts_send_one_review() {
    let (mut setup, _repo, head) = teammates("pull-review-tabs");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    let review = |call: &str| json!({ "drafts": [on_ten], "head": head, "call": call, "hold_ms": 1000, "event": "REQUEST_CHANGES" });

    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| send(&address, review(CALL)));
        let second = scope.spawn(|| send(&address, review(OTHER)));
        (first.join().unwrap(), second.join().unwrap())
    });
    let resent = send(&address, review(CALL));
    eventually("the review to reach GitHub", || {
        [CALL, OTHER]
            .iter()
            .any(|call| column(&setup, call, "github") == "posted")
    });

    let mut statuses = [first.0, second.0];
    statuses.sort();
    assert_eq!(statuses, [200, 409], "{first:?} {second:?}");
    assert!(matches!(resent.0, 200 | 409), "{resent:?}");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(posted(&setup).len(), 1);
}

#[test]
fn a_review_github_refuses_leaves_its_drafts_as_they_were_and_says_why() {
    let (mut setup, _repo, head) = teammates("pull-review-refused");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.\n> not a quote");
    let on_end = draft(&address, &head, 52, "52", "And this.");
    fs::write(setup.dir.join("fake/review-post-403"), "").unwrap();

    let forbidden = send(
        &address,
        json!({ "drafts": [on_ten, on_end], "summary": "Close.", "head": head, "call": CALL,
                "event": "REQUEST_CHANGES" }),
    );
    eventually("the refusal to give the drafts back", || {
        column(&setup, CALL, "outcome") == "refused"
    });
    fs::remove_file(setup.dir.join("fake/review-post-403")).unwrap();
    // 422 on the lines and then on the body: the flat try fails too.
    fs::write(setup.dir.join("fake/review-post-422-all"), "").unwrap();
    let invalid = send(
        &address,
        json!({ "drafts": [on_ten], "head": head, "call": OTHER }),
    );
    eventually("the second refusal", || {
        column(&setup, OTHER, "outcome") == "refused"
    });

    assert_eq!(
        (forbidden.0, invalid.0),
        (200, 200),
        "{forbidden:?} {invalid:?}"
    );
    assert!(posted(&setup).is_empty());
    assert!(column(&setup, CALL, "why").contains("HTTP 403"));
    assert!(column(&setup, OTHER, "why").contains("HTTP 422"));
    assert_eq!(
        drafts(&address),
        [
            (on_ten, "Name it.\n> not a quote".to_owned()),
            (on_end, "And this.".to_owned())
        ]
    );
    let read = api(&address, &format!("{PULL}/review"));
    assert_eq!(read["sent"][0]["outcome"], "refused", "{read}");
    assert_eq!(read["held"], json!(null));
}

/// The ends the review read gives, open or not, with the reason of each shut one.
fn ends(address: &str) -> Vec<(bool, String)> {
    let read = api(address, &format!("{PULL}/review"));
    ["comment", "approve", "request_changes"]
        .iter()
        .map(|end| {
            let end = &read["ends"][end];
            let why = end["why"].as_str().unwrap_or_default().to_owned();
            (end["open"] == true, why)
        })
        .collect()
}

#[test]
fn an_own_a_closed_a_merged_a_locked_pull_request_and_an_unknown_login_say_what_is_true() {
    let (mut setup, _repo, head) = teammates("pull-review-states");
    let open = |ends: &[(bool, String)]| ends.iter().map(|end| end.0).collect::<Vec<_>>();
    let mut cases = Vec::new();
    for (state, merged, author) in [
        ("open", false, "sam"),
        ("closed", false, "teammate"),
        ("closed", true, "teammate"),
    ] {
        pull(&setup, &head, state, merged, author);
        let address = daemon(&mut setup);
        cases.push((ends(&address), address));
    }
    let gates = json!({"data": {"repository": {"isArchived": false, "viewerPermission": "READ",
        "pullRequest": {"autoMergeRequest": null, "isInMergeQueue": false, "locked": true}}}});
    fs::write(setup.dir.join("fake/gates"), gates.to_string()).unwrap();
    pull(&setup, &head, "open", false, "teammate");
    let address = daemon(&mut setup);
    let locked = ends(&address);
    let comment = send(
        &address,
        json!({ "summary": "Hi.", "head": head, "call": CALL, "hold_ms": 300 }),
    );
    fs::remove_file(setup.dir.join("fake/gates")).unwrap();
    fs::remove_file(setup.dir.join("fake/gh-user")).unwrap();
    let address = daemon(&mut setup);
    let unknown = ends(&address);

    let (own, closed, merged) = (&cases[0].0, &cases[1].0, &cases[2].0);
    assert_eq!(open(own), [true, false, false]);
    assert!(own[1].1.contains("sam opened owner/repo#12"), "{own:?}");
    assert_eq!(open(closed), [true, false, false]);
    assert!(closed[1].1.contains("is closed"), "{closed:?}");
    assert_eq!(open(merged), [true, false, false]);
    assert!(merged[2].1.contains("is merged"), "{merged:?}");
    assert_eq!(open(&locked), [false, false, false]);
    assert!(locked[0].1.contains("is locked"), "{locked:?}");
    assert_eq!(comment.0, 409, "a shut end refuses the send: {comment:?}");
    assert_eq!(open(&unknown), [false, false, false]);
    assert!(unknown[0].1.contains("gh auth login"), "{unknown:?}");
    assert!(posted(&setup).is_empty());
}

#[test]
fn a_run_its_agent_and_autopilot_never_send_a_review() {
    let (mut setup, repo, head) = teammates("pull-review-runs");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    let review = json!({ "drafts": [on_ten], "head": head, "call": CALL, "event": "APPROVE" });

    // A run's process over HTTP, with the token: bash opens the connection itself.
    let (host, port) = address.rsplit_once(':').unwrap();
    let body = review.to_string();
    let request = format!(
        "POST {PULL}/review HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\n\
         Content-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let over_http = harness::command("bash")
        .args([
            "-c",
            "exec 3<>/dev/tcp/$0/$1; printf '%s' \"$2\" >&3; cat <&3",
            host,
            port,
            &request,
        ])
        .env("PRIORY_SESSION", "run-1")
        .output()
        .unwrap();
    let over_http = String::from_utf8_lossy(&over_http.stdout).into_owned();

    // A run's process on the daemon's socket, as `priory` inside a run would send it.
    let line = json!({ "review": { "act": "send", "pull": { "repo": "owner/repo", "number": 12 },
        "drafts": [on_ten], "head": head, "event": "APPROVE" }, "call": OTHER });
    let socket =
        priory_runtime::runtime::socket_in(Some(setup.tmux.path()), &setup.dir.join("home"));
    let on_socket = harness::command("python3")
        .args([
            "-c",
            "import socket, sys\ns = socket.socket(socket.AF_UNIX)\ns.connect(sys.argv[1])\n\
             s.sendall(sys.argv[2].encode() + b'\\n')\nprint(s.recv(65536).decode())",
            socket.to_str().unwrap(),
            &line.to_string(),
        ])
        .env("PRIORY_SESSION", "run-1")
        .output()
        .unwrap();
    let on_socket = String::from_utf8_lossy(&on_socket.stdout).into_owned();

    // The agent's tools: none of them sends, approves or requests changes.
    let listed = setup
        .command()
        .args(["mcp", "--session", "s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let asked = [
        json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}}),
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
    ];
    let mut listed = listed;
    let mut stdin = listed.stdin.take().unwrap();
    for message in asked {
        writeln!(stdin, "{message}").unwrap();
    }
    drop(stdin);
    let replies = listed.wait_with_output().unwrap().stdout;
    let tools: Vec<String> = String::from_utf8_lossy(&replies)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|reply| reply["result"]["tools"].as_array().cloned())
        .flatten()
        .map(|tool| tool["name"].as_str().unwrap_or_default().to_owned())
        .collect();

    // Autopilot on: its ticks pass and the draft stays a draft.
    succeeded(&setup.priory(&["autopilot", "on", &setup.factory(), "--for", "1h"]));
    std::thread::sleep(Duration::from_secs(3));

    assert!(over_http.starts_with("HTTP/1.1 403"), "{over_http}");
    assert!(over_http.contains("comes from inside a run"), "{over_http}");
    assert!(on_socket.contains("PRIORY_SESSION"), "{on_socket}");
    assert!(!tools.is_empty(), "the agent's tools listed");
    for tool in &tools {
        assert!(
            !["review", "approve", "request"]
                .iter()
                .any(|word| tool.contains(word)),
            "{tool} in {tools:?}"
        );
    }
    assert_eq!(column(&setup, CALL, "call"), "");
    assert_eq!(column(&setup, OTHER, "call"), "");
    assert_eq!(drafts(&address), [(on_ten, "Name it.".to_owned())]);
    assert!(posted(&setup).is_empty());
    let mirror = &repo.mirror;
    assert_eq!(
        git(mirror, &["rev-parse", "refs/priory/pulls/12/head"]),
        head
    );
}

/// A run's process that writes `request` to `address` and resets the connection: SO_LINGER 0, then
/// close, so no row of the socket stays and the server may find no peer to read.
fn reset(address: &str, request: &str) {
    let (host, port) = address.rsplit_once(':').unwrap();
    let sent = harness::command("python3")
        .args([
            "-c",
            "import socket, struct, sys\ns = socket.create_connection((sys.argv[1], int(sys.argv[2])))\n\
             s.sendall(sys.argv[3].encode())\n\
             s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack('ii', 1, 0))\ns.close()",
            host,
            port,
            request,
        ])
        .env("PRIORY_SESSION", "run-1")
        .status()
        .unwrap();
    assert!(sent.success());
}

/// A run's process that runs `script` in Python with `address`'s host and port and `request`.
fn python_client(address: &str, request: &str, script: &str) {
    let (host, port) = address.rsplit_once(':').unwrap();
    let sent = harness::command("python3")
        .args(["-c", script, host, port, request])
        .env("PRIORY_SESSION", "run-1")
        .status()
        .unwrap();
    assert!(sent.success());
}

/// Sends the request, and exits a few milliseconds later without reading the reply.
const EXITS_SOON: &str = "import socket, sys, time\n\
    s = socket.create_connection((sys.argv[1], int(sys.argv[2])))\n\
    s.sendall(sys.argv[3].encode())\ntime.sleep(0.005)";

/// Sends the request, then passes the socket to itself over a unix socket pair and closes its own
/// copy: while the socket is in flight, no process holds it.
const IN_FLIGHT: &str = "import socket, sys, time\n\
    s = socket.create_connection((sys.argv[1], int(sys.argv[2])))\n\
    s.sendall(sys.argv[3].encode())\n\
    a, b = socket.socketpair()\nsocket.send_fds(a, [b'x'], [s.fileno()])\ns.close()\ntime.sleep(2)";

/// A run's process that writes `request` to `address` and exits without reading the reply.
fn hang_up(address: &str, request: &str) {
    let (host, port) = address.rsplit_once(':').unwrap();
    let sent = harness::command("bash")
        .args([
            "-c",
            "exec 3<>/dev/tcp/$0/$1; printf '%s' \"$2\" >&3",
            host,
            port,
            request,
        ])
        .env("PRIORY_SESSION", "run-1")
        .status()
        .unwrap();
    assert!(sent.success());
}

#[test]
fn a_run_that_hangs_up_after_its_request_sends_nothing() {
    let (mut setup, _repo, head) = teammates("pull-review-hang-up");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");

    let fourth = "0a1b2c3d-0000-4000-8000-0000000000c4";
    let fifth = "0a1b2c3d-0000-4000-8000-0000000000c5";
    let calls = [
        CALL,
        OTHER,
        THIRD,
        fourth,
        fifth,
        "0a1b2c3d-0000-4000-8000-0000000000c6",
        "0a1b2c3d-0000-4000-8000-0000000000c7",
        "0a1b2c3d-0000-4000-8000-0000000000c8",
        "0a1b2c3d-0000-4000-8000-0000000000c9",
    ];
    for (at, call) in calls.iter().enumerate() {
        let body = json!({ "drafts": [on_ten], "head": head, "call": call, "event": "APPROVE",
            "login": "sam" })
        .to_string();
        let request = format!(
            "POST {PULL}/review HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\n\
             Content-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        // Three hang up, two reset the connection, two exit a few milliseconds after the request,
        // and two pass the socket to themselves, so that no process holds it in flight.
        match at {
            0..3 => hang_up(&address, &request),
            3..5 => reset(&address, &request),
            5..7 => python_client(&address, &request, EXITS_SOON),
            _ => python_client(&address, &request, IN_FLIGHT),
        }
    }
    std::thread::sleep(Duration::from_secs(3));

    for call in calls {
        assert_eq!(column(&setup, call, "call"), "", "{call} is stored");
    }
    assert!(posted(&setup).is_empty());
    assert_eq!(drafts(&address), [(on_ten, "Name it.".to_owned())]);
}

#[test]
fn a_pull_request_a_task_holds_takes_its_review_on_the_task_page_at_the_press_and_the_post() {
    let (mut setup, _repo, head) = teammates("pull-review-owned");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    let owns = "UPDATE tasks SET branch = 'priory/1' WHERE id = 1;
        INSERT INTO pull_requests (task, resource, branch, base)
          VALUES (1, 'github:owner/repo#12', 'priory/1', 'main');";
    let review = |call: &str, hold_ms: u64| json!({ "drafts": [on_ten], "head": head, "call": call, "hold_ms": hold_ms, "event": "APPROVE" });

    // During the hold: a task takes the pull request after the press.
    let held = send(&address, review(CALL, 1500));
    assert_eq!(held.0, 200, "{held:?}");
    setup.db().execute_batch(owns).unwrap();
    eventually("the approval to stop", || {
        column(&setup, CALL, "outcome") == "refused"
    });
    // At the press: the task holds it already.
    let pressed = send(&address, review(OTHER, 300));

    assert_eq!(pressed.0, 409, "{pressed:?}");
    for why in [why(&pressed), column(&setup, CALL, "why")] {
        assert!(why.contains("cli:docs-1"), "{why}");
        assert!(why.contains("/review/1"), "{why}");
    }
    assert!(
        posted(&setup).is_empty(),
        "no review of a task's pull request here"
    );
    assert_eq!(drafts(&address), [(on_ten, "Name it.".to_owned())]);
}

#[test]
fn another_login_auto_merge_or_a_merge_during_the_hold_stops_the_review() {
    let (mut setup, _repo, head) = teammates("pull-review-moved");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    let review = |call: &str, event: &str| json!({ "drafts": [on_ten], "head": head, "call": call, "hold_ms": 1500, "event": event });
    let stopped = |call: &str| {
        eventually("the review to stop", || {
            column(&setup, call, "outcome") == "refused"
        });
        column(&setup, call, "why")
    };

    // At the press: the page showed another login than gh's.
    let shown = send(
        &address,
        json!({ "drafts": [on_ten], "head": head, "call": CALL, "hold_ms": 300, "login": "kim" }),
    );
    // During the hold: gh switches to kim.
    let comment = send(&address, review(OTHER, "COMMENT"));
    fs::write(setup.dir.join("fake/gh-user"), "kim").unwrap();
    let switched = stopped(OTHER);
    fs::write(setup.dir.join("fake/gh-user"), "sam").unwrap();
    // During the hold: auto-merge goes on.
    let approve = send(&address, review(THIRD, "APPROVE"));
    let gates = json!({"data": {"repository": {"isArchived": false, "viewerPermission": "WRITE",
        "pullRequest": {"autoMergeRequest": {"enabledAt": "2026-11-17T10:00:00Z"},
        "isInMergeQueue": false, "locked": false}}}});
    fs::write(setup.dir.join("fake/gates"), gates.to_string()).unwrap();
    let merging = stopped(THIRD);
    fs::remove_file(setup.dir.join("fake/gates")).unwrap();
    // During the hold: the pull request is merged.
    let fourth = "0a1b2c3d-0000-4000-8000-0000000000c4";
    let request = send(&address, review(fourth, "REQUEST_CHANGES"));
    pull(&setup, &head, "closed", true, "teammate");
    let merged = stopped(fourth);

    assert_eq!(shown.0, 409, "{shown:?}");
    assert!(why(&shown).contains("kim"), "{shown:?}");
    assert_eq!(
        column(&setup, CALL, "call"),
        "",
        "a refused press stores nothing"
    );
    assert_eq!((comment.0, approve.0, request.0), (200, 200, 200));
    assert!(
        switched.contains("kim") && switched.contains("sam"),
        "{switched}"
    );
    assert!(merging.contains("auto-merge is on"), "{merging}");
    assert!(merged.contains("is merged"), "{merged}");
    assert!(posted(&setup).is_empty());
    assert_eq!(drafts(&address), [(on_ten, "Name it.".to_owned())]);
}

#[test]
fn a_second_review_waits_while_the_first_is_on_its_way_to_github() {
    let (mut setup, _repo, head) = teammates("pull-review-on-its-way");
    let address = daemon(&mut setup);
    let on_ten = draft(&address, &head, 10, "ten", "Name it.");
    fs::write(setup.dir.join("fake/review-post-hang"), "").unwrap();

    let first = send(
        &address,
        json!({ "drafts": [on_ten], "summary": "Looks right.", "head": head, "call": CALL,
                "event": "COMMENT" }),
    );
    eventually("the post to start", || {
        ["posting", "unsure"].contains(&column(&setup, CALL, "github").as_str())
    });
    // Another device sends the same words while the first may still land.
    let again = send(
        &address,
        json!({ "summary": "Looks right.", "head": head, "call": OTHER, "event": "COMMENT" }),
    );
    eventually("the first to reach GitHub", || {
        column(&setup, CALL, "github") == "posted"
    });

    assert_eq!(first.0, 200, "{first:?}");
    assert_eq!(again.0, 409, "{again:?}");
    assert!(why(&again).contains("still on its way"), "{again:?}");
    assert_eq!(column(&setup, OTHER, "call"), "");
    assert_eq!(posted(&setup).len(), 1);
}

#[test]
fn reads_that_find_no_login_share_one_slow_answer_from_gh() {
    let (mut setup, _repo, _head) = teammates("pull-review-no-login");
    fs::remove_file(setup.dir.join("fake/gh-user")).unwrap();
    fs::write(setup.dir.join("fake/gh-user-slow"), "").unwrap();
    let address = daemon(&mut setup);
    let log = setup.dir.join("fake/gh.log");
    let asked = || {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with(r#"["api","user"]"#))
            .count()
    };
    let before = asked();

    let started = Instant::now();
    let reads: Vec<Value> = std::thread::scope(|scope| {
        let reads: Vec<_> = (0..6)
            .map(|_| scope.spawn(|| api(&address, &format!("{PULL}/review"))))
            .collect();
        reads.into_iter().map(|read| read.join().unwrap()).collect()
    });
    let took = started.elapsed();

    for read in &reads {
        assert_eq!(read["login"], json!(null), "{read}");
    }
    assert!(took < Duration::from_secs(6), "six reads took {took:?}");
    assert!(
        asked() - before <= 2,
        "gh was asked {} times",
        asked() - before
    );
}
