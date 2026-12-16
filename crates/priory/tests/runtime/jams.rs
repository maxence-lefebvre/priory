use super::*;

const JAMMED: &str = r#"name = "demo"

[queue]
jam_after = "1s"
jam_agent = "unjammer"

[sweep]
repo = "owner/repo"
"#;

#[test]
fn a_head_held_back_by_a_grant_jams_the_queue_and_starts_one_jam_agent() {
    let mut setup = Setup::new("jammed");
    fs::write(setup.dir.join("factory/factory.toml"), JAMMED).unwrap();
    let agent = setup.dir.join("factory/agents/unjammer/agent.md");
    fs::create_dir_all(agent.parent().unwrap()).unwrap();
    fs::write(
        agent,
        "+++\ndescription = \"Unjams the queue.\"\nharness = \"claude-code\"\nmemory = \"512MB\"\n+++\nYou unjam.\n",
    )
    .unwrap();
    setup.start();
    listening(&setup);
    // 60 GB free keeps 6.4 GB: a person's 50 GB grant leaves no room for the task's 4 GB, though
    // the task would fit with no grant, so the queue is not stalled.
    setup.hold("hold-grant");
    let grant = acquire(&setup, "50", "while [ -e hold-grant ]; do sleep 0.1; done");
    setup.until("memory", |rows| rows.len() == 1 && rows[0][2] == "held");
    setup.publish(&requested(42));

    let desk = setup.until("desk", |rows| rows.iter().any(|row| row[1] == "jam"));
    let jam = desk.iter().find(|row| row[1] == "jam").unwrap();
    assert!(
        jam[5].starts_with("task 1 waits for memory, short ")
            && jam[5].contains("; held by a person holds a 50.0 GB grant since "),
        "{jam:?}"
    );
    assert_eq!(setup.stall(), None, "backpressure opens no stall");

    // The jam agent takes the highest band, so it lists first, and skips the room check.
    let tasks = setup.until("tasks", |rows| rows.len() == 2 && rows[0][4] == "running");
    assert_eq!(
        [&tasks[0][1], &tasks[0][2], &tasks[0][6], &tasks[1][4]],
        ["priory:jam", "jam", "priory/jam", "queued"]
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 1);
    setup.written("fake/typed.log");
    let prompt = setup.typed().join("\n");
    for part in [
        "priory.queue.jammed",
        r#""task":1"#,
        r#""resource":"memory""#,
        r#""holds":"grant""#,
        r#""memory":"50.0 GB""#,
    ] {
        assert!(prompt.contains(part), "{part} not in {prompt}");
    }
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(setup.rows("tasks").len(), 2, "one jam agent per jam");

    setup.release("hold-grant");
    assert!(grant.wait_with_output().unwrap().status.success());
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1] == "github:owner/repo#42" && row[4] == "running")
    });
    setup.until("desk", |rows| !rows.iter().any(|row| row[1] == "jam"));
}
