use super::*;

fn text(bytes: usize) -> String {
    "x".repeat(bytes)
}

fn size(value: &Value) -> usize {
    serde_json::to_vec(value).unwrap().len()
}

#[test]
fn a_brief_keeps_20_kb_of_its_request_and_description() {
    let task = json!({ "brief": {
        "request": text(10 * 1024),
        "description": text(30 * 1024),
        "title": text(10 * 1024),
    }});
    let brief = &story(&task)["brief"];
    assert_eq!(
        brief["request"],
        text(10 * 1024),
        "a 10 KB request is whole"
    );
    assert_eq!(
        brief["description"],
        format!("{}{CUT}", text(BRIEF)),
        "a 30 KB description is cut at 20 KB"
    );
    assert_eq!(
        brief["title"],
        format!("{}{CUT}", text(TEXT)),
        "any other text at 4 KB"
    );
}

#[test]
fn a_result_text_is_cut_at_4_kb_and_an_asks_revisions_keep_the_newest_40() {
    let revisions: Vec<Value> = (0..100).map(|n| json!({ "revision": n })).collect();
    let task = json!({
        "results": [{ "run": 1, "summary": text(10 * 1024) }],
        "asks": [{ "id": 1, "revisions": revisions }],
    });
    let story = story(&task);
    assert_eq!(
        story["results"][0]["summary"],
        format!("{}{CUT}", text(TEXT))
    );
    let kept = story["asks"][0]["revisions"].as_array().unwrap();
    assert_eq!(kept.len(), NEWEST);
    assert_eq!(kept[0]["revision"], 60, "the oldest go");
    assert!(
        story.get("dropped").is_none(),
        "a nested list's cut is not a drop"
    );
}

#[test]
fn every_attachment_keeps_only_its_kind_and_caption() {
    let result = json!({ "run": 1, "attachments": [{
        "id": 7, "run": 1, "kind": "image", "caption": "The Tasks table",
        "commit_sha": "abc", "bytes": 10, "sha256": "def", "created": "2026-12-17T00:00:00Z",
    }]});
    let task = json!({
        "brief": { "result": result },
        "plan": result,
        "results": [result],
    });
    let story = story(&task);
    let named = json!([{ "kind": "image", "caption": "The Tasks table" }]);
    assert_eq!(story["results"][0]["attachments"], named);
    assert_eq!(story["brief"]["result"]["attachments"], named);
    assert_eq!(story["plan"]["attachments"], named);
    let text = story.to_string();
    assert!(
        !text.contains("\"id\"") && !text.contains("\"sha256\""),
        "{text}"
    );
}

#[test]
fn a_large_brief_and_plan_still_fit_in_64_kb() {
    let data: Map<String, Value> = (0..20)
        .map(|n| (format!("field{n}"), json!(text(4 * 1024))))
        .collect();
    let plan = json!({ "step": "plan", "run": 2, "summary": "The plan", "data": data });
    let task = json!({
        "key": "linear:ENG-1",
        "brief": {
            "request": text(30 * 1024),
            "description": text(30 * 1024),
            "result": { "step": "brief", "run": 1, "summary": "The brief", "data": data },
        },
        "plan": plan,
        "results": [plan],
    });
    let story = story(&task);
    assert!(size(&story) <= POST, "{} bytes", size(&story));
    assert!(story["plan"].get("data").is_none(), "the plan's data goes");
    assert_eq!(story["plan"]["summary"], "The plan", "its texts stay");
    assert_eq!(story["dropped"]["plan"], json!(["data"]));
    assert_eq!(story["dropped"]["brief.result"], json!(["data"]));
    assert_eq!(story["dropped"]["results"], 1);
    assert_eq!(
        story["brief"]["description"],
        format!("{}{CUT}", text(BRIEF)),
        "the brief keeps its description"
    );
}

