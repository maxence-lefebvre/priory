use super::*;
use crate::spend::Book;

const NOW: &str = "2026-12-25T00:00:00Z";

fn state() -> Connection {
    let db = crate::state::memory();
    db.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source, reason) VALUES
           (1, 'cli:a', 'w', 's', 'failed', 'cli', 'a', 'tests failed'),
           (2, 'cli:b', 'w', 's', 'done', 'cli', 'b', NULL);
         INSERT INTO owns (task, resource) VALUES
           (2, 'github:o/r#1'), (2, 'github:o/r#2'), (2, 'github:o/r#3');",
    )
    .unwrap();
    db
}

fn close(db: &Connection, pull: u64, time: &str) {
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES (?1, 'github.pull_request.closed', ?2, ?3, ?4, '[]', 'stored')",
        params![
            format!("c{pull}-{time}"),
            format!("o/r#{pull}"),
            time,
            json!({ "repo": "o/r", "pull_request": pull, "merged": true }).to_string(),
        ],
    )
    .unwrap();
}

fn report(db: &Connection, line: &str, time: &str) {
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES (?1, 'priory.report', 'intake', ?2, ?3, '[]', 'noted')",
        params![
            format!("r-{line}"),
            time,
            json!({ "line": line }).to_string()
        ],
    )
    .unwrap();
}

fn failed(db: &Connection, task: i64, generation: i64, ended: &str) {
    db.execute(
        "INSERT INTO task_ends (task, generation, state, created, ended, run)
         VALUES (?1, ?2, 'failed', ?3, ?3, 0)",
        params![task, generation, ended],
    )
    .unwrap();
}

fn answered(db: &Connection, id: i64, by: &str, answered: &str) {
    db.execute(
        "INSERT INTO asks (id, task, step, kind, question, options, answer, answered, answered_by)
         VALUES (?1, 1, 's', 'step', 'Ship it?', '[]', 'yes', ?2, ?3)",
        params![id, answered, by],
    )
    .unwrap();
}

fn journal(db: &Connection, id: &str, at: &str) {
    let ms = at.parse::<jiff::Timestamp>().unwrap().as_millisecond();
    db.execute(
        "INSERT INTO journal_entries (id, trigger, kind, body, task, written, at)
         VALUES (?1, 'lookout', 'note', ?2, 'cli:a', ?3, ?4)",
        params![id, format!("saw {id}\nmore"), at, ms],
    )
    .unwrap();
}

fn read(db: &Connection, query: &str) -> Value {
    let asked = Asked::of(query).unwrap();
    page(
        db,
        &Book::default(),
        &Default::default(),
        &asked,
        NOW.parse().unwrap(),
    )
    .unwrap()
}

fn lines(page: &Value) -> Vec<String> {
    let items = page["items"].as_array().unwrap();
    let line = |item: &Value| format!("{} {}", item["kind"].as_str().unwrap(), item["line"]);
    items.iter().map(line).collect()
}

#[test]
fn each_kind_lists_what_falls_in_the_range_newest_first() {
    let db = state();
    for (inside, time) in [
        (true, "2026-12-22T10:00:00Z"),
        (false, "2026-12-10T10:00:00Z"),
    ] {
        let pull = if inside { 1 } else { 2 };
        close(&db, pull, time);
        report(&db, if inside { "in" } else { "out" }, time);
        answered(&db, pull as i64 * 10 + 1, "autopilot", time);
        answered(&db, pull as i64 * 10 + 2, "auto", time);
        answered(&db, pull as i64 * 10 + 3, "agent:lead", time);
        failed(&db, pull as i64, 1, time);
        journal(&db, if inside { "in" } else { "out" }, time);
    }
    answered(&db, 99, "cli", "2026-12-23T10:00:00Z");
    db.execute(
        "INSERT INTO remote_merges VALUES ('o/r#9', 'laptop', 'cli:z', '2026-12-23T00:00:00Z')",
        [],
    )
    .unwrap();

    let page = read(&db, "since=2026-12-20T00:00:00Z");

    assert_eq!(
        lines(&page),
        [
            "answer \"Ship it?\"",
            "merge \"o/r#9 merged\"",
            "report \"intake: in\"",
            "merge \"o/r#1 merged\"",
            "lead \"Ship it?\"",
            "journal \"note: saw in\"",
            "autopilot \"Ship it?\"",
            "auto \"Ship it?\"",
        ]
    );
    assert_eq!(
        (&page["items"][0]["by"], &page["items"][0]["person"]),
        (&json!("cli"), &Value::Null)
    );
    assert_eq!(page["items"][1]["runner"], "laptop");
    assert_eq!(page["items"][3]["key"], "cli:b");
    assert_eq!(page["failures"][0]["line"], "tests failed");
    assert_eq!(page["failed"], 1);
    assert_eq!(
        (&page["more"], &page["next"]),
        (&json!(false), &Value::Null)
    );
}

