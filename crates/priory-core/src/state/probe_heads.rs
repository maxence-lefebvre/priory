//! A head that waits for room and, in one pass, for the queue's own probe too.

use super::*;
use std::fs;

const GB: u64 = 1 << 30;

const WORKFLOW: &str = r#"
start = "work"

[[steps]]
id = "work"
decides = "model"
agent = "AGENT"
prompt = "Work."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

/// A factory whose `implement` workflow runs an implementer that declares 20 GB, and whose
/// `review` workflow runs a reviewer that declares the default 4 GB.
fn factory() -> Factory {
    let dir = std::env::temp_dir().join(format!("priory-probe-heads-{}", std::process::id()));
    let files = [
        ("factory.toml", "name = \"demo\"\n".to_owned()),
        (
            "agents/implementer/agent.md",
            "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\nmemory = \"20GB\"\n+++\nWork.\n"
                .to_owned(),
        ),
        (
            "agents/reviewer/agent.md",
            "+++\ndescription = \"Reviews.\"\nharness = \"claude-code\"\n+++\nReview.\n".to_owned(),
        ),
        (
            "workflows/implement.toml",
            WORKFLOW.replace("AGENT", "implementer"),
        ),
        ("workflows/review.toml", WORKFLOW.replace("AGENT", "reviewer")),
    ];
    for (path, text) in files {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let factory = priory_factory::factory::load(&dir).0;
    fs::remove_dir_all(&dir).unwrap();
    factory
}

/// Task 1 implements and waits for room. Tasks 2 and 3 review and run: they took the head's two
/// passes. Task 4 reviews and is queued.
fn queue() -> Connection {
    let db = memory();
    for (workflow, state) in [
        ("implement", "queued"),
        ("review", "running"),
        ("review", "running"),
        ("review", "queued"),
    ] {
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source, entered)
             VALUES ('cli:' || (SELECT count(*) + 1 FROM tasks), ?1, 'work', ?2, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            params![workflow, state],
        )
        .unwrap();
    }
    db.execute_batch("INSERT INTO queue_passes (head, task) VALUES (1, 2), (1, 3);")
        .unwrap();
    db
}

/// A room with `free` GB of memory available out of 64, and room for any disk and load.
fn room(free: u64) -> Result<Room, String> {
    Ok(Room {
        memory_free: free * GB,
        memory_total: 64 * GB,
        disk_free: 100 * GB,
        disk_total: 200 * GB,
        load: 0.0,
        cpus: 8,
    })
}

/// One pass over the queue in `room`, in which the queue's own probe holds task 1 alone.
fn pass(db: &Connection, room: &Result<Room, String>) -> Option<i64> {
    let factory = factory();
    let share = Share {
        memory: 0.9,
        cpu: 0.9,
    };
    let probe = |admission: &Admission| {
        (admission.task == 1).then(|| "waits to fetch owner/repo: the sweep fetches it".to_owned())
    };
    admissible(
        db,
        &factory,
        None,
        &share,
        || room,
        &|_| false,
        &probe,
        &|| None,
    )
    .unwrap()
    .admission
    .map(|admission| admission.task)
}

fn reason(db: &Connection, task: i64) -> String {
    db.query_row("SELECT reason FROM tasks WHERE id = ?1", [task], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn a_head_that_waits_for_room_and_a_probe_still_holds_the_task_behind_it_that_has_no_pass_left() {
    let db = queue();
    // 12 GB free keeps 6.4: room for a reviewer's 4 GB, not for the implementer's 20.
    let room = room(12);

    let started = pass(&db, &room);

    assert_eq!(started, None);
    assert_eq!(
        reason(&db, 1),
        "waits to fetch owner/repo: the sweep fetches it"
    );
    assert_eq!(reason(&db, 4), "waits behind task 1, which waits for room");
}

#[test]
fn a_task_that_waits_only_for_a_probe_and_fits_holds_no_one() {
    let db = queue();
    // 40 GB free keeps 6.4: room for the implementer's 20 GB.
    let room = room(40);

    let started = pass(&db, &room);

    assert_eq!(started, Some(4));
    assert_eq!(
        reason(&db, 1),
        "waits to fetch owner/repo: the sweep fetches it"
    );
}