#[test]
fn a_plan_too_long_without_its_data_cuts_its_texts() {
    let mut plan: Map<String, Value> = (0..30)
        .map(|n| (format!("part{n}"), json!(text(4 * 1024))))
        .collect();
    plan.insert("data".to_owned(), json!({ "files": ["a.rs"] }));
    let story = story(&json!({ "plan": plan }));
    assert!(size(&story) <= POST, "{} bytes", size(&story));
    assert_eq!(story["plan"]["part0"], format!("{}{CUT}", text(SHORT)));
    assert_eq!(story["dropped"]["plan"], json!(["data", "texts"]));
}

#[test]
fn a_plan_that_fits_keeps_its_data() {
    let task = json!({ "plan": { "step": "plan", "data": { "files": ["a.rs"] } } });
    let story = story(&task);
    assert_eq!(story["plan"]["data"], json!({ "files": ["a.rs"] }));
    assert!(story.get("dropped").is_none());
}

#[test]
fn an_oversized_task_drops_its_oldest_results_first_and_says_so() {
    let items = |name: &str| -> Value {
        (0..60)
            .map(|n| json!({ "id": n, name: text(1024) }))
            .collect()
    };
    let task = json!({
        "key": "linear:ENG-1",
        "results": items("summary"),
        "asks": items("question"),
        "steps": items("step"),
    });
    let story = story(&task);
    assert!(size(&story) <= POST, "{} bytes", size(&story));
    let results = story["results"].as_array().unwrap();
    assert!(results.is_empty(), "results drop before asks");
    let asks = story["asks"].as_array().unwrap();
    assert!(
        !asks.is_empty() && asks.len() < NEWEST,
        "then the oldest asks"
    );
    assert_eq!(asks.last().unwrap()["id"], 59, "the newest ask stays");
    assert_eq!(
        story["steps"].as_array().unwrap().len(),
        NEWEST,
        "steps last"
    );
    assert_eq!(story["dropped"]["results"], 60);
    assert_eq!(story["dropped"]["asks"], json!(60 - asks.len()));
    assert_eq!(story["dropped"]["steps"], 20, "the 20 over 40 count too");
}

#[test]
fn a_small_task_drops_nothing() {
    let task = json!({ "key": "linear:ENG-1", "results": [{ "run": 1 }] });
    let story = story(&task);
    assert!(story.get("dropped").is_none());
    assert_eq!(story["results"], json!([{ "run": 1 }]));
}

#[test]
fn cut_stops_at_a_character_and_marks_the_cut() {
    let mut value = json!(["é".repeat(10)]);
    cut(&mut value, 5);
    assert_eq!(value, json!([format!("éé{CUT}")]));
    let mut short = json!({ "a": "short" });
    cut(&mut short, 5);
    assert_eq!(short, json!({ "a": "short" }));
}

#[test]
fn the_changed_tasks_look_up_each_issue_by_the_issue_index() {
    let db = crate::state::memory();

    let plan = crate::state::query_plan(&db, &changed());

    assert!(
        plan.contains("INDEX inbox_by_issue (<expr>=?)"),
        "without it each claim reads the whole inbox:\n{plan}"
    );
}

#[test]
fn the_changed_tasks_find_each_keys_newest_task_and_its_results_by_index() {
    let db = crate::state::memory();

    let plan = crate::state::query_plan(&db, &changed());

    assert!(
        plan.contains("INDEX tasks_by_key (key=?)"),
        "without it each claim reads every task:\n{plan}"
    );
    assert!(
        plan.contains("INDEX results_by_task (task=?)"),
        "without it each claim reads every result:\n{plan}"
    );
    assert!(!plan.contains("SCAN results"), "{plan}");
}

#[test]
fn a_posted_tasks_events_are_looked_up_without_reading_the_whole_inbox() {
    let db = crate::state::memory();

    let plan = crate::state::query_plan(&db, crate::listing::TASK_INBOX);

    assert!(plan.contains("INDEX inbox_by_task (task=?)"), "{plan}");
    assert!(!plan.contains("SCAN inbox"), "{plan}");
}

