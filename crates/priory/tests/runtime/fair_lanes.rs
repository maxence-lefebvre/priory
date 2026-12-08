use super::*;

/// A factory whose queue takes turns by `fair`, with `lanes` as its `lanes.toml`.
fn fair_by(name: &str, fair: &str, lanes: &str) -> Setup {
    let setup = Setup::new(name);
    let settings = format!("name = \"demo\"\n\n[queue]\nfair = \"{fair}\"\n");
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    fs::write(setup.dir.join("factory/lanes.toml"), lanes).unwrap();
    setup
}

fn places(setup: &Setup) -> Vec<String> {
    queue(setup)
        .into_iter()
        .map(|[id, _, _, place]| format!("{id} {place}"))
        .collect()
}

#[test]
fn a_lane_of_weight_two_takes_two_turns_for_each_turn_of_another() {
    let mut setup = fair_by("fair-weight", "lane", "[lane.\"a/x\"]\nweight = 2\n");
    for (issue, lane) in [
        (42, "a/x"),
        (43, "a/x"),
        (44, "a/x"),
        (45, "a/x"),
        (46, "b/y"),
        (47, "b/y"),
    ] {
        setup.publish(&requested_lane(issue, lane));
    }
    // Room for one run, so the runs start one after another.
    setup.memory(12);
    route(&setup);
    assert_eq!(places(&setup), ["1 1", "2 2", "5 3", "3 4", "4 5", "6 6"]);
    setup.calls(&vec![result("passed"); 6]);

    setup.start();

    setup.until("tasks", |rows| with(rows, 4, "done") == 6);
    let started: Vec<_> = setup
        .rows("runs")
        .into_iter()
        .map(|row| row[1].clone())
        .collect();
    assert_eq!(started, ["1", "2", "5", "3", "4", "6"]);
}

#[test]
fn a_queue_fair_by_trigger_takes_turns_between_triggers_of_one_lane() {
    let setup = fair_by("fair-trigger", "trigger", "");
    for (issue, trigger) in [
        (42, "agent-label"),
        (43, "agent-label"),
        (44, "agent-label"),
        (45, "nightly"),
        (46, "nightly"),
    ] {
        let mut message = requested_lane(issue, "a/x");
        message.data["trigger"] = json!(trigger);
        setup.publish(&message);
    }

    route(&setup);

    assert_eq!(places(&setup), ["1 1", "4 2", "2 3", "5 4", "3 5"]);
}

#[test]
fn a_queue_fair_by_trigger_gives_the_tasks_without_a_trigger_file_one_turn() {
    let setup = fair_by("fair-trigger-cli", "trigger", "");
    for (issue, trigger) in [
        (42, "cli"),
        (43, "cli"),
        (44, "cli"),
        (45, "nightly"),
        (46, "nightly"),
    ] {
        let mut message = requested_lane(issue, "a/x");
        message.data["trigger"] = json!(trigger);
        setup.publish(&message);
    }

    route(&setup);

    // The three requests share the turns of one trigger, `cli`, beside `nightly`.
    assert_eq!(places(&setup), ["1 1", "4 2", "2 3", "5 4", "3 5"]);
}

#[test]
fn move_lane_moves_every_queued_task_of_the_lane_and_no_other() {
    let setup = Setup::new("move-lane");
    let settings = "name = \"demo\"\nbands = [\"urgent\", \"normal\"]\n";
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    for (issue, lane) in [(42, "a/x"), (43, "b/y"), (44, "a/x"), (45, "b/y")] {
        let mut message = requested_lane(issue, lane);
        message.data["band"] = json!("normal");
        setup.publish(&message);
    }
    route(&setup);

    let reply = person(&setup, "move", &["--lane", "a/x", "--band", "urgent"]);
    assert_eq!(reply, "tasks 1, 3 of lane a/x: moved\n");
    let bands: Vec<_> = queue(&setup)
        .into_iter()
        .map(|[id, _, band, _]| format!("{id} {band}"))
        .collect();
    assert_eq!(bands, ["1 urgent", "3 urgent", "2 normal", "4 normal"]);

    person(
        &setup,
        "move",
        &["--lane", "b/y", "--band", "urgent", "--top"],
    );
    // The lane goes to the top of the band in its own order.
    assert_eq!(places(&setup), ["2 1", "4 2", "1 3", "3 4"]);
    let none = setup.priory(&["move", "--lane", "c/z", "--top"]);
    assert_eq!(
        String::from_utf8_lossy(&none.stderr),
        "priory move: lane c/z has no queued task\n"
    );
}

