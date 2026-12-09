use super::*;

#[test]
fn a_derived_lane_is_derived_again_when_the_first_run_gives_the_task_a_branch() {
    let mut setup = Setup::new("lane-branch");
    fs::write(
        setup.dir.join("factory/lanes.toml"),
        "fallback = \"{team}/misc\"\n[[rules]]\nbranch = \"priory/*\"\nlane = \"FND/desktop\"\n",
    )
    .unwrap();
    setup.publish(&requested(42));
    assert!(
        setup
            .priory(&[
                "daemon",
                setup.dir.join("factory").to_str().unwrap(),
                "--once"
            ])
            .status
            .success()
    );
    assert_eq!(setup.rows("tasks")[0][6], "none/misc");

    setup.start();

    setup.until("tasks", |rows| {
        rows[0][4] == "running" && rows[0][6] == "FND/desktop"
    });
    // The second exit follows a repair with no progress, so the task fails onto the desk.
    for typed in ["Implement the issue.", "Priory repaired this task"] {
        setup.until("outbox", |rows| {
            rows.iter()
                .any(|row| row[3] == "confirmed" && row[4].starts_with(typed))
        });
        assert!(
            setup
                .tmux(&["kill-session", "-t", "priory-1"])
                .status
                .success()
        );
    }
    setup.until("tasks", |rows| rows[0][4] == "failed");
    let desk = setup.priory(&["desk"]);
    let desk = String::from_utf8(desk.stdout).unwrap();
    let mut lines = desk.lines();
    assert_eq!(
        lines.next(),
        Some(
            "since\tpriority\tkind\tid\ttask\tlane\twhat\tgeneration\tsnoozed_until\tback_early\tacknowledged_by"
        )
    );
    let cells: Vec<_> = lines.next().unwrap().split('\t').collect();
    assert_eq!(cells[1..6], ["alarm", "failed", "1", "1", "FND/desktop"]);
}

#[test]
fn a_derived_lane_stays_when_the_task_runs_again_after_lanes_toml_changed() {
    let mut setup = Setup::new("lane-once");
    let lanes = setup.dir.join("factory/lanes.toml");
    fs::write(
        &lanes,
        "[[rules]]\nbranch = \"priory/*\"\nlane = \"FND/desktop\"\n",
    )
    .unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert_eq!(setup.rows("tasks")[0][6], "FND/desktop");
    fs::write(
        &lanes,
        "[[rules]]\nbranch = \"priory/*\"\nlane = \"OPS/other\"\n",
    )
    .unwrap();
    setup.crash();
    setup.start();

    assert!(
        setup
            .tmux(&["kill-session", "-t", "priory-1"])
            .status
            .success()
    );

    setup.until("runs", |rows| rows.len() == 2);
    assert_eq!(setup.rows("tasks")[0][6], "FND/desktop");
}

#[test]
fn a_lane_the_request_set_stays_when_the_first_run_gives_the_task_a_branch() {
    let mut setup = Setup::new("lane-kept");
    fs::write(
        setup.dir.join("factory/lanes.toml"),
        "[[rules]]\nbranch = \"priory/*\"\nlane = \"FND/desktop\"\n",
    )
    .unwrap();
    let mut request = requested(42);
    request.data["lane"] = json!("OPS/chores");
    setup.publish(&request);

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert_eq!(setup.rows("tasks")[0][6], "OPS/chores");
}

#[test]
fn a_higher_band_starts_first_however_young_and_tasks_lists_the_queue_in_start_order() {
    let mut setup = Setup::new("band-order");
    // Room for one run: the second waits.
    setup.memory(12);
    setup.publish(&requested_in(42, Some("later")));
    setup.publish(&requested_in(43, None));
    setup.publish(&requested_in(44, Some("now")));

    setup.start();

    let tasks = setup.until("tasks", |rows| with(rows, 4, "running") == 1);
    let order: Vec<_> = tasks
        .iter()
        .map(|row| [&row[0], &row[4], &row[5], &row[8]])
        .collect();
    assert_eq!(
        order,
        [
            ["3", "running", "now", "-"],
            ["1", "queued", "later", "1"],
            ["2", "queued", "later", "2"],
        ]
    );
}