#[test]
fn a_seen_press_lists_who_saw_what_and_an_auto_answer_says_why_it_cannot_be_overturned() {
    let db = state();
    answered(&db, 5, "auto", "2026-12-22T10:00:00Z");
    answered(&db, 6, "cli", "2026-12-22T11:00:00Z");
    db.execute(
        "INSERT INTO trace (id, type, time, event) VALUES ('t1', 'factory.desk.acknowledged',
           '2026-12-22T12:00:00.000Z', json_object('data', json_object('task', '1', 'key', 'cli:a',
             'item', json_object('kind', 'failed', 'id', '1'), 'priority', 'alarm', 'by', 'ana')))",
        [],
    )
    .unwrap();

    let page = read(&db, "since=2026-12-20T00:00:00Z");

    assert_eq!(
        lines(&page),
        [
            "seen \"failed 1\"",
            "answer \"Ship it?\"",
            "auto \"Ship it?\"",
        ]
    );
    let seen = &page["items"][0];
    assert_eq!((&seen["person"], &seen["task"]), (&json!("ana"), &json!(1)));
    assert_eq!(seen["item"], json!({ "kind": "failed", "id": "1" }));
    assert_eq!(
        page["items"][1]["overturn_refusal"],
        "ask 6 was answered by cli, not auto: only an auto answer can be overturned"
    );
    // Task 1 failed: nobody would hear the overturn.
    assert_eq!(page["items"][2]["overturn_refusal"], "task 1 is failed");
    db.execute("UPDATE tasks SET state = 'running' WHERE id = 1", [])
        .unwrap();
    let page = read(&db, "since=2026-12-20T00:00:00Z");
    assert_eq!(page["items"][2]["overturn_refusal"], Value::Null);
}

#[test]
fn a_merge_two_runners_report_and_a_task_that_failed_twice_are_one_item_each() {
    let db = state();
    close(&db, 1, "2026-12-22T10:00:00Z");
    db.execute(
        "INSERT INTO remote_merges VALUES ('o/r#1', 'laptop', 'cli:b', '2026-12-22T10:00:00Z')",
        [],
    )
    .unwrap();
    // A pull request whose first merged close is older than the range shows nothing.
    close(&db, 2, "2026-12-01T10:00:00Z");
    close(&db, 2, "2026-12-22T11:00:00Z");
    failed(&db, 1, 1, "2026-12-21T10:00:00Z");
    failed(&db, 1, 2, "2026-12-23T10:00:00Z");

    let page = read(&db, "since=2026-12-20T00:00:00Z");

    assert_eq!(lines(&page), ["merge \"o/r#1 merged\""]);
    assert_eq!(page["failures"][0]["times"], 2);
    assert_eq!(page["failures"][0]["at"], "2026-12-23T10:00:00.000Z");
    assert_eq!(page["failed"], 1);
}