/// A runner's state about the size that slowed 1.3.75: 200,000 inbox rows, 1 in 100 a Linear
/// issue event, and 1,000 claims of this runner, 1 in 10 a Linear task, 1 in 20 still running.
fn large() -> Connection {
    let db = crate::state::memory();
    db.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           SELECT i, CASE WHEN i % 10 = 0 THEN 'linear:ENG-' || i ELSE 'cli:task-' || i END,
             'build', 'code', CASE WHEN i % 20 = 0 THEN 'running' ELSE 'done' END, 'cli', 'e' || i
           FROM n;
         INSERT INTO claims (key, runner, request) SELECT key, 'desktop', '{}' FROM tasks;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200000)
         INSERT INTO inbox (id, type, subject, time, data, links, outcome)
           SELECT 'e' || i,
             CASE WHEN i % 100 = 0 THEN 'linear.issue.state_changed'
               ELSE 'github.check_run.completed' END,
             'owner/repo', '2026-12-01T00:00:00Z',
             CASE WHEN i % 100 = 0 THEN json_object('issue', 'ENG-' || (i / 100 % 1000), 'to', 'Done')
               ELSE json_object('repo', 'owner/repo', 'head_sha', 'sha' || i) END,
             '[]', 'noted'
           FROM n;",
    )
    .unwrap();
    db
}

#[test]
fn a_tick_over_200000_inbox_rows_and_1000_claims_takes_under_15_seconds() {
    let mut db = large();
    let now = "2026-12-17T08:00:00Z".parse().unwrap();

    let started = priory_runtime::clock::stopwatch();
    crate::runners::tick(&mut db, "desktop", &Default::default(), now, &mut None).unwrap();
    let took = started.elapsed();

    let posted: i64 = db
        .query_row("SELECT count(*) FROM task_posts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        posted, CHUNK,
        "the tick posted its first chunk of running tasks"
    );
    assert!(took.as_secs() < 15, "a tick took {took:?}");
}

#[test]
fn a_tick_says_a_tasks_hold_before_it_posts_the_page_that_reflects_it() {
    let mut db = crate::state::memory();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'cli:a', 'approve', 'approve', 'asleep', 'cli', 'e1');
         INSERT INTO claims (key, runner, request, published) VALUES ('cli:a', 'desktop', '{}', 'waiting');",
    )
    .unwrap();
    let now = "2026-12-17T08:00:00Z".parse().unwrap();

    crate::runners::tick(&mut db, "desktop", &Default::default(), now, &mut Some(0)).unwrap();

    let sent: Vec<String> = db
        .prepare("SELECT json_extract(message, '$.type') FROM sends ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let held = sent.iter().position(|kind| kind == "priory.task.held");
    let posted = sent.iter().position(|kind| kind == "priory.task.posted");
    assert!(
        held.is_some() && posted.is_some() && held < posted,
        "a reader of the post would see the old hold: {sent:?}"
    );
}

#[test]
fn a_post_over_64_kb_drops_whole_links_with_their_results_and_counts_them() {
    let url = format!("https://example.com/{}", text(2000));
    let link = json!({ "title": "Review", "url": url, "kind": "page" });
    let results: Vec<Value> = (1..=12)
        .map(|run| json!({ "run": run, "summary": text(3 * 1024), "links": vec![link.clone(); 2] }))
        .collect();
    let story = story(&json!({ "results": results }));
    assert!(size(&story) <= POST);
    let kept = story["results"].as_array().unwrap();
    let gone = 12 - kept.len() as u64;
    assert!(gone > 0, "the post is over 64 KB");
    assert_eq!(story["dropped"]["results"], gone);
    assert_eq!(story["dropped"]["links"], gone * 2);
    for result in kept {
        assert_eq!(result["links"], json!([link, link]), "a kept link is whole");
    }
}