#[test]
fn a_band_comes_from_the_request_then_the_trigger_then_the_workflow() {
    let setup = Setup::new("band-source");
    let trigger = format!("{TRIGGER}band = \"today\"\n");
    fs::write(setup.dir.join("factory/triggers/agent-label.toml"), trigger).unwrap();
    let workflow = WORKFLOW.replacen("\n", "\nband = \"now\"\n", 1);
    fs::write(setup.dir.join("factory/workflows/implement.toml"), workflow).unwrap();
    let from_cli = |issue: u64, band: Option<&str>| {
        let mut message = requested_in(issue, band);
        message.data["trigger"] = json!("cli");
        message
    };
    setup.publish(&requested_in(42, Some("blocker")));
    setup.publish(&requested(43));
    setup.publish(&from_cli(44, None));
    // A band the factory lacks, as a message published before a rename carries.
    setup.publish(&from_cli(45, Some("todday")));

    route(&setup);

    let bands: Vec<_> = queue(&setup)
        .into_iter()
        .map(|[id, _, band, _]| format!("{id} {band}"))
        .collect();
    assert_eq!(bands, ["1 blocker", "3 now", "4 now", "2 today"]);
}

#[test]
fn a_task_from_before_bands_gets_the_last_band_and_keeps_its_age() {
    let setup = Setup::new("band-upgrade");
    setup.publish(&requested(42));
    route(&setup);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE tasks SET band = NULL", []).unwrap();
    setup.publish(&requested(43));

    route(&setup);

    let bands: Vec<_> = queue(&setup)
        .into_iter()
        .map(|[id, _, band, place]| format!("{id} {band} {place}"))
        .collect();
    assert_eq!(bands, ["1 later 1", "2 later 2"]);
}

#[test]
fn a_person_order_inside_a_band_beats_age() {
    let mut setup = Setup::new("person-order");
    setup.memory(12);
    for issue in [42, 43, 44] {
        setup.publish(&requested(issue));
    }
    route(&setup);

    moved(&setup, &["3", "--top"]);
    moved(&setup, &["2", "--before", "1"]);
    setup.start();

    setup.until("tasks", |rows| with(rows, 4, "running") == 1);
    assert_eq!(
        queue(&setup),
        [
            ["3", "running", "later", "-"],
            ["2", "queued", "later", "1"],
            ["1", "queued", "later", "2"],
        ]
        .map(|row| row.map(str::to_owned))
    );
    let waits = "later: waits for room: 8.0 GB of memory free, needs 4.0 GB and keeps 6.4 GB free";
    let expected = [
        format!("queue 1 2 {waits}"),
        "queue 2 1 later: waits behind task 2, which waits for room".to_owned(),
    ];
    let queued = |rows: &[Vec<String>]| -> Vec<String> {
        rows.iter()
            .filter(|row| row[1] == "queue")
            .map(|row| {
                [&row[1], &row[2], &row[3], &row[5]]
                    .map(String::as_str)
                    .join(" ")
            })
            .collect()
    };
    // The reasons land on the daemon's next tick, after the run starts.
    setup.until("desk", |rows| queued(rows) == expected);
}

#[test]
fn moving_a_task_to_a_higher_band_makes_it_start_next() {
    let mut setup = Setup::new("move-band");
    setup.memory(12);
    setup.hold("hold-stop");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.publish(&requested(44));
    setup.start();
    setup.until("tasks", |rows| {
        rows.len() == 3 && with(rows, 4, "running") == 1
    });

    moved(&setup, &["3", "--band", "today"]);
    moved(&setup, &["2", "--after", "3"]);
    setup.release("hold-stop");

    setup.until("tasks", |rows| {
        with(rows, 4, "done") == 1 && with(rows, 4, "running") == 1
    });
    assert_eq!(
        queue(&setup),
        [
            ["3", "running", "today", "-"],
            ["2", "queued", "today", "1"],
            ["1", "done", "later", "-"],
        ]
        .map(|row| row.map(str::to_owned))
    );
}