#[test]
fn a_failure_older_than_the_first_page_still_shows_and_counts() {
    let db = state();
    for (pull, time) in [(1, "2026-12-23T10:00:00Z"), (2, "2026-12-23T11:00:00Z")] {
        close(&db, pull, time);
    }
    failed(&db, 1, 1, "2026-12-21T10:00:00Z");

    let first = read(&db, "since=2026-12-20T00:00:00Z&limit=1");
    let next = first["next"].as_str().unwrap().replace('|', "%7C");
    let second = read(
        &db,
        &format!("since=2026-12-20T00:00:00Z&limit=1&before={next}"),
    );

    assert_eq!(first["more"], true);
    assert_eq!(first["failures"][0]["line"], "tests failed");
    assert_eq!(first["failures"][0]["state"], "failed");
    assert_eq!(first["failed"], 1);
    assert_eq!(second["failures"], json!([]));
    assert_eq!(
        second["failed"],
        Value::Null,
        "only the first page counts them"
    );
}

#[test]
fn a_failure_that_is_over_says_so_and_not_the_reason_the_task_has_now() {
    let db = state();
    failed(&db, 1, 1, "2026-12-23T10:00:00Z");
    db.execute_batch(
        "UPDATE tasks SET state = 'done', reason = 'stopped for task 12' WHERE id = 1",
    )
    .unwrap();

    let failure = &read(&db, "since=2026-12-20T00:00:00Z")["failures"][0];

    assert_eq!(failure["line"], "failed, now done");
    assert_eq!(failure["state"], "done");
}

#[test]
fn a_merge_says_what_landed_from_its_close_its_task_or_another_runners_request() {
    let db = state();
    db.execute_batch(
        "UPDATE tasks SET tldr = 'Page the orders' WHERE id = 2;
         INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           ('q', 'priory.request', 'cli:z', '2026-12-20T09:00:00Z',
            '{\"tldr\": \"Cache the prices\"}', '[]', 'stored');
         INSERT INTO claims (key, runner, request) VALUES ('cli:z', 'laptop', 'q');
         INSERT INTO remote_merges VALUES ('o/r#9', 'laptop', 'cli:z', '2026-12-23T00:00:00Z');",
    )
    .unwrap();
    close(&db, 1, "2026-12-22T10:00:00Z");
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES ('c2', 'github.pull_request.closed', 'o/r#2', '2026-12-22T11:00:00Z', ?1, '[]',
           'stored')",
        [
            json!({ "repo": "o/r", "pull_request": 2, "merged": true, "title": "Show the VAT" })
                .to_string(),
        ],
    )
    .unwrap();

    let page = read(&db, "since=2026-12-20T00:00:00Z");

    assert_eq!(
        lines(&page),
        [
            "merge \"o/r#9 merged: Cache the prices\"",
            "merge \"o/r#2 merged: Show the VAT\"",
            "merge \"o/r#1 merged: Page the orders\"",
        ]
    );
    assert_eq!(page["items"][1]["title"], "Show the VAT");
}

#[test]
fn pages_stop_at_the_limit_split_a_tie_and_join_to_one_read() {
    let db = state();
    for (line, time) in [
        ("a", "2026-12-21T10:00:00Z"),
        ("b", "2026-12-21T10:00:00Z"),
        ("c", "2026-12-21T10:00:00Z"),
        ("d", "2026-12-22T10:00:00Z"),
    ] {
        report(&db, line, time);
    }
    journal(&db, "j", "2026-12-21T10:00:00Z");
    let since = "since=2026-12-20T00:00:00Z";
    let whole = lines(&read(&db, since));
    assert_eq!(whole.len(), 5);
    assert_eq!(read(&db, &format!("{since}&limit=5"))["more"], false);
    assert_eq!(read(&db, &format!("{since}&limit=4"))["more"], true);

    let mut walked = Vec::new();
    let mut query = format!("{since}&limit=2");
    loop {
        let page = read(&db, &query);
        walked.extend(lines(&page));
        let Some(next) = page["next"].as_str() else {
            break;
        };
        query = format!("{since}&limit=2&before={}", next.replace('|', "%7C"));
    }
    assert_eq!(walked, whole);
}