/// A runner's state: `tasks` tasks, the first 40 active and owning 30 open pull requests and 200
/// closed ones, `claims` of them claimed by runner `desktop`, `old` check runs in the inbox and
/// `results` results among the tasks.
struct Shape {
    tasks: i64,
    claims: i64,
    old: i64,
    results: i64,
}

/// What `minutes` of check runs, 33 a minute on the 30 open pull requests, cost the passes of
/// runner `desktop`: its tick and the intake's watch list.
struct Played {
    posts: i64,
    bytes: i64,
    passes: std::time::Duration,
    worst: std::time::Duration,
    /// A pass after the last minute, with no new check run.
    quiet: std::time::Duration,
    /// The rows SQLite stepped through in full scans in that pass.
    quiet_scans: i64,
    /// The posts of the last busy pass.
    last: Vec<Value>,
}

fn play(shape: Shape, minutes: i64) -> Played {
    let Shape {
        tasks,
        claims,
        old,
        results,
    } = shape;
    let mut db = crate::state::memory();
    db.execute_batch(&format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {tasks})
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           SELECT i, 'cli:task-' || i, 'build', 'code',
             CASE WHEN i <= 40 THEN 'asleep' ELSE 'done' END, 'cli', 'e' || i FROM n;
         INSERT INTO claims (key, runner, request)
           SELECT key, 'desktop', '{{}}' FROM tasks WHERE id <= {claims};
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 30)
         INSERT INTO pull_requests (task, resource, branch, base)
           SELECT i, 'github:owner/repo#' || i, 'priory/' || i, 'main' FROM n;
         INSERT INTO owns (task, resource) SELECT task, resource FROM pull_requests;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
         INSERT INTO closed_subscriptions (task, resource, created)
           SELECT i % 40 + 1, 'github:owner/repo#' || (100 + i), '2026-12-01T00:00:00Z' FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200)
         INSERT INTO inbox (id, type, subject, time, data, links, outcome)
           SELECT 'closed' || i, 'github.pull_request.closed', 'owner/repo#' || (100 + i),
             '2026-12-01T00:00:00Z',
             json_object('repo', 'owner/repo', 'pull_request', 100 + i, 'merged', true),
             '[]', 'noted'
           FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {old})
         INSERT INTO inbox (id, type, subject, time, data, links, outcome, task)
           SELECT 'old' || i, 'github.check_run.completed', 'owner/repo#' || (i % 30 + 1),
             '2026-12-01T00:00:00Z',
             json_object('repo', 'owner/repo', 'pull_request', i % 30 + 1, 'head_sha', 'old' || i),
             '[]', 'kept', i % 30 + 1
           FROM n;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {results})
         INSERT INTO runs (id, task, step, tmux, session, ended)
           SELECT i, i % {tasks} + 1, 'code', 't', 's', '2026-12-01T00:00:00Z' FROM n;
         INSERT INTO results (run, task, step, outcome, summary)
           SELECT id, task, 'code', 'passed', 'ok' FROM runs;
         INSERT INTO summaries (task, answered, status)
           SELECT id, '2026-12-01T00:00:00Z', 'exit 0' FROM tasks;"
    ))
    .unwrap();
    let factory = Default::default();
    let trace = crate::trace::Trace {
        factory: &factory,
        revision: None,
        machine: None,
        runner: Some("desktop".to_owned()),
        usage: |_, _| None,
    };
    let now: Timestamp = "2026-12-17T08:00:00Z".parse().unwrap();
    let mut deciding = crate::decision::intake::Deciding::default();
    // The parts of the daemon's pass that run with no tmux, git or network.
    let mut pass = |db: &mut rusqlite::Connection, minute: i64| {
        let at = now
            .checked_add(jiff::SignedDuration::from_mins(minute))
            .unwrap();
        let started = priory_runtime::clock::stopwatch();
        crate::runners::tick(db, "desktop", &factory, at, &mut Some(0)).unwrap();
        crate::state::watched(db).unwrap();
        crate::summary::due(db, crate::summary::CALLS).unwrap();
        crate::repeat::tick(db, std::time::Duration::from_secs(600), at).unwrap();
        crate::decision::intake::tick(db, &trace, &mut deciding).unwrap();
        started.elapsed()
    };
    crate::runners::tick(&mut db, "desktop", &factory, now, &mut None).unwrap();
    let mut played = Played {
        posts: 0,
        bytes: 0,
        passes: Default::default(),
        worst: Default::default(),
        quiet: Default::default(),
        quiet_scans: 0,
        last: Vec::new(),
    };
    for minute in 0..minutes {
        db.execute("DELETE FROM sends", []).unwrap();
        for n in minute * 33..(minute + 1) * 33 {
            let number = n % 30 + 1;
            let check = Message::new(
                "github.check_run.completed",
                json!({ "repo": "owner/repo", "pull_request": number, "head_sha": "head",
                  "head_branch": format!("priory/{number}"), "base_branch": "main",
                  "name": format!("check {n}"), "conclusion": "success", "github_id": n,
                  "pending": 3, "failing": 0 }),
            )
            .subject(format!("owner/repo#{number}"));
            crate::state::handle(&mut db, &check, &trace, None).unwrap();
        }
        let took = pass(&mut db, minute);
        played.passes += took;
        played.worst = played.worst.max(took);
        played.last = db
            .prepare("SELECT message FROM sends WHERE json_extract(message, '$.type') = ?1")
            .unwrap()
            .query_map([TASK_POSTED], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|text| serde_json::from_str(&text.unwrap()).unwrap())
            .collect();
        played.posts += played.last.len() as i64;
        played.bytes += db
            .query_row(
                "SELECT coalesce(sum(length(message)), 0) FROM sends",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap();
    }
    // Twice, so the second pass has posted every page the check runs changed.
    pass(&mut db, minutes);
    (played.quiet, played.quiet_scans) = crate::state::full_scans(&mut db, |db| pass(db, minutes));
    played
}