#[test]
fn a_renamed_band_set_orders_the_queue_and_moves() {
    let mut setup = Setup::new("renamed-bands");
    let settings = "name = \"demo\"\nbands = [\"urgent\", \"normal\"]\n";
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.memory(12);
    setup.publish(&requested(42));
    setup.publish(&requested_in(43, Some("urgent")));
    setup.publish(&requested(44));
    route(&setup);

    let refused = setup.priory(&["move", "1", "--band", "later"]);
    moved(&setup, &["3", "--band", "urgent"]);
    setup.start();

    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory move: band `later` is not one of urgent, normal\n"
    );
    setup.until("tasks", |rows| with(rows, 4, "running") == 1);
    assert_eq!(
        queue(&setup),
        [
            ["2", "running", "urgent", "-"],
            ["3", "queued", "urgent", "1"],
            ["1", "queued", "normal", "2"],
        ]
        .map(|row| row.map(str::to_owned))
    );
}

/// A factory whose queue takes turns between lanes, with three tasks in lane a/x, then two in b/y.
fn fair(name: &str) -> Setup {
    let setup = Setup::new(name);
    let settings = "name = \"demo\"\n\n[queue]\nfair = \"lane\"\n";
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    for (issue, lane) in [
        (42, "a/x"),
        (43, "a/x"),
        (44, "a/x"),
        (45, "b/y"),
        (46, "b/y"),
    ] {
        setup.publish(&requested_lane(issue, lane));
    }
    setup
}

#[test]
fn a_fair_queue_takes_turns_between_lanes_inside_a_band() {
    let mut setup = fair("fair-lanes");
    // Room for one run, so the runs start one after another.
    setup.memory(12);
    route(&setup);
    let places: Vec<_> = queue(&setup)
        .into_iter()
        .map(|[id, _, _, place]| format!("{id} {place}"))
        .collect();
    assert_eq!(places, ["1 1", "4 2", "2 3", "5 4", "3 5"]);
    setup.calls(&vec![result("passed"); 5]);

    setup.start();

    setup.until("tasks", |rows| with(rows, 4, "done") == 5);
    let started: Vec<_> = setup
        .rows("runs")
        .into_iter()
        .map(|row| row[1].clone())
        .collect();
    assert_eq!(started, ["1", "4", "2", "5", "3"]);
}

#[test]
fn a_person_order_beats_a_fair_queue() {
    let setup = fair("fair-person");
    route(&setup);

    moved(&setup, &["3", "--top"]);
    setup.publish(&requested_lane(47, "a/x"));
    setup.publish(&requested_lane(48, "b/y"));
    route(&setup);

    let places: Vec<_> = queue(&setup)
        .into_iter()
        .map(|[id, _, _, place]| format!("{id} {place}"))
        .collect();
    // The move numbers the band in its fair order; later tasks take turns behind it.
    assert_eq!(places, ["3 1", "1 2", "4 3", "2 4", "5 5", "6 6", "7 7"]);
}

#[test]
fn a_lane_max_running_holds_its_new_starts_while_other_lanes_start() {
    let mut setup = Setup::new("lane-max-running");
    fs::write(
        setup.dir.join("factory/lanes.toml"),
        "[lane.\"a/x\"]\nmax_running = 1\n",
    )
    .unwrap();
    setup.hold("hold-stop");
    setup.calls(&vec![result("passed"); 3]);
    setup.publish(&requested_lane(42, "a/x"));
    setup.publish(&requested_lane(43, "a/x"));
    setup.publish(&requested_lane(44, "b/y"));

    setup.start();

    let reason = "waits for its lane: 1 of 1 running";
    let tasks = setup.until("tasks", |rows| {
        with(rows, 4, "running") == 2 && rows.iter().any(|row| row[7] == reason)
    });
    let states: Vec<_> = tasks
        .iter()
        .map(|row| format!("{} {} {}", row[0], row[4], row[6]))
        .collect();
    assert_eq!(states, ["1 running a/x", "2 queued a/x", "3 running b/y"]);
    setup.release("hold-stop");
    setup.until("tasks", |rows| with(rows, 4, "done") == 3);
}