#[test]
fn reading_starts_at_the_line_and_leaves_it_where_it_was() {
    let db = state();
    report(&db, "before", "2026-12-21T10:00:00Z");
    report(&db, "after", "2026-12-23T10:00:00Z");
    db.execute_batch(
        "INSERT INTO visits (person, seen) VALUES ('me', '2026-12-24T23:00:00Z');
         INSERT INTO visit_lines (person, line, looked)
           VALUES ('me', '2026-12-22T00:00:00Z', '2026-12-24T23:00:00Z');",
    )
    .unwrap();

    let page = read(&db, "");

    assert_eq!(lines(&page), ["report \"intake: after\""]);
    assert_eq!(page["since"], "2026-12-22T00:00:00.000Z");
    let line: String = db
        .query_row(
            "SELECT line FROM visit_lines WHERE person = 'me'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(line, "2026-12-22T00:00:00Z");
}

/// Records that `me` looked at `at`, `active` when a person was behind the look.
fn look(db: &Connection, at: &str, active: bool) {
    let visit = crate::state::Visit {
        person: "me".to_owned(),
        at: at.parse().unwrap(),
        task: None,
        active,
    };
    crate::state::seen(db, &visit).unwrap();
}

/// Where History's Since I looked starts once `me` looked at each of `looks`, in order, each
/// with a person behind it.
fn line_after(db: &Connection, looks: &[&str]) -> Value {
    for at in looks {
        look(db, at, true);
    }
    read(db, "")["since"].clone()
}

#[test]
fn a_desk_on_screen_with_no_one_at_it_neither_moves_nor_measures_the_line() {
    let db = state();
    line_after(&db, &["2026-12-24T08:00:00Z", "2026-12-24T20:00:00Z"]);
    // A Desk left on a second screen all night looks every quiet hour.
    for hour in 21..24 {
        look(&db, &format!("2026-12-24T{hour}:30:00Z"), false);
    }
    let visit: String = db
        .query_row("SELECT seen FROM visits WHERE person = 'me'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(visit, "2026-12-24T23:30:00Z", "last_visit still moves");
    // The morning's first look counts from the evening's last one by a person.
    assert_eq!(
        line_after(&db, &["2026-12-25T07:00:00Z"]),
        "2026-12-24T20:00:00.000Z"
    );
}

#[test]
fn a_look_an_exact_hour_after_the_one_before_starts_a_visit() {
    let db = state();
    for (before, after) in [
        ("2026-12-24T08:00:00Z", "2026-12-24T09:00:00Z"),
        ("2026-12-24T09:00:00Z", "2026-12-24T10:00:00Z"),
        ("2026-12-24T10:00:00Z", "2026-12-24T11:00:00Z"),
        ("2026-12-24T13:17:00Z", "2026-12-24T14:17:00Z"),
    ] {
        assert_eq!(
            line_after(&db, &[before, after]),
            format!("{}.000Z", before.trim_end_matches('Z')),
            "{after}"
        );
    }
}

#[test]
fn a_clock_ahead_counts_as_now_and_cannot_freeze_the_line() {
    let db = state();
    look(&db, "2026-12-24T08:00:00Z", true);
    look(&db, "2100-01-01T00:00:00Z", true);
    let looked: String = db
        .query_row(
            "SELECT looked FROM visit_lines WHERE person = 'me'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        looked.parse::<jiff::Timestamp>().unwrap() <= priory_runtime::clock::wall(),
        "{looked}"
    );
}

#[test]
fn a_look_an_hour_after_the_one_before_starts_a_visit_and_the_line_is_its_end() {
    // A first visit ever counts from a day ago.
    assert_eq!(
        line_after(&state(), &["2026-12-24T22:00:00Z"]),
        "2026-12-24T00:00:00.000Z"
    );
    // Desk, History, a row, Back, a reload or a direct open: each look inside the hour, from any
    // device or tab, leaves the line.
    let db = state();
    assert_eq!(
        line_after(&db, &["2026-12-24T08:00:00Z", "2026-12-24T20:00:00Z"]),
        "2026-12-24T08:00:00.000Z"
    );
    assert_eq!(
        line_after(&db, &["2026-12-24T20:10:00Z", "2026-12-24T20:59:00Z"]),
        "2026-12-24T08:00:00.000Z"
    );
    // Away an hour or more, as a tab left open for days is between its looks: a new visit, whose
    // line is the last look before it.
    assert_eq!(
        line_after(&db, &["2026-12-24T23:59:00Z"]),
        "2026-12-24T20:59:00.000Z"
    );
    // A stale look moves nothing.
    assert_eq!(
        line_after(&db, &["2026-12-20T00:00:00Z"]),
        "2026-12-24T20:59:00.000Z"
    );
}

#[test]
fn a_bad_parameter_is_refused() {
    for (query, refusal) in [
        (
            "since=yesterday",
            "since is a time such as 2026-12-24T18:00:00Z",
        ),
        (
            "before=2026-12-21T10:00:00Z%7Cnope%7C1",
            "before is the `next` of a page",
        ),
        ("before=x", "before is the `next` of a page"),
        ("limit=0", "limit is a whole number from 1 to 200"),
        ("limit=201", "limit is a whole number from 1 to 200"),
        ("since=%zz", "since is not percent-encoded UTF-8"),
        (
            "kind=merge",
            "history takes since=TIME, before=CURSOR and limit=N",
        ),
    ] {
        assert_eq!(Asked::of(query).unwrap_err(), refusal, "{query}");
    }
}

#[test]
fn no_statement_reads_the_inbox_outside_its_range() {
    let db = state();
    for statement in statements() {
        let plan = crate::state::query_plan(&db, &statement);
        for step in plan
            .lines()
            .map(|step| step.trim_start_matches(['|', '`', '-', ' ']))
        {
            let inbox = ["inbox ", "earlier "].iter().any(|table| {
                step.starts_with(&format!("SCAN {table}"))
                    || step.starts_with(&format!("SEARCH {table}"))
            });
            if !inbox {
                continue;
            }
            // A merge's title reads its task's request by id: one row, never a range.
            assert!(
                step.ends_with("USING INDEX inbox_by_day (<expr>>? AND <expr><?)")
                    || step.ends_with("USING INDEX inbox_closes_by_day (<expr>>? AND <expr><?)")
                    || step.ends_with("USING INDEX inbox_by_subject (subject=?)")
                    || step.contains("USING INDEX sqlite_autoindex_inbox_1 (id=?)"),
                "{step}\nin the plan of {statement}:\n{plan}"
            );
        }
    }
}

#[test]
fn the_feed_lists_the_merges_merged_counts_from_each_time() {
    let db = state();
    close(&db, 1, "2026-12-21T10:00:00Z");
    close(&db, 1, "2026-12-23T10:00:00Z");
    close(&db, 2, "2026-12-22T10:00:00Z");
    close(&db, 3, "2026-12-19T10:00:00Z");
    // A close stored twice in one second, a merge posted before this machine saw it, and one
    // only another runner saw.
    db.execute_batch(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
           SELECT 'twin', type, subject, time, data, links, outcome FROM inbox
           WHERE subject = 'o/r#1' AND time = '2026-12-21T10:00:00Z';
         INSERT INTO remote_merges VALUES ('o/r#2', 'laptop', NULL, '2026-12-20T08:00:00Z'),
           ('o/r#7', 'laptop', NULL, '2026-12-22T12:00:00Z');",
    )
    .unwrap();
    for since in [
        "2026-12-18T00:00:00Z",
        "2026-12-20T09:00:00Z",
        "2026-12-21T12:00:00Z",
        "2026-12-23T00:00:00Z",
    ] {
        let merged: Vec<String> = db
            .prepare(&format!(
                "{} SELECT subject FROM merged WHERE julianday(time) >= julianday(?1)
                 ORDER BY time DESC",
                crate::merge_lines::MERGED
            ))
            .unwrap()
            .query_map([since], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let page = read(&db, &format!("since={since}"));
        let listed: Vec<&str> = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["pull_request"].as_str().unwrap())
            .collect();
        assert_eq!(listed, merged, "since {since}");
    }
}