#[test]
fn ten_minutes_of_check_runs_repost_each_page_they_change_with_its_newest_check() {
    let played = play(
        Shape {
            tasks: 1_000,
            claims: 1_000,
            old: 10_000,
            results: 1_000,
        },
        10,
    );

    assert_eq!(played.posts, 200, "the first 20 changed pages, each tick");
    let first = played
        .last
        .iter()
        .find(|post| post["data"]["key"] == "cli:task-1")
        .expect("task 1's page changed in the last minute");
    let pull = &first["data"]["task"]["pull_request"];
    assert_eq!(pull["head_sha"], "head");
    let checks = pull["checks"].as_array().unwrap();
    assert!(
        checks
            .iter()
            .any(|check| check["name"] == "check 300" && check["conclusion"] == "success"),
        "the last minute's check run on pull request 1 is on its page: {pull}"
    );
}

/// The reproduction of a busy factory's slow passes. Run it with
/// `cargo test --release -p priory-core --lib an_hour_of -- --ignored --nocapture`.
#[test]
#[ignore = "a benchmark that takes minutes: run it with --release --ignored --nocapture"]
fn an_hour_of_check_runs_on_7500_tasks_860_claims_and_300000_inbox_rows() {
    let played = play(
        Shape {
            tasks: 7_500,
            claims: 860,
            old: 300_000,
            results: 20_000,
        },
        60,
    );

    eprintln!(
        "a quiet pass {:?}, {} full scan steps; an hour: {} task posts, {} KB sent, passes {:?} in \
         all, {:?} at worst, {:.1}% of a CPU",
        played.quiet,
        played.quiet_scans,
        played.posts,
        played.bytes / 1024,
        played.passes,
        played.worst,
        played.passes.as_secs_f64() / 36.0
    );
    assert_eq!(played.posts, 1_200, "the first 20 changed pages, each pass");
}