#[test]
fn a_trigger_max_running_holds_its_new_starts() {
    let mut setup = Setup::new("trigger-max-running");
    let trigger = format!("{TRIGGER}max_running = 1\n");
    fs::write(setup.dir.join("factory/triggers/agent-label.toml"), trigger).unwrap();
    setup.hold("hold-stop");
    setup.calls(&vec![result("passed"); 2]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    let reason = "waits for its trigger: 1 of 1 running";
    let tasks = setup.until("tasks", |rows| rows.iter().any(|row| row[7] == reason));
    assert_eq!(with(&tasks, 4, "running"), 1, "{tasks:?}");
    setup.release("hold-stop");
    setup.until("tasks", |rows| with(rows, 4, "done") == 2);
}
const MONDAY_19: &str = "2026-11-23T19:00:00Z";
const SATURDAY_10: &str = "2026-11-28T10:00:00Z";

#[test]
fn a_lane_window_holds_new_starts_inside_its_hours() {
    let mut setup = windowed("window-inside", "");

    let states = in_lane(
        &mut setup,
        2,
        MONDAY_10,
        Some("waits for its lane: 1 of 1 running"),
    );

    assert_eq!(states, ["1 running", "2 queued"]);
}

#[test]
fn a_lane_window_lifts_the_cap_outside_its_days_and_hours() {
    for (name, now) in [
        ("window-weekend", SATURDAY_10),
        ("window-evening", MONDAY_19),
    ] {
        let mut setup = windowed(name, "");

        let states = in_lane(&mut setup, 2, now, None);

        assert_eq!(states, ["1 running", "2 running"], "{name}");
    }
}

#[test]
fn a_lane_window_applies_max_running_outside_outside_its_hours() {
    let mut setup = windowed("window-outside", "max_running_outside = 2\n");

    let states = in_lane(
        &mut setup,
        3,
        MONDAY_19,
        Some("waits for its lane: 2 of 2 running"),
    );

    assert_eq!(states, ["1 running", "2 running", "3 queued"]);
}

#[test]
fn a_lane_cap_counts_no_asleep_task() {
    let mut setup = windowed("window-asleep", "");
    setup.calls(&[ask(), result("passed")]);
    setup.publish(&requested_lane(42, "a/x"));
    start_at(&mut setup, MONDAY_10);
    setup.until("tasks", |rows| with(rows, 4, "asleep") == 1);

    setup.publish(&requested_lane(43, "a/x"));

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "done")
    });
}