#[test]
fn hold_and_release_lane_act_on_its_waiting_tasks_and_leave_its_running_one() {
    let mut setup = Setup::new("hold-lane");
    fs::write(
        setup.dir.join("factory/lanes.toml"),
        "[lane.\"a/x\"]\nmax_running = 1\n[lane.\"b/y\"]\nmax_running = 1\n",
    )
    .unwrap();
    setup.hold("hold-stop");
    setup.calls(&vec![result("passed"); 5]);
    for (issue, lane) in [
        (42, "a/x"),
        (43, "a/x"),
        (44, "a/x"),
        (45, "b/y"),
        (46, "b/y"),
        (47, "a/x"),
    ] {
        setup.publish(&requested_lane(issue, lane));
    }
    setup.start();
    setup.until("tasks", |rows| {
        with(rows, 4, "running") == 2 && rows.len() == 6
    });
    person(
        &setup,
        "hold",
        &["6", "--reason", "after 7", "--merge", "7"],
    );

    let held = person(&setup, "hold", &["--lane", "a/x", "--reason", "later"]);

    assert_eq!(held, "tasks 2, 3 of lane a/x: held\n");
    let states = |setup: &Setup| -> Vec<String> {
        setup
            .rows("tasks")
            .iter()
            .map(|row| format!("{} {}", row[0], row[4]))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    assert_eq!(
        states(&setup),
        [
            "1 running",
            "2 held",
            "3 held",
            "4 running",
            "5 queued",
            "6 held"
        ]
    );

    let released = person(&setup, "release", &["--lane", "a/x"]);

    // Task 6 waits on its pull request, which no lane hold made.
    assert_eq!(released, "tasks 2, 3 of lane a/x: released\n");
    assert_eq!(
        states(&setup),
        [
            "1 running",
            "2 queued",
            "3 queued",
            "4 running",
            "5 queued",
            "6 held"
        ]
    );
    let again = setup.priory(&["release", "--lane", "a/x"]);
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "priory release: lane a/x has no task held by priory hold --lane\n"
    );
    setup.release("hold-stop");
    setup.until("tasks", |rows| with(rows, 4, "done") == 5);
    assert_eq!(states(&setup)[5], "6 held");
}

#[test]
fn the_desk_says_when_a_lane_at_its_cap_holds_tasks_and_stops_once_they_start() {
    let mut setup = Setup::new("desk-lane-cap");
    fs::write(
        setup.dir.join("factory/lanes.toml"),
        "[lane.\"a/x\"]\nmax_running = 1\n",
    )
    .unwrap();
    setup.hold("hold-stop");
    setup.calls(&vec![result("passed"); 3]);
    for issue in [42, 43, 44] {
        setup.publish(&requested_lane(issue, "a/x"));
    }
    setup.start();
    let reason = "waits for its lane: 1 of 1 running";
    setup.until("tasks", |rows| {
        rows.iter().filter(|row| row[7] == reason).count() == 2
    });
    let line = "lane a/x at max_running: 1 of 1 running; 2 tasks wait";
    let desk = |setup: &Setup| String::from_utf8(setup.priory(&["desk"]).stdout).unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let last = desk(&setup);
        if last.lines().any(|each| each == line) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "waited 10 s for the desk line `{line}`; the desk last read:\n{last}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    setup.release("hold-stop");
    setup.until("tasks", |rows| with(rows, 4, "done") == 3);
    assert!(!desk(&setup).contains("max_running"), "{}", desk(&setup));
}

#[test]
fn a_task_its_lane_holds_keeps_the_lane_reason_while_the_sweep_fetches_its_repository() {
    let mut setup = Setup::new("lane-cap-fetch");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[sweep]\nevery = \"1s\"\n",
    )
    .unwrap();
    fs::write(
        setup.dir.join("factory/lanes.toml"),
        "[lane.\"a/x\"]\nmax_running = 1\n",
    )
    .unwrap();
    setup.hold("hold-stop");
    setup.calls(&vec![result("passed"); 3]);
    for issue in [42, 43, 44] {
        setup.publish(&requested_lane(issue, "a/x"));
    }
    setup.start();
    let reason = "waits for its lane: 1 of 1 running";
    let capped = |rows: &[Vec<String>]| rows.iter().filter(|row| row[7] == reason).count() == 2;
    setup.until("tasks", capped);
    let fetches = || {
        fs::read_to_string(setup.dir.join("fake/git-fetches"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    let before = fetches();

    // The sweep's fetch hangs and holds the clone's fetch lock while the daemon ticks.
    setup.hold("git-hang");
    let deadline = Instant::now() + Duration::from_secs(30);
    while fetches() == before {
        assert!(
            Instant::now() < deadline,
            "waited 30 s for the sweep to fetch owner/repo; git-fetches still has {before} lines"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    let watched = Instant::now() + Duration::from_secs(3);
    while Instant::now() < watched {
        let tasks = setup.rows("tasks");
        assert!(
            capped(&tasks),
            "while the sweep's fetch hangs, both queued tasks should keep `{reason}`; the tasks \
             last read: {tasks:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