/// The workflows of a factory whose `ship` has a Build, a Review and a Land step, with `approve`
/// also given `extra`.
fn ship(
    extra: &str,
) -> std::collections::BTreeMap<
    String,
    priory_factory::factory::Loaded<priory_factory::factory::Workflow>,
> {
    let thread = format!("{:?}", std::thread::current().id()).replace(['(', ')'], "");
    let dir = std::env::temp_dir().join(format!("priory-stage-{}-{thread}", std::process::id()));
    let workflow = format!(
        "start = \"build\"\n\n[[steps]]\nid = \"build\"\ndecides = \"model\"\nagent = \"a\"\n\
         prompt = \"Build.\"\neffect = \"reversible\"\nnext = {{ passed = \"approve\" }}\n\n\
         [[steps]]\nid = \"approve\"\ndecides = \"human\"\neffect = \"none\"\n{extra}\
         options = [\"open\"]\napproves = [\"open\"]\nnext = {{ open = \"open\" }}\n\n\
         [[steps]]\nid = \"open\"\ndecides = \"code\"\naction = \"open-pr\"\n\
         effect = \"irreversible\"\nnext = {{ opened = \"done\" }}\n"
    );
    for (path, text) in [
        ("factory.toml", "name = \"demo\"\n"),
        (
            "agents/a/agent.md",
            "+++\ndescription = \"Builds.\"\nharness = \"claude-code\"\n+++\n",
        ),
        ("workflows/ship.toml", workflow.as_str()),
    ] {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let (factory, problems) = priory_factory::factory::load(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    factory.workflows
}

/// The posts sent so far, each as its key and the stage its task carries.
fn posts(db: &Connection) -> Vec<(String, Value)> {
    db.prepare(
        "SELECT json_extract(message, '$.data.key'), json_extract(message, '$.data.task')
         FROM sends WHERE json_extract(message, '$.type') = 'priory.task.posted' ORDER BY id",
    )
    .unwrap()
    .query_map([], |row| {
        let task: Value = serde_json::from_str(&row.get::<_, String>(1)?).unwrap();
        Ok((row.get(0)?, task["stage"].clone()))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// Ticks until a tick posts nothing, and returns what the ticks posted.
fn settle(db: &mut Connection) -> Vec<(String, Value)> {
    let before = posts(db).len();
    let now = "2026-12-17T08:00:00Z".parse().unwrap();
    loop {
        let sent = posts(db).len();
        crate::runners::tick(db, "desktop", &Default::default(), now, &mut None).unwrap();
        if posts(db).len() == sent {
            return posts(db).split_off(before);
        }
    }
}

#[test]
fn a_post_names_the_stage_of_the_step_each_task_runs_or_waits_at() {
    let mut db = crate::state::memory();
    crate::state::step_stages(&mut db, &ship("")).unwrap();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source) VALUES
           (1, 'cli:a', 'ship', 'build', 'running', 'cli', 'e1'),
           (2, 'cli:b', 'ship', 'approve', 'asleep', 'cli', 'e2'),
           (3, 'cli:c', 'ship', 'open', 'queued', 'cli', 'e3'),
           (4, 'cli:d', 'gone', 'build', 'running', 'cli', 'e4');
         INSERT INTO claims (key, runner, request) SELECT key, 'desktop', '{}' FROM tasks;",
    )
    .unwrap();

    assert_eq!(
        settle(&mut db),
        [
            ("cli:a".to_owned(), json!("build")),
            ("cli:b".to_owned(), json!("review")),
            ("cli:c".to_owned(), json!("land")),
            ("cli:d".to_owned(), Value::Null),
        ]
    );
}

#[test]
fn an_upgrade_posts_each_active_task_once_and_a_changed_key_its_steps_tasks_only() {
    let mut db = crate::state::memory();
    db.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 53)
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           SELECT i, 'cli:task-' || i, 'ship', CASE WHEN i % 2 = 0 THEN 'approve' ELSE 'build' END,
             CASE WHEN i % 2 = 0 THEN 'asleep' ELSE 'running' END, 'cli', 'e' || i FROM n;
         INSERT INTO claims (key, runner, request) SELECT key, 'desktop', '{}' FROM tasks;",
    )
    .unwrap();
    // Before the upgrade: every task posted with no stage, then three of them ended.
    assert_eq!(settle(&mut db).len(), 53);
    db.execute(
        "UPDATE tasks SET state = 'done', step = 'done' WHERE id > 50",
        [],
    )
    .unwrap();
    assert_eq!(settle(&mut db).len(), 3);

    crate::state::step_stages(&mut db, &ship("")).unwrap();
    let upgraded = settle(&mut db);

    assert_eq!(
        upgraded.len(),
        50,
        "each active task once, in chunks of {CHUNK}"
    );
    assert!(
        upgraded
            .iter()
            .all(|(_, stage)| stage == "build" || stage == "review")
    );

    crate::state::step_stages(&mut db, &ship("stage = \"plan\"\n")).unwrap();
    let changed = settle(&mut db);

    assert_eq!(changed.len(), 25, "the tasks asleep at approve");
    assert!(changed.iter().all(|(_, stage)| stage == "plan"));
    crate::state::step_stages(&mut db, &ship("stage = \"plan\"\n")).unwrap();
    assert_eq!(
        settle(&mut db),
        [],
        "a reload that changes nothing posts nothing"
    );
}

#[test]
fn another_runners_task_shows_the_stage_its_post_carries_and_none_from_an_older_runner() {
    let mut db = crate::state::memory();
    crate::state::step_stages(&mut db, &ship("")).unwrap();
    db.execute_batch(
        "INSERT INTO runner (id, name) VALUES (1, 'desktop');
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'cli:mine', 'ship', 'open', 'queued', 'cli', 'e1');
         INSERT INTO inbox (id, type, time, data, links, outcome) VALUES
           ('r1', 'priory.task.requested', '2026-12-16T10:00:00Z', '{\"workflow\":\"ship\"}', '[]', 'ok');
         INSERT INTO claims (key, runner, request) VALUES
           ('cli:mine', 'desktop', 'r1'), ('cli:new', 'laptop', 'r1'), ('cli:old', 'laptop', 'r1'),
           ('cli:moved', 'laptop', 'r1');
         INSERT INTO held_states (key, runner, state, step, changed) VALUES
           ('cli:new', 'laptop', 'asleep', 'approve', '2026-12-16T10:00:00Z'),
           ('cli:old', 'laptop', 'asleep', 'approve', '2026-12-16T10:00:00Z'),
           ('cli:moved', 'laptop', 'queued', 'open', '2026-12-16T10:00:00Z');
         INSERT INTO remote_task_posts (runner, key, version, data) VALUES
           ('laptop', 'cli:new', 2, '{\"key\": \"cli:new\", \"step\": \"approve\", \"stage\": \"review\"}'),
           ('laptop', 'cli:old', 1, '{\"key\": \"cli:old\", \"step\": \"approve\"}'),
           ('laptop', 'cli:moved', 3, '{\"key\": \"cli:moved\", \"step\": \"approve\", \"stage\": \"review\"}');",
    )
    .unwrap();

    let shown = |key: &str| {
        crate::runners::remote_task(&db, "laptop", key)
            .unwrap()
            .unwrap()["stage"]
            .clone()
    };
    let listed = crate::listing::recent_tasks(&db, None).unwrap();
    let listed: Vec<(Value, Option<Value>)> = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| (task["key"].clone(), task.get("stage").cloned()))
        .collect();

    assert_eq!(shown("cli:new"), "review");
    assert_eq!(shown("cli:old"), Value::Null);
    assert_eq!(
        listed,
        [
            (json!("cli:mine"), Some(json!("land"))),
            (json!("cli:moved"), None),
            (json!("cli:new"), Some(json!("review"))),
            (json!("cli:old"), None),
        ],
        "a post of an older step names no stage for the step its hold says now"
    );
}
