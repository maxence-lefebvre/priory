use super::*;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use rusqlite::Connection;

const REPO: &str = "owner/repo";
const C1: &str = "1111111111111111111111111111111111111111";
const C2: &str = "2222222222222222222222222222222222222222";

/// A factory whose `build` workflow's `implement` step an agent runs, with `settings` as its
/// `factory.toml`.
fn factory(name: &str, settings: &str) -> Factory {
    let dir = std::env::temp_dir().join(format!("priory-verdicts-{name}-{}", std::process::id()));
    for (path, text) in [
        ("factory.toml", settings),
        (
            "agents/implementer/agent.md",
            "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
        ),
        (
            "workflows/build.toml",
            "start = \"plan\"\n\n[[steps]]\nid = \"plan\"\ndecides = \"model\"\n\
             agent = \"implementer\"\nprompt = \"Plan.\"\neffect = \"read\"\n\
             next = { green = \"implement\" }\n\n[[steps]]\nid = \"implement\"\n\
             decides = \"model\"\nagent = \"implementer\"\nprompt = \"Implement.\"\n\
             effect = \"reversible\"\nnext = { passed = \"done\", failed = \"stop\" }\n",
        ),
    ] {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    priory_factory::factory::load(&dir).0
}

fn on(name: &str) -> Factory {
    factory(name, "name = \"demo\"\n[patterns]\ncomments = true\n")
}

fn trace(factory: &Factory) -> Trace<'_> {
    Trace {
        factory,
        revision: None,
        machine: None,
        runner: None,
        usage: priory_runtime::transcript::usage,
    }
}

/// Task 1, which wrote pull request #7: run 10 ended `plan` with result commit C1 at 10:00, and
/// run 11 ended `implement` with C2 at 11:00, the step that graded the task.
fn task() -> Connection {
    let db = crate::state::memory();
    db.execute_batch(&format!(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'cli:a', 'build', 'implement', 'running', 'cli', 'a');
         INSERT INTO pull_requests (task, resource, branch, base)
           VALUES (1, '{pull}', 'priory/a', 'main');
         INSERT INTO runs (id, task, step, tmux, session, ended)
           WITH RECURSIVE ids (id) AS (SELECT 10 UNION ALL SELECT id + 1 FROM ids WHERE id < 15)
           SELECT id, 1, 'implement', 't', 's', '2026-12-01T00:00:00Z' FROM ids;
         INSERT INTO results (run, task, step, outcome, summary, commit_sha, created) VALUES
           (10, 1, 'plan', 'green', 'Plan', '{C1}', '2026-12-01T10:00:00Z'),
           (11, 1, 'implement', 'passed', 'Work', '{C2}', '2026-12-01T11:00:00Z');
         INSERT INTO trace (id, type, time, event) VALUES
           ('e10', 'factory.step.ended', '2026-12-01T10:00:00Z',
             '{{\"data\":{{\"task\":\"1\",\"run\":\"10\",\"workflow\":\"build\",\"step\":\"plan\",\"outcome\":\"green\",\"grade\":\"green\"}}}}'),
           ('e11', 'factory.step.ended', '2026-12-01T11:00:00Z',
             '{{\"data\":{{\"task\":\"1\",\"run\":\"11\",\"workflow\":\"build\",\"step\":\"implement\",\"outcome\":\"passed\"}}}}');",
        pull = crate::route::pull_request(REPO, 7),
    ))
    .unwrap();
    db
}

/// A comment's event from an `OWNER` on #7, at 12:00.
fn comment(url: &str, extra: Value) -> Value {
    let mut data = json!({
        "repo": REPO, "pull_request": 7, "head_branch": "priory/a", "url": url,
        "author": "person", "actor": "person", "association": "OWNER", "agent": false,
        "own": false, "body": "This drops the error.", "time": "2026-12-01T12:00:00Z",
    });
    data.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    data
}