#[test]
fn a_lane_window_that_opens_stops_no_running_task_and_shows_in_the_queue() {
    let mut setup = windowed("window-opens", "");
    setup.hold("hold-stop");
    setup.calls(&vec![result("passed"); 3]);
    setup.publish(&requested_lane(42, "a/x"));
    setup.publish(&requested_lane(43, "a/x"));
    start_at(&mut setup, SATURDAY_10);
    setup.until("runs", |_| setup.replies().len() == 2);
    setup.crash();

    start_at(&mut setup, MONDAY_10);
    setup.publish(&requested_lane(44, "a/x"));

    let reason = "waits for its lane: 2 of 1 running";
    let tasks = setup.until("tasks", |rows| rows.iter().any(|row| row[7] == reason));
    let states: Vec<_> = tasks
        .iter()
        .map(|row| format!("{} {}", row[0], row[4]))
        .collect();
    assert_eq!(states, ["1 running", "2 running", "3 queued"]);
    let queue = |args: &[&str]| {
        let factory = setup.dir.join("factory");
        let mut command = setup.command(env!("CARGO_BIN_EXE_priory"));
        command
            .args(["queue", factory.to_str().unwrap()])
            .args(args)
            .env("PRIORY_NOW", MONDAY_10)
            .env("TZ", "UTC");
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let json: serde_json::Value = serde_json::from_str(&queue(&["--json"])).unwrap();
    assert_eq!(
        json["lanes"],
        json!([{
            "lane": "a/x",
            "running": 2,
            "cap": 1,
            "max_running": 1,
            "window": "mon-fri 08:00-18:00",
            "max_running_outside": null,
        }])
    );
    assert!(
        queue(&[]).contains(
            "lane a/x: 2 of 1 running; max_running 1 mon-fri 08:00-18:00, no cap outside\n"
        ),
        "{}",
        queue(&[])
    );
    setup.release("hold-stop");
    setup.until("tasks", |rows| with(rows, 4, "done") == 3);
}

#[test]
fn a_move_on_a_stale_revision_is_refused_and_moves_nothing() {
    let setup = Setup::new("move-expected");
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    route(&setup);
    let read = revision(&setup);
    let before = queue(&setup);
    person(&setup, "tldr", &["1", "Changed since the read"]);
    let current = revision(&setup);

    let stale = setup.priory(&["move", "2", "--top", "--expected", &read.to_string()]);

    assert!(!stale.status.success());
    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        format!("priory move: the state is at revision {current}, not {read}\n")
    );
    assert_eq!(queue(&setup), before);
    moved(&setup, &["2", "--top", "--expected", &current.to_string()]);
    assert_eq!(queue(&setup)[0][0], "2");
}

#[test]
fn a_smaller_task_waits_behind_the_head_of_the_queue_that_has_no_room() {
    let mut setup = Setup::new("head-of-line");
    with_review(&setup, "6GB");
    // 11 GB free keeps 6.4: room for the reviewer's 4 GB, not the implementer's 6.
    setup.memory(11);
    setup.publish(&requested_in(42, Some("now")));
    setup.publish(&review_requested(43));

    setup.start();

    let waits = "waits for room: 11.0 GB of memory free, needs 6.0 GB and keeps 6.4 GB free";
    let behind = "waits behind task 1, which waits for room";
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows[0][7] == waits && rows[1][7] == behind
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert!(setup.rows("runs").is_empty());
    setup.memory(13);
    setup.until("tasks", |rows| rows[0][4] == "running");
    setup.memory(20);
    setup.until("tasks", |rows| rows[1][4] == "running");
}

#[test]
fn a_head_that_can_never_fit_holds_back_no_one() {
    let mut setup = Setup::new("never-fits");
    // The runner's 90 % share of 64 GB is 57.6 GB.
    with_review(&setup, "60GB");
    setup.publish(&requested_in(42, Some("now")));
    setup.publish(&review_requested(43));

    setup.start();

    let tasks = setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "running");
    assert_eq!(tasks[0][4], "queued");
}

#[test]
fn the_room_takes_the_agent_memory_and_the_share_of_the_runner_named_by_the_host() {
    let mut setup = Setup::new("share");
    let agent = AGENT.replacen("+++\n", "+++\nmemory = \"6GB\"\n", 1);
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
    let runner = "platform = { os = \"linux\" }\nagents = { cpu = \"50%\", memory = \"50%\" }\n";
    fs::create_dir_all(setup.dir.join("factory/runners")).unwrap();
    fs::write(setup.dir.join("factory/runners/box.toml"), runner).unwrap();
    fs::create_dir_all(setup.dir.join("proc/sys/kernel")).unwrap();
    fs::write(setup.dir.join("proc/sys/kernel/hostname"), "box\n").unwrap();
    setup.memory(37);
    setup.publish(&requested(42));

    setup.start();

    let reason = "waits for room: 37.0 GB of memory free, needs 6.0 GB and keeps 32.0 GB free";
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][7] == reason);
    setup.memory(38);
    setup.until("tasks", |rows| rows[0][4] == "running");
}
