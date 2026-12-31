//! A report a runner writes shows on every machine, and a pick or comment made on another machine
//! lands on its runner.

use super::*;

const PICK: &str = "2026-11-21_agree_ship";

/// A report with one row whose pick snoozes `ask` on `Not today`, so the pick applies at once.
fn report(ask: &str, text: &str) -> serde_json::Value {
    json!({
        "date": "2026-11-21",
        "since": "2026-11-20T18:00:00Z",
        "greeting": "Bonjour, Sam",
        "sections": [{ "id": "agree", "title": "To agree", "rows": [{
            "id": "ship", "key": "ENG-7", "text": text,
            "pick": { "id": PICK, "options": ["Not today", "Later"],
                      "asks": { "Not today": { "act": "snooze", "ask": ask, "until": "2099-11-24T06:00:00Z" } } }
        }] }]
    })
}

/// Stores `report` as task 1's on runner `a`, as `priory report put` does.
fn put(a: &Setup, report: &serde_json::Value) {
    let file = a.dir.join("report.json");
    fs::write(&file, report.to_string()).unwrap();
    let put = a.priory(&["report", "put", "1", file.to_str().unwrap()]);
    assert!(put.status.success(), "{put:?}");
}

/// The view's report `a:1` once `done` holds for it.
fn viewed(address: &str, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, body) = runner_http(address, "GET", "/api/reports/a:1", "");
        if status == 200 && done(&body["report"]) {
            return body["report"].clone();
        }
        assert!(Instant::now() < deadline, "{status} {body}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `priory args` on `setup` once its restarted daemon listens.
fn until_listening(setup: &Setup, args: &[&str]) -> Exit {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let exit = setup.priory(args);
        if !stderr(&exit).contains("no priory daemon listens") || Instant::now() > deadline {
            return exit;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn stderr(exit: &Exit) -> String {
    String::from_utf8_lossy(&exit.stderr).into_owned()
}

#[test]
fn a_report_put_on_a_runner_shows_on_a_view_only_machine_whose_pick_lands_on_the_runner() {
    let (a, _laptop, ask, address) = asked_on_a_viewed("view-only-reports");
    let mut written = report(&ask, "Ship the cache today?");
    written["headline"] = json!("The cache ships");
    written["sections"].as_array_mut().unwrap().push(json!({
        "id": "ci", "title": "CI", "kind": "chart",
        "chart": { "form": "bars", "labels": ["Mon", "Tue"], "values": [3, 4] }
    }));
    put(&a, &written);

    let shown = viewed(&address, |report| report["revision"] == 1);
    let (_, listed) = runner_http(&address, "GET", "/api/reports", "");
    let (_, latest) = runner_http(&address, "GET", "/api/reports/latest", "");
    let (status, picked) = post(
        &address,
        "/api/reports/pick",
        json!({ "pick": PICK, "option": "Not today", "revision": 1 }),
    );

    assert_eq!(
        [
            &shown["runner"],
            &shown["key"],
            &shown["sections"][0]["rows"][0]["text"]
        ],
        [
            &json!("a"),
            &json!(ASKED_KEY),
            &json!("Ship the cache today?")
        ]
    );
    assert_eq!(listed["reports"][0]["task"], "a:1", "{listed}");
    assert_eq!(latest["report"]["task"], "a:1", "{latest}");
    assert_eq!((status, &picked["sent"]), (202, &json!("a")), "{picked}");
    let mirrored = viewed(&address, |report| report["revision"] == 2);
    assert_eq!(
        mirrored["sections"][0]["rows"][0]["pick"]["chosen"],
        "Not today"
    );
    let own = a.priory(&["report", "show", "1", "--json"]);
    let own: serde_json::Value = serde_json::from_slice(&own.stdout).unwrap();
    assert_eq!(
        own["report"]["sections"][0]["rows"][0]["pick"]["chosen"],
        "Not today"
    );
    assert_eq!(mirrored["sections"][1], own["report"]["sections"][1]);
    assert_eq!(mirrored["sections"][1]["rows"][1]["text"], "Tue: 4");
    assert_eq!(listed["reports"][0]["headline"], "The cache ships");
}

#[test]
fn a_comment_from_a_view_only_machine_goes_to_the_runner_which_refuses_it_as_its_own_cli_does() {
    let (a, laptop, ask, address) = asked_on_a_viewed("view-only-report-comment");
    put(&a, &report(&ask, "Ship the cache today?"));
    viewed(&address, |report| report["revision"] == 1);

    // A comment tells the report's agent, and an approve step runs none, so its runner refuses it.
    // The view's server says it sent it, and the report keeps its revision.
    let (status, body) = post(
        &address,
        "/api/reports/comment",
        json!({ "row": "ship", "text": "Why?", "revision": 1, "report": "a:1" }),
    );
    let on_a = a.priory(&["report", "comment", "ship", "--expected", "1", "Why?"]);
    let sent = laptop
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_FACTORY", laptop.dir.join("factory"))
        .env("PRIORY_NOW", T0)
        .args(["report", "comment", "ship", "--expected", "1", "Why?"])
        .output()
        .unwrap();

    let refused = stderr(&on_a);
    assert!(refused.starts_with("priory report comment: "), "{refused}");
    assert_eq!((status, &body["sent"]), (202, &json!("a")), "{body}");
    assert_eq!(stderr(&sent), refused);
}

#[test]
fn a_comment_on_a_number_from_a_view_only_machine_reaches_the_runner_through_its_checks() {
    let (a, laptop, ask, address) = asked_on_a_viewed("view-only-report-anchor");
    let mut written = report(&ask, "Ship the cache today?");
    written["sections"].as_array_mut().unwrap().push(json!({
        "id": "numbers", "title": "Numbers", "kind": "stats",
        "stats": [{ "label": "Orders", "value": 41 }]
    }));
    put(&a, &written);
    viewed(&address, |report| report["revision"] == 1);
    let anchor = [
        "--anchor",
        "stat",
        "--section",
        "numbers",
        "--label",
        "Orders",
    ];
    let comment = |task: &str| {
        let mut args = vec!["report", "comment"];
        args.extend(anchor);
        args.extend(["--expected", "1", "Why?", "--task", task]);
        args.into_iter().map(str::to_owned).collect::<Vec<_>>()
    };

    // As for a row, the approve step runs no agent, so the runner refuses what would wake it.
    let (status, body) = post(
        &address,
        "/api/reports/comment",
        json!({ "anchor": { "kind": "stat", "section": "numbers", "label": "Orders" },
                "text": "Why?", "revision": 1, "report": "a:1" }),
    );
    let on_a = a.priory(&comment("1").iter().map(String::as_str).collect::<Vec<_>>());
    let sent = laptop
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_FACTORY", laptop.dir.join("factory"))
        .env("PRIORY_NOW", T0)
        .args(comment("a:1"))
        .output()
        .unwrap();

    let refused = stderr(&on_a);
    assert!(
        refused.starts_with("priory report comment: section numbers, number Orders: "),
        "{refused}"
    );
    assert_eq!((status, &body["sent"]), (202, &json!("a")), "{body}");
    assert_eq!(stderr(&sent), refused);
}

#[test]
fn a_pick_from_a_view_only_machine_at_an_old_revision_is_refused_with_the_runners_error() {
    let (a, laptop, ask, address) = asked_on_a_viewed("view-only-report-conflict");
    put(&a, &report(&ask, "Ship the cache today?"));
    viewed(&address, |report| report["revision"] == 1);
    let picked = a.priory(&["report", "pick", PICK, "Not today", "--expected", "1"]);
    assert!(picked.status.success(), "{picked:?}");

    // The view's copy may still be at revision 1, when the runner refuses it, or at 2 already.
    let (status, body) = post(
        &address,
        "/api/reports/pick",
        json!({ "pick": PICK, "option": "Later", "revision": 1 }),
    );
    let on_a = a.priory(&["report", "pick", PICK, "Later", "--expected", "1"]);
    let sent = laptop
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_FACTORY", laptop.dir.join("factory"))
        .env("PRIORY_NOW", T0)
        .args(["report", "pick", PICK, "Later", "--expected", "1"])
        .output()
        .unwrap();

    let why = "task 1's report is at revision 2, not 1";
    // A view whose copy is at revision 2 refuses it itself, else it sends it and `a` refuses it.
    assert!(
        (status, &body["error"]) == (409, &json!(why))
            || (status, &body["sent"]) == (202, &json!("a")),
        "{status} {body}"
    );
    assert_eq!(stderr(&on_a), format!("priory report pick: {why}\n"));
    assert_eq!(stderr(&sent), format!("priory report pick: {why}\n"));
}

#[test]
fn a_130_kb_report_reaches_a_view_only_machine_whole_in_parts_and_one_over_512_kb_without_sections()
{
    let (a, _laptop, ask, address) = asked_on_a_viewed("view-only-report-parts");
    let text = "Ship the \"cache\" today? Déjà vu. ".repeat(130 * 1024 / 34);
    put(&a, &report(&ask, &text));

    let shown = viewed(&address, |report| report["revision"] == 1);

    assert_eq!(
        (&shown["sections"][0]["rows"][0]["text"], &shown["cut"]),
        (&json!(text), &json!(null))
    );
    let parts: Vec<_> = on_log(&a, "priory.report.posted")
        .into_iter()
        .map(|message| {
            (
                message.data["part"].as_i64(),
                message.data["parts"].as_i64(),
            )
        })
        .collect();
    let count = parts.len() as i64;
    assert!(count > 1, "{parts:?}");
    assert_eq!(
        parts,
        (0..count)
            .map(|part| (Some(part), Some(count)))
            .collect::<Vec<_>>()
    );

    put(&a, &report(&ask, &"x".repeat(600 * 1024)));
    let cut = viewed(&address, |report| report["revision"] == 2);

    assert!(cut["cut"].as_i64().unwrap() > 600 * 1024, "{cut}");
    assert_eq!(
        (&cut["sections"], &cut["greeting"]),
        (&json!([]), &json!("Bonjour, Sam"))
    );
}

/// The largest block of `kind` Priory takes, its text written in `\u{1}`, which JSON escapes in six
/// bytes, and its numbers in the longest form JSON writes.
fn largest(kind: &str) -> serde_json::Value {
    let text = |length: usize| "\u{1}".repeat(length);
    let value = -1.234_567_890_123_456_7e-300;
    let block = match kind {
        "stats" => json!(vec![
            json!({ "label": text(80), "value": value, "previous": value,
                                      "unit": text(16), "better": "up" });
            8
        ]),
        "chart" => json!({ "form": "line", "labels": vec![text(40); 60], "values": vec![value; 60],
                           "previous": vec![value; 60], "unit": text(16), "note": text(280) }),
        "table" => json!({ "columns": vec![json!({ "title": text(80), "align": "right" }); 12],
                           "cells": vec![vec![text(9); 12]; 166] }),
        _ => json!(text(20_000)),
    };
    let field = if kind == "prose" { "text" } else { kind };
    json!({ "date": "2026-11-21", "since": "2026-11-20T18:00:00Z", "greeting": "Bonjour, Sam",
            "headline": text(120), "line": text(280),
            "sections": [{ "id": kind, "title": text(80), "kind": kind, field: block }] })
}

#[test]
fn the_largest_report_of_each_block_reaches_another_machine_whole() {
    let (a, _laptop, _ask, address) = asked_on_a_viewed("largest-blocks");

    for (revision, kind) in (1..).zip(["stats", "chart", "table", "prose"]) {
        put(&a, &largest(kind));
        let shown = viewed(&address, |report| report["revision"] == revision);
        let own = a.priory(&["report", "show", "1", "--json"]);
        let own: serde_json::Value = serde_json::from_slice(&own.stdout).unwrap();

        assert_eq!(shown["cut"], json!(null), "{kind}");
        assert_eq!(shown["sections"], own["report"]["sections"], "{kind}");
    }
}

#[test]
fn a_runner_posts_its_reports_of_the_last_30_days_once_and_not_again_after_a_restart() {
    let (mut a, _laptop, ask, address) = asked_on_a_viewed("report-backfill");
    a.crash();
    put(&a, &report(&ask, "Ship the cache today?"));
    // As a build before report posts left them: task 1's written 10 days ago, task 2's 40.
    rusqlite::Connection::open(a.dir.join("priory.db"))
        .unwrap()
        .execute_batch(
            "CREATE TEMP TABLE copy AS SELECT * FROM tasks WHERE id = 1;
             UPDATE copy SET id = 2, key = 'cli:old';
             INSERT INTO tasks SELECT * FROM copy;
             INSERT INTO reports SELECT 2, 1, report,
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-40 days') FROM reports WHERE task = 1;
             UPDATE reports SET put = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 days')
               WHERE task = 1;",
        )
        .unwrap();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    viewed(&address, |report| report["revision"] == 1);
    a.crash();
    a.start_with(exe, &[("PRIORY_NOW", T0)]);

    let picked = until_listening(
        &a,
        &["report", "pick", PICK, "Not today", "--expected", "1"],
    );

    assert!(picked.status.success(), "{picked:?}");
    viewed(&address, |report| report["revision"] == 2);
    let posts: Vec<_> = on_log(&a, "priory.report.posted")
        .into_iter()
        .map(|post| (post.data["task"].clone(), post.data["revision"].clone()))
        .collect();
    assert_eq!(posts, [(json!(1), json!(1)), (json!(1), json!(2))]);
    let (_, listed) = runner_http(&address, "GET", "/api/reports", "");
    assert_eq!(listed["reports"].as_array().unwrap().len(), 1, "{listed}");
}

#[test]
fn a_report_post_an_older_build_ignored_shows_once_the_view_only_machine_starts_again() {
    let (_a, mut laptop, _ask, _address) = asked_on_a_viewed("report-replay");
    laptop.crash();
    let post = json!({
        "runner": "a", "task": 1, "key": ASKED_KEY, "revision": 3, "written": 3,
        "put": "2026-11-21T09:00:00.000Z",
        "report": { "date": "2026-11-21", "since": "2026-11-20T18:00:00Z",
                    "greeting": "From an older build", "sections": [], "task": 1, "revision": 3 }
    });
    let db = rusqlite::Connection::open(laptop.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES (lower(hex(randomblob(16))), 'priory.report.posted', ?1,
           '2026-11-21T09:00:00Z', ?2, '[]', 'ignored')",
        rusqlite::params![ASKED_KEY, post.to_string()],
    )
    .unwrap();

    let address = laptop.start_viewing(T0);

    let shown = viewed(&address, |report| report["revision"] == 3);
    assert_eq!(shown["greeting"], "From an older build");
    let left: i64 = db
        .query_row(
            "SELECT count(*) FROM inbox WHERE type = 'priory.report.posted'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

/// Runs `priory args` on `laptop` as a run's shell would after dropping its session: through a
/// shell that holds `PRIORY_SESSION`, with the variable unset for the command alone.
fn from_a_run(laptop: &Setup, args: &[&str]) -> Exit {
    laptop
        .command("sh")
        .env_remove("PRIORY_PROC")
        .env("PRIORY_SESSION", "s")
        .env("PRIORY_FACTORY", laptop.dir.join("factory"))
        .env("PRIORY_NOW", T0)
        .arg("-c")
        .arg("env -u PRIORY_SESSION \"$0\" \"$@\"; exit $?")
        .arg(env!("CARGO_BIN_EXE_priory"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn a_run_whose_parent_holds_its_session_cannot_pick_comment_or_answer_on_another_runner() {
    let (a, laptop, ask, address) = asked_on_a_viewed("remote-report-from-a-run");
    put(&a, &report(&ask, "Ship the cache today?"));
    viewed(&address, |report| report["revision"] == 1);
    let remote_ask = format!("a:{ask}");

    let pick = from_a_run(
        &laptop,
        &["report", "pick", PICK, "Not today", "--expected", "1"],
    );
    let comment = from_a_run(
        &laptop,
        &["report", "comment", "ship", "--expected", "1", "Why?"],
    );
    let answer = from_a_run(
        &laptop,
        &["answer", "--revision", "1", &remote_ask, "Approve"],
    );

    let refused = |verb: &str, line: &str| {
        format!(
            "priory {verb}: {line}: only a person calls it, and this call comes from a run \
             (a parent process sets PRIORY_SESSION). Priory changed nothing.\n"
        )
    };
    // `priory` refuses a person's verb itself, and the comment where it would publish.
    let own = |verb: &str| {
        format!(
            "priory {verb}: only a person runs it, and this shell is a run's \
             (a parent process sets PRIORY_SESSION)\n"
        )
    };
    assert_eq!(
        [stderr(&pick), stderr(&comment), stderr(&answer)],
        [
            own("report"),
            refused("report comment", "comment"),
            own("answer"),
        ]
    );
    for kind in [
        "priory.report.picked",
        "priory.report.commented",
        "priory.ask.answered",
    ] {
        assert_eq!(on_log(&a, kind).len(), 0, "{kind}");
    }
}

#[test]
fn a_pick_whose_id_two_runners_reports_hold_lands_on_the_report_it_names_and_is_refused_unnamed() {
    let (a, laptop, ask, address) = asked_on_a_viewed("remote-report-same-pick");
    put(&a, &report(&ask, "Ship the cache today?"));
    viewed(&address, |report| report["revision"] == 1);
    // Runner b's report of its task 7 holds a pick of the same id, as each machine's ids are its own.
    rusqlite::Connection::open(laptop.dir.join("priory.db"))
        .unwrap()
        .execute(
            "INSERT INTO remote_reports (runner, task, key, revision, written, put, report)
             SELECT 'b', 7, 'cli:7', 1, 1, put, report FROM remote_reports
             WHERE runner = 'a' AND task = 1",
            [],
        )
        .unwrap();
    let pick = |report: Option<&str>| {
        let mut body = json!({ "pick": PICK, "option": "Not today", "revision": 1 });
        if let Some(report) = report {
            body["report"] = json!(report);
        }
        post(&address, "/api/reports/pick", body)
    };

    let unnamed = pick(None);
    let named = pick(Some("a:1"));

    assert_eq!(
        (unnamed.0, &unnamed.1["error"]),
        (
            422,
            &json!(format!(
                "the pick {PICK} is on reports of a, b: name one with --task RUNNER:TASK"
            ))
        )
    );
    assert_eq!(
        (named.0, &named.1["sent"]),
        (202, &json!("a")),
        "{}",
        named.1
    );
    let mirrored = viewed(&address, |report| report["revision"] == 2);
    assert_eq!(
        mirrored["sections"][0]["rows"][0]["pick"]["chosen"],
        "Not today"
    );
    let picked: Vec<_> = on_log(&laptop, "priory.report.picked")
        .into_iter()
        .map(|message| message.data["task"].clone())
        .collect();
    assert_eq!(picked, [json!(1)]);
}

#[test]
fn a_view_answers_a_pick_for_a_runner_that_never_applies_it_at_once_and_keeps_serving() {
    let (mut a, _laptop, ask, address) = asked_on_a_viewed("remote-report-slow-runner");
    put(&a, &report(&ask, "Ship the cache today?"));
    viewed(&address, |report| report["revision"] == 1);
    a.crash();

    // More writes than the server has workers, each to a runner that reads none of them.
    let answered: Vec<_> = (0..9)
        .map(|_| {
            let started = Instant::now();
            let (status, body) = post(
                &address,
                "/api/reports/pick",
                json!({ "pick": PICK, "option": "Not today", "revision": 1, "report": "a:1" }),
            );
            (status, body["sent"].clone(), started.elapsed())
        })
        .collect();

    for (status, sent, took) in &answered {
        assert_eq!((*status, sent), (202, &json!("a")));
        assert!(*took < Duration::from_secs(1), "{took:?}");
    }
}