/// Each `commented-wrong` record: its evidence, judged step and how it was judged.
fn verdicts(db: &Connection) -> Vec<(String, String, String, String)> {
    db.prepare(
        "SELECT json_extract(labeled.event, '$.data.evidence'),
           coalesce(json_extract(ended.event, '$.data.step'), '-'),
           json_extract(labeled.event, '$.data.judged_by'),
           json_extract(labeled.event, '$.data.reason')
         FROM trace AS labeled LEFT JOIN trace AS ended
           ON ended.id = json_extract(labeled.event, '$.data.step_event')
         WHERE labeled.type = 'factory.step.labeled'
         AND json_extract(labeled.event, '$.data.label') = 'commented-wrong' ORDER BY labeled.seq",
    )
    .unwrap()
    .query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn review(db: &mut Connection, factory: &Factory, data: Value) {
    let tx = db.transaction().unwrap();
    let message = Message::new(priory_intake::intake::REVIEWED, data);
    crate::grades::label(&tx, &trace(factory), &message).unwrap();
    tx.commit().unwrap();
}

#[test]
fn a_review_that_requests_changes_judges_the_step_whose_result_named_its_commit() {
    let factory = on("requested");
    let mut db = task();
    let url = "https://github.com/owner/repo/pull/7#pullrequestreview-1";

    review(
        &mut db,
        &factory,
        comment(url, json!({ "state": "changes_requested", "commit": C1 })),
    );
    review(
        &mut db,
        &factory,
        comment(url, json!({ "state": "changes_requested", "commit": C1 })),
    );

    let reason = "This drops the error.".to_owned();
    assert_eq!(
        verdicts(&db),
        [(
            url.to_owned(),
            "plan".to_owned(),
            "commit".to_owned(),
            reason
        )]
    );
}

#[test]
fn a_comment_counts_only_from_a_writer_who_is_no_bot_and_no_agent() {
    let factory = on("authors");
    let mut db = task();
    let url = "https://github.com/owner/repo/pull/7#pullrequestreview-2";
    for extra in [
        json!({ "association": "NONE" }),
        json!({ "association": "CONTRIBUTOR" }),
        json!({ "actor": "ci[bot]", "author": "ci[bot]" }),
        json!({ "bot": true }),
        json!({ "agent": true }),
    ] {
        let mut data = comment(url, json!({ "state": "changes_requested", "commit": C1 }));
        data.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        review(&mut db, &factory, data);
    }
    review(
        &mut db,
        &factory,
        comment(url, json!({ "state": "approved", "commit": C1 })),
    );

    assert_eq!(verdicts(&db), []);
}

#[test]
fn without_the_key_no_comment_judges_a_step() {
    let factory = factory("off", "name = \"demo\"\n");
    let mut db = task();
    let url = "https://github.com/owner/repo/pull/7#pullrequestreview-3";

    review(
        &mut db,
        &factory,
        comment(url, json!({ "state": "changes_requested", "commit": C1 })),
    );
    sort(&mut db, &factory, 12, url, "trivial", json!({}));

    assert_eq!(verdicts(&db), []);
    let changes: i64 = db
        .query_row(
            "SELECT count(*) FROM trace WHERE type = 'factory.step.labeled'
             AND json_extract(event, '$.data.label') = 'changes-requested'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(changes, 1);
}

/// Stores the comment `url` on the inbox of task 1 and its class from `run`, whose result at 13:00
/// plus 10 minutes a run after 12 names `extra`'s `result` commit, then settles `run`.
fn sort(db: &mut Connection, factory: &Factory, run: i64, url: &str, class: &str, extra: Value) {
    let commit = extra
        .get("result")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut event = comment(url, json!({ "head_sha": C1 }));
    event
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let created = format!("2026-12-01T13:{:02}:00Z", (run - 12) * 10);
    let tx = db.transaction().unwrap();
    tx.execute(
        "INSERT INTO inbox (id, type, time, data, links, outcome, task)
         VALUES (?1, 'github.pull_request_review_comment', '2026-12-01T12:00:00Z', ?2, '[]', 'routed', 1)",
        params![url, event.to_string()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO results (run, task, step, outcome, summary, commit_sha, created)
         VALUES (?1, 1, 'implement', 'passed', 'Fixed', ?2, ?3)",
        params![run, commit, created],
    )
    .unwrap();
    crate::triage::store(&tx, 1, run, &[(url.to_owned(), class.to_owned())]).unwrap();
    settled(&tx, &trace(factory), 1, run).unwrap();
    tx.commit().unwrap();
}

#[test]
fn an_item_sorted_trivial_judges_the_step_that_wrote_the_commented_head() {
    let factory = on("trivial");
    let mut db = task();
    let url = "https://github.com/owner/repo/pull/7#discussion_r1";

    sort(&mut db, &factory, 12, url, "trivial", json!({}));

    let reason = "This drops the error.".to_owned();
    assert_eq!(
        verdicts(&db),
        [(
            url.to_owned(),
            "plan".to_owned(),
            "commit".to_owned(),
            reason
        )]
    );
}

#[test]
fn a_comment_on_a_commit_no_result_named_judges_the_last_step_that_named_one_before_it() {
    let factory = on("earlier");
    let mut db = task();
    let url = "https://github.com/owner/repo/pull/7#discussion_r2";
    let unnamed = "3333333333333333333333333333333333333333";

    sort(
        &mut db,
        &factory,
        12,
        url,
        "trivial",
        json!({ "head_sha": unnamed }),
    );

    let judged: Vec<_> = verdicts(&db)
        .into_iter()
        .map(|row| (row.1, row.2))
        .collect();
    assert_eq!(
        judged,
        [("implement".to_owned(), "earlier-commit".to_owned())]
    );
}

#[test]
fn an_item_sorted_nothing_to_do_is_discussion() {
    let factory = on("nothing");
    let mut db = task();

    let url = "https://github.com/owner/repo/pull/7#discussion_r3";
    sort(&mut db, &factory, 12, url, "nothing-to-do", json!({}));

    assert_eq!(verdicts(&db), []);
}

fn ask(db: &Connection, url: &str, answered: Option<&str>) {
    db.execute(
        "INSERT INTO asks (task, kind, question, options, answer, answered)
         VALUES (1, 'agent', ?1, '[]', 'Change it', ?2)",
        params![format!("Should {url} change the error path?"), answered],
    )
    .unwrap();
}

#[test]
fn a_persons_call_is_a_verdict_when_the_first_result_after_its_answer_changed_the_work() {
    let factory = on("persons");
    let mut db = task();
    let kept = "https://github.com/owner/repo/pull/7#discussion_r4";
    let unanswered = "https://github.com/owner/repo/pull/7#discussion_r5";
    let changed = "https://github.com/owner/repo/pull/7#discussion_r6";
    let own = "https://github.com/owner/repo/pull/7#discussion_r7";
    ask(&db, kept, Some("2026-12-01T12:30:00Z"));
    ask(&db, unanswered, None);
    ask(&db, changed, Some("2026-12-01T13:15:00Z"));

    sort(
        &mut db,
        &factory,
        12,
        kept,
        "persons-call",
        json!({ "result": C1 }),
    );
    sort(
        &mut db,
        &factory,
        13,
        unanswered,
        "persons-call",
        json!({ "result": C2 }),
    );
    sort(
        &mut db,
        &factory,
        14,
        changed,
        "persons-call",
        json!({ "result": C2 }),
    );
    let before_own = verdicts(&db).len();
    let at = json!({ "result": "4444444444444444444444444444444444444444", "own": true,
        "time": "2026-12-01T13:25:00Z" });
    sort(&mut db, &factory, 15, own, "persons-call", at);

    let judged: Vec<_> = verdicts(&db).into_iter().map(|row| row.0).collect();
    assert_eq!(before_own, 1);
    assert_eq!(judged, [changed.to_owned(), own.to_owned()]);
}

#[test]
fn a_cleared_verdict_leaves_the_patterns_and_three_comments_make_one_pattern() {
    let factory = on("patterns");
    let mut db = task();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source) VALUES
           (2, 'cli:b', 'build', 'implement', 'done', 'cli', 'b'),
           (3, 'cli:c', 'build', 'implement', 'done', 'cli', 'c');",
    )
    .unwrap();
    let tx = db.transaction().unwrap();
    for task in 1..=3 {
        let data = comment(
            &format!("https://github.com/owner/repo/pull/{task}#r"),
            json!({}),
        );
        verdict(&tx, &trace(&factory), task, &data).unwrap();
    }
    tx.commit().unwrap();
    crate::label::clear(
        &mut db,
        &factory,
        3,
        COMMENTED_WRONG,
        priory_runtime::clock::wall(),
    )
    .unwrap();

    let now = priory_runtime::clock::wall().to_string();
    crate::patterns::find(&mut db, &trace(&factory), "2026-01-01T00:00:00Z", &now).unwrap();

    let patterns = crate::patterns::patterns(&db).unwrap();
    assert_eq!(patterns.len(), 1);
    assert_eq!(patterns[0].text, "commented wrong by a person");
    assert_eq!(patterns[0].tasks, [1, 2]);
    assert!(
        crate::label::clear(
            &mut db,
            &factory,
            3,
            COMMENTED_WRONG,
            priory_runtime::clock::wall()
        )
        .is_err()
    );
}
