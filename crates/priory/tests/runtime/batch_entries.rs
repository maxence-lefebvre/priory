use super::*;

#[test]
fn the_batch_endpoints_list_show_and_edit_a_plan_behind_the_token_origin_and_revision() {
    let (setup, _) = at_the_go(
        "batch-api",
        json!({ "title": "t", "entries": three_entries() }),
    );
    let (mut server, address) = served(&setup);
    let drop = json!({ "revision": 1, "drop": "e3" }).to_string();
    let edit = |extra: &str, body: &str| http(&address, "POST", "/api/batches/1/edit", extra, body);

    let listed = http(&address, "GET", "/api/batches", "", "");
    let shown = http(&address, "GET", "/api/batches/1", "", "");
    let missing = http(&address, "GET", "/api/batches/9", "", "");
    let wrong = edit("Authorization: Bearer nope\r\n", &drop);
    let foreign = edit("Origin: http://evil.example\r\n", &drop);
    let bad = edit("", r#"{"revision": 1}"#);
    let stale = edit("", &json!({ "revision": 2, "drop": "e3" }).to_string());
    let refused = edit("", &json!({ "revision": 1, "drop": "e1" }).to_string());
    let edited = edit("", &drop);
    let after = http(&address, "GET", "/api/batches/1", "", "");
    server.kill().unwrap();
    server.wait().unwrap();

    let json = |reply: &(u16, String)| -> serde_json::Value {
        assert_eq!(reply.0, 200, "{}", reply.1);
        serde_json::from_str(&reply.1).unwrap()
    };
    let listed = json(&listed);
    assert!(listed["revision"].is_i64(), "{listed}");
    assert_eq!(listed["batches"][0]["state"], "asked");
    assert_eq!(json(&shown)["entries"].as_array().unwrap().len(), 3);
    let statuses = [&missing, &wrong, &foreign, &bad, &stale, &refused].map(|reply| reply.0);
    assert_eq!(statuses, [404, 401, 403, 400, 409, 422], "{refused:?}");
    assert_eq!(
        json(&edited),
        json!({ "ok": "batch 1 is at plan revision 2" })
    );
    let after = json(&after);
    assert_eq!(after["plan_revision"], 2);
    assert_eq!(after["entries"].as_array().unwrap().len(), 2);
}

/// An event of pull request `number` of task 2's stack, from `head` onto `base`.
fn on_stack_2(
    number: u64,
    head: &str,
    base: &str,
    kind: &str,
    extra: serde_json::Value,
) -> Message {
    let mut message = on_pull(kind, extra);
    message.data["pull_request"] = json!(number);
    message.data["head_branch"] = json!(head);
    message.data["base_branch"] = json!(base);
    message.subject(format!("owner/repo#{number}"))
}

#[test]
fn a_merged_condition_on_a_stack_of_pull_requests_waits_for_every_one_to_merge() {
    let mut setup = batched_with("batch-stack", WORKFLOW);
    went(&mut setup, &[wait(on_pull_7("review"))]);
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    let commit = setup.commit(2, "part-a.txt");
    let worktree = setup.dir.join("home/worktrees/owner/repo/2");
    assert!(
        git(&worktree)
            .args(["branch", "priory/2-a", &commit])
            .status()
            .unwrap()
            .success()
    );
    let comment = |number| json!({ "body": "noted", "actor": "ana", "github_id": 600 + number });
    setup.publish(&on_stack_2(
        6,
        "priory/2-a",
        "main",
        "github.issue_comment.created",
        comment(6),
    ));
    setup.publish(&on_stack_2(
        7,
        "priory/2",
        "priory/2-a",
        "github.issue_comment.created",
        comment(7),
    ));
    let stacked = || {
        task_json(&setup, "2")["stack"]
            .as_array()
            .map_or(0, Vec::len)
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while stacked() < 2 {
        assert!(Instant::now() < deadline, "{}", task_json(&setup, "2"));
        std::thread::sleep(Duration::from_millis(50));
    }

    let merge = |number, head, base| {
        on_stack_2(
            number,
            head,
            base,
            "github.pull_request.closed",
            json!({ "merged": true, "github_id": 700 + number }),
        )
    };
    setup.publish(&merge(7, "priory/2", "priory/2-a"));
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(entry_state(&setup, "3"), "held");
    setup.publish(&merge(6, "priory/2-a", "main"));

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] != "held")
    });
}

#[test]
fn a_failed_predecessor_asks_whether_to_release_or_drop_the_entry_that_waits_on_it() {
    let mut setup = batched("batch-predecessor-failed");
    let entries = [entry("e1", "ENG-40", &[]), entry("e2", "ENG-41", &["e1"])];
    setup.calls(&[planned(json!({ "title": "t", "entries": entries }))]);
    batch_add(&setup, &["ENG-40", "ENG-41"]);
    setup.start();
    let go = setup.until("asks", |rows| rows.len() == 1);
    setup.hold("crash");

    person(&setup, "answer", &[&go[0][0], "go", "--revision", "1"]);

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "failed")
    });
    let asks = setup.until("asks", |rows| rows.len() == 1 && rows[0][1] == "3");
    assert_eq!(
        asks[0][3],
        "Task 2 (linear:ENG-40) of batch 1 failed, and task 3 waits on it. Release the task, or drop it?"
    );
    person(
        &setup,
        "answer",
        &[&asks[0][0], "release", "--revision", "1"],
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] != "held")
    });
}

#[test]
fn a_predecessors_pull_request_closed_unmerged_asks_about_the_entry_that_waits_on_it() {
    let mut setup = batched_with("batch-closed-unmerged", WORKFLOW);
    went(&mut setup, &[wait(on_pull_7("review"))]);
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");

    setup.publish(&on_pull_2(
        "github.pull_request.closed",
        json!({ "merged": false, "github_id": 400 }),
    ));

    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "3"));
    let ask = asks.iter().find(|row| row[1] == "3").unwrap();
    assert_eq!(
        ask[3],
        "A pull request of task 2 (linear:ENG-40) of batch 1 closed without a merge, and task 3 waits on it. Release the task, or drop it?"
    );
    person(&setup, "answer", &[&ask[0], "drop", "--revision", "1"]);
    assert_eq!(entry_state(&setup, "3"), "dropped");
}

#[test]
fn the_batches_starter_closes_the_issues_its_plan_lists_as_done_after_the_go() {
    let mut setup = Setup::starter("starter-batches", "batches");
    let close = [json!({ "issue": "ENG-43", "why": "Fixed by #198", "evidence": "#198" })];
    let closed = json!({ "name": "result", "arguments": {
        "outcome": "closed", "summary": "Closed ENG-43", "evidence": "ENG-43: closed, fixed by #198"
    } });
    setup.calls(&[
        planned(json!({ "title": "Done already", "entries": [], "close": close })),
        closed,
    ]);
    batch_add(&setup, &["ENG-43"]);
    setup.start();
    let go = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(
        go[0][3],
        "Start batch 1: 0 tasks from 1 issue, and close 1?"
    );

    person(&setup, "answer", &[&go[0][0], "go", "--revision", "1"]);

    setup.until("tasks", |rows| rows[0][4] == "done");
    let runs = setup.rows("runs");
    let steps: Vec<_> = runs.iter().map(|row| &*row[2]).collect();
    assert_eq!(steps, ["plan", "close"]);
    let shown = batch_json(&setup, &["1"]);
    assert_eq!(shown["state"], "ended");
    assert!(shown["closes"][0]["closed"].is_string(), "{shown}");
}

#[test]
fn a_factory_that_gained_a_runner_since_the_plan_refuses_the_start_and_asks_the_go_again() {
    let (mut setup, ask) = at_the_go(
        "batch-runners",
        json!({ "title": "t", "entries": three_entries() }),
    );
    setup.crash();
    fs::create_dir_all(setup.dir.join("factory/runners")).unwrap();
    for name in ["runner", "two"] {
        fs::write(
            setup.dir.join(format!("factory/runners/{name}.toml")),
            "platform = { os = \"linux\" }",
        )
        .unwrap();
    }
    setup.start();

    // The crashed daemon's socket file stays until the new one binds its own.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let answered = setup.priory(&["answer", &ask, "go", "--revision", "1"]);
        if answered.status.success() {
            break;
        }
        let refused = String::from_utf8_lossy(&answered.stderr).into_owned();
        assert!(
            refused.contains("no priory daemon listens")
                || refused.contains("stopped listening on"),
            "{refused}"
        );
        assert!(Instant::now() < deadline, "{refused}");
        std::thread::sleep(Duration::from_millis(50));
    }

    let asks = setup.until("asks", |rows| rows.len() == 1 && rows[0][0] != ask);
    assert_eq!(
        asks[0][3],
        "batches need one runner; this factory has 2. Start batch 1: 3 tasks from 3 issues?"
    );
    assert_eq!(setup.rows("tasks").len(), 1);
    assert_eq!(batch_json(&setup, &["1"])["state"], "asked");
}

/// A batch over `ENG-40` and `ENG-41`, `ENG-41` split in two parts, the second after the first,
/// at its go ask.
fn split_at_the_go(name: &str) -> (Setup, String) {
    let mut entries = vec![
        entry("e1", "ENG-40", &[]),
        entry("e2", "ENG-41", &[]),
        entry("e3", "ENG-41", &["e2"]),
    ];
    entries[1]["part"] = json!(1);
    entries[2]["part"] = json!(2);
    let mut setup = batched(name);
    setup.calls(&[planned(json!({ "title": "t", "entries": entries }))]);
    batch_add(&setup, &["ENG-40", "ENG-41"]);
    setup.start();
    let go = setup.until("asks", |rows| rows.len() == 1);
    (setup, go[0][0].clone())
}

#[test]
fn a_part_key_taken_between_plan_and_go_fails_the_start_and_asks_the_go_again() {
    let (setup, ask) = split_at_the_go("batch-part-taken");
    setup.memory(0);
    let mut other = requested(42);
    other.data["key"] = json!("linear:ENG-41.1");
    other.data["hold"] = json!({ "reason": "later" });
    setup.publish(&other.subject("linear:ENG-41.1"));
    setup.until("tasks", |rows| rows.len() == 2);

    person(&setup, "answer", &[&ask, "go", "--revision", "1"]);

    let asks = setup.until("asks", |rows| rows.len() == 1 && rows[0][0] != ask);
    assert!(
        asks[0][3].starts_with("linear:ENG-41.1 has task 2 (held) since the plan"),
        "{}",
        asks[0][3]
    );
    assert_eq!(setup.rows("tasks").len(), 2);
}

#[test]
fn a_failed_part_revives_while_the_next_part_waits_on_it() {
    let (setup, ask) = split_at_the_go("batch-part-revive");
    setup.hold("crash");

    person(&setup, "answer", &[&ask, "go", "--revision", "1"]);

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] == "failed")
    });
    setup.release("crash");
    let revived = person(&setup, "revive", &["3"]);
    assert!(!revived.is_empty(), "{revived}");
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] != "failed")
    });
}

/// A batch over `ENG-40` and `ENG-41` on `OPEN_PR`, `ENG-41` stacked on `ENG-40` at `waiting`, after
/// task 2 committed `a.txt`, opened pull request 7 and went to sleep on its checks.
fn stacked_entry(name: &str) -> Setup {
    stacked_entry_with(name, passed_with_evidence())
}

/// `stacked_entry`, whose task 3 ends its run with `call`.
fn stacked_entry_with(name: &str, call: serde_json::Value) -> Setup {
    let mut setup = batched_with(name, OPEN_PR);
    let mut entries = [entry("e1", "ENG-40", &[]), entry("e2", "ENG-41", &["e1"])];
    entries[1]["after"][0]["moment"] = json!("waiting");
    setup.calls(&[planned(json!({ "title": "t", "entries": entries }))]);
    batch_add(&setup, &["ENG-40", "ENG-41"]);
    setup.start();
    let go = setup.until("asks", |rows| rows.len() == 1);
    setup.calls(&[passed_with_evidence(), call]);
    person(&setup, "answer", &[&go[0][0], "go", "--revision", "1"]);
    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "2"));
    setup.gone("priory-2");
    setup.commit(2, "a.txt");
    assert_eq!(entry_state(&setup, "3"), "held");
    person(&setup, "answer", &[&asks[0][0], "open", "--revision", "1"]);
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "asleep")
    });
    setup
}

#[test]
fn a_waiting_entry_starts_from_its_predecessors_branch_once_that_one_sleeps_on_its_pull_request() {
    let setup = stacked_entry("batch-waiting-start");

    setup.until("asks", |rows| rows.iter().any(|row| row[1] == "3"));

    let worktree = setup.dir.join("home/worktrees/owner/repo/3");
    assert!(
        worktree.join("a.txt").exists(),
        "task 3 did not start from priory/2"
    );
    let shown = batch_json(&setup, &["1"]);
    assert_eq!(shown["entries"][1]["after"][0]["moment"], "waiting");
    assert!(
        shown["entries"][1]["after"][0]["met"].is_string(),
        "{shown}"
    );
}

#[test]
fn a_waiting_entry_whose_predecessors_branch_moved_before_its_start_waits_for_a_person() {
    let mut setup = batched_with("batch-waiting-moved", OPEN_PR);
    let mut entries = [entry("e1", "ENG-40", &[]), entry("e2", "ENG-41", &["e1"])];
    entries[1]["after"][0]["moment"] = json!("waiting");
    setup.calls(&[planned(json!({ "title": "t", "entries": entries }))]);
    batch_add(&setup, &["ENG-40", "ENG-41"]);
    setup.start();
    let go = setup.until("asks", |rows| rows.len() == 1);
    setup.calls(&[passed_with_evidence(), passed_with_evidence()]);
    person(&setup, "answer", &[&go[0][0], "go", "--revision", "1"]);
    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "2"));
    setup.gone("priory-2");
    setup.commit(2, "a.txt");
    // No room, so task 3 stays queued once its waiting moment is met.
    setup.memory(0);
    person(&setup, "answer", &[&asks[0][0], "open", "--revision", "1"]);
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] == "queued")
    });

    setup.commit(2, "c.txt");
    setup.memory(60);

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] == "held")
    });
    let [_, reason] = held_as(&setup, "3");
    assert!(reason.contains("task 2 moved priory/2"), "{reason}");
    let worktree = setup.dir.join("home/worktrees/owner/repo/3");
    assert!(!worktree.exists(), "task 3 started");
    let asks = setup.rows("asks");
    let ask = asks.iter().find(|row| row[1] == "3").unwrap();
    let question = task_json(&setup, "3")["asks"][0]["question"].clone();
    assert!(
        question
            .as_str()
            .unwrap()
            .starts_with("Task 2 moved priory/2 from "),
        "{question}"
    );

    person(&setup, "answer", &[&ask[0], "release", "--revision", "1"]);

    setup.until("asks", |rows| {
        rows.iter().any(|row| row[1] == "3" && row[0] != ask[0])
    });
    assert!(
        worktree.join("c.txt").exists(),
        "task 3 did not start from the moved branch"
    );
}

#[test]
fn a_waiting_entry_whose_predecessors_branch_moves_while_its_worktree_is_made_starts_with_no_ask() {
    let mut setup = batched_with("batch-waiting-made", OPEN_PR);
    let mut entries = [entry("e1", "ENG-40", &[]), entry("e2", "ENG-41", &["e1"])];
    entries[1]["after"][0]["moment"] = json!("waiting");
    setup.calls(&[planned(json!({ "title": "t", "entries": entries }))]);
    batch_add(&setup, &["ENG-40", "ENG-41"]);
    setup.start();
    let go = setup.until("asks", |rows| rows.len() == 1);
    setup.calls(&[passed_with_evidence(), passed_with_evidence()]);
    person(&setup, "answer", &[&go[0][0], "go", "--revision", "1"]);
    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "2"));
    setup.gone("priory-2");
    setup.commit(2, "a.txt");
    setup.hold("git-hold-worktree");
    person(&setup, "answer", &[&asks[0][0], "open", "--revision", "1"]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup.dir.join("fake/git-worktree-held").exists() {
        assert!(
            Instant::now() < deadline,
            "task 3's worktree was never added"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // Task 2 goes on after the thread took its branch's head as task 3's base.
    setup.commit(2, "c.txt");
    setup.release("git-hold-worktree");

    setup.until("asks", |rows| rows.iter().any(|row| row[1] == "3"));
    assert_ne!(entry_state(&setup, "3"), "held");
    let worktree = setup.dir.join("home/worktrees/owner/repo/3");
    assert!(worktree.join("a.txt").exists() && !worktree.join("c.txt").exists());
}

/// `stacked_entry`, after task 3 committed `b.txt` and opened pull request 8.
pub(crate) fn stacked_entry_opened(name: &str) -> Setup {
    let setup = stacked_entry(name);
    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "3"));
    setup.gone("priory-3");
    setup.commit(3, "b.txt");
    person(&setup, "answer", &[&asks[0][0], "open", "--revision", "1"]);
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] == "asleep")
    });
    setup
}

#[test]
fn a_waiting_entry_never_waits_on_its_predecessor_for_the_files_it_stacks_on() {
    let mut setup = batched_with("batch-waiting-overlap", OPEN_PR);
    let mut entries = [entry("e1", "ENG-40", &[]), entry("e2", "ENG-41", &["e1"])];
    entries[1]["after"][0]["moment"] = json!("waiting");
    setup.calls(&[planned(json!({ "title": "t", "entries": entries }))]);
    batch_add(&setup, &["ENG-40", "ENG-41"]);
    setup.start();
    let go = setup.until("asks", |rows| rows.len() == 1);
    setup.calls(&[passed_with_evidence(), passed_with_evidence()]);
    // Task 2 commits a.txt before its result, so the end of its run records a.txt as its file.
    setup.hold("hold-call");
    person(&setup, "answer", &[&go[0][0], "go", "--revision", "1"]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while fs::read_to_string(setup.dir.join("fake/submitted")).unwrap_or_default() != "2" {
        assert!(Instant::now() < deadline, "task 2 never took its turn");
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.commit(2, "a.txt");
    setup.release("hold-call");
    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "2"));
    setup.gone("priory-2");
    person(&setup, "answer", &[&asks[0][0], "open", "--revision", "1"]);
    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "3"));
    setup.gone("priory-3");
    setup.commit(3, "b.txt");
    person(&setup, "answer", &[&asks[0][0], "open", "--revision", "1"]);

    // Task 3's branch holds task 2's a.txt, and task 2's pull request #7 is still open.
    let tasks = setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[0] == "3" && (row[4] == "asleep" || row[4] == "held"))
    });
    let task = tasks.iter().find(|row| row[0] == "3").unwrap();
    assert_eq!(task[4], "asleep", "{task:?}");
}

#[test]
fn a_waiting_entry_bases_its_pull_request_on_its_predecessors_branch() {
    let setup = stacked_entry_opened("batch-waiting-base");

    let created: Vec<[String; 2]> = setup
        .gh()
        .into_iter()
        .filter(|call| call[..2] == ["pr", "create"])
        .map(|call| [call[5].clone(), call[7].clone()])
        .collect();
    assert_eq!(
        created,
        [["main", "priory/2"], ["priory/2", "priory/3"]].map(|call| call.map(str::to_owned))
    );
    assert_eq!(batch_json(&setup, &["1"])["entries"][1]["stage"], "waiting");
}

#[test]
fn the_predecessor_pushing_again_wakes_the_waiting_entry_to_rebase_onto_the_new_head() {
    let setup = stacked_entry_opened("batch-waiting-pushed");

    let head = setup.commit(2, "c.txt");
    let worktree = setup.dir.join("home/worktrees/owner/repo/2");
    assert!(
        git(&worktree)
            .env("GIT_CONFIG_COUNT", "1")
            .env(
                "GIT_CONFIG_KEY_0",
                format!(
                    "url.file://{}/.insteadOf",
                    setup.dir.join("origin").display()
                ),
            )
            .env("GIT_CONFIG_VALUE_0", "https://github.com/")
            .args(["push", "-q", "origin", "priory/2"])
            .status()
            .unwrap()
            .success()
    );

    let line = format!("task 2 pushed priory/2 to {head}; rebase onto it");
    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "3" && row[4].contains(&line))
    });
    assert_eq!(
        outbox
            .iter()
            .filter(|row| row[1] == "3" && row[4].contains("pushed priory/2"))
            .count(),
        1,
        "{outbox:?}"
    );
}

impl Setup {
    /// Pushes task `task`'s branch `priory/<task>` to the bare origin from its worktree.
    fn push_task(&self, task: i64) {
        let worktree = self.dir.join(format!("home/worktrees/owner/repo/{task}"));
        assert!(
            git(&worktree)
                .env("GIT_CONFIG_COUNT", "1")
                .env(
                    "GIT_CONFIG_KEY_0",
                    format!(
                        "url.file://{}/.insteadOf",
                        self.dir.join("origin").display()
                    ),
                )
                .env("GIT_CONFIG_VALUE_0", "https://github.com/")
                .args(["push", "-q", "origin", &format!("priory/{task}")])
                .status()
                .unwrap()
                .success()
        );
    }

    /// Returns once the daemon ran one whole tick after this call: the keyboard sweep at a tick's
    /// end ends a grant that no factory with `terminal = "type"` keeps, so two such ends span one.
    fn ticked(&self) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        for _ in 0..2 {
            let grant: i64 = db
                .query_row(
                    "INSERT INTO keyboard_grants (run, hash, label, started, ends)
                     VALUES (1, hex(randomblob(16)), 'tick', 'now', '9999') RETURNING id",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(60);
            while db
                .query_row(
                    "SELECT ended IS NULL FROM keyboard_grants WHERE id = ?1",
                    [grant],
                    |row| row.get::<_, bool>(0),
                )
                .unwrap()
            {
                assert!(Instant::now() < deadline, "the daemon never ticked");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

#[test]
fn an_entry_that_started_from_its_parents_unpushed_commit_is_told_only_of_a_push_past_it() {
    let setup = stacked_entry_opened("batch-waiting-unpushed");
    let pushed = setup.pushed("priory/2");
    // The entry started from a commit its parent had not pushed yet.
    let local = setup.commit(2, "c.txt");
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE tasks SET parent_head = ?1 WHERE id = 3", [&local])
        .unwrap();

    setup.ticked();
    let head = setup.commit(2, "d.txt");
    setup.push_task(2);

    let line = format!("task 2 pushed priory/2 to {head}; rebase onto it");
    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "3" && row[4].contains(&line))
    });
    let told: Vec<&String> = outbox
        .iter()
        .filter(|row| row[1] == "3" && row[4].contains("pushed priory/2"))
        .map(|row| &row[4])
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].contains(&pushed), "{told:?}");
}

#[test]
fn a_parents_push_reaches_an_entry_asleep_on_an_ask_once_it_wakes() {
    let setup = stacked_entry("batch-waiting-asked");
    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "3"));
    setup.gone("priory-3");

    let head = setup.commit(2, "c.txt");
    setup.push_task(2);

    let line = format!("task 2 pushed priory/2 to {head}; rebase onto it");
    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "3" && row[4].contains(&line))
    });
    let told = outbox
        .iter()
        .find(|row| row[1] == "3" && row[4].contains(&line))
        .unwrap();
    assert_eq!(told[3], "queued", "{told:?}");
    let task = setup
        .rows("tasks")
        .into_iter()
        .find(|row| row[0] == "3")
        .unwrap();
    assert_eq!(task[4], "asleep", "{task:?}");
    let open = setup.rows("asks");
    assert!(open.iter().any(|row| row[0] == asks[0][0]), "{open:?}");
}

#[test]
fn the_predecessors_pull_request_merging_wakes_the_waiting_entry_to_rebase_onto_its_base() {
    let setup = stacked_entry_opened("batch-waiting-restack");

    setup.publish(&on_pull_2(
        "github.pull_request.closed",
        json!({ "merged": true, "github_id": 400 }),
    ));

    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "3" && row[4].contains("merged; rebase"))
    });
    let woke = outbox
        .iter()
        .find(|row| row[1] == "3" && row[4].contains("merged; rebase"))
        .unwrap();
    assert!(
        unmarked(&woke[4]).starts_with("#7 merged; rebase #8 onto main"),
        "{woke:?}"
    );
    assert!(setup.rows("asks").is_empty());
}

#[test]
fn a_retarget_of_a_stacked_entrys_bottom_seen_before_its_predecessors_merge_asks_no_one() {
    let setup = stacked_entry_with(
        "batch-waiting-retarget-first",
        stacked(&["priory/3-a", "priory/3"]),
    );
    let asks = setup.until("asks", |rows| rows.iter().any(|row| row[1] == "3"));
    setup.gone("priory-3");
    let bottom = setup.commit(3, "b.txt");
    let worktree = setup.dir.join("home/worktrees/owner/repo/3");
    assert!(
        git(&worktree)
            .args(["branch", "priory/3-a", &bottom])
            .status()
            .unwrap()
            .success()
    );
    setup.commit(3, "d.txt");
    person(&setup, "answer", &[&asks[0][0], "open", "--revision", "1"]);
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] == "asleep")
    });

    // GitHub retargets #8 onto main before the intake sees #7 close.
    let mut retargeted = on_pull(
        "github.check_run.completed",
        json!({
            "name": "check 1", "conclusion": "success", "github_id": 1, "pending": 1, "failing": 0,
            "pull_request": 8, "head_branch": "priory/3-a", "head_sha": bottom,
        }),
    );
    retargeted = retargeted.subject("owner/repo#8");
    setup.publish(&retargeted);
    setup.publish(&on_pull_2(
        "github.pull_request.closed",
        json!({ "merged": true, "github_id": 400 }),
    ));

    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "3" && row[4].contains("merged; rebase"))
    });
    let woke = outbox
        .iter()
        .find(|row| row[1] == "3" && row[4].contains("merged; rebase"))
        .unwrap();
    assert!(
        woke[4].contains("#7 merged; rebase #8 and #9 onto main"),
        "{woke:?}"
    );
    assert!(setup.rows("asks").is_empty(), "{:?}", setup.rows("asks"));
}

#[test]
fn a_waiting_entry_done_at_green_checks_reopens_to_rebase_when_its_predecessor_merges() {
    let setup = stacked_entry_opened("batch-waiting-done-restack");
    let worktree = setup.dir.join("home/worktrees/owner/repo/3");
    let head = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
    let mut green = check(1, 0);
    green.data["pull_request"] = json!(8);
    green.data["head_branch"] = json!("priory/3");
    green.data["base_branch"] = json!("priory/2");
    green.data["head_sha"] = json!(String::from_utf8(head.stdout).unwrap().trim());
    setup.publish(&green.subject("owner/repo#8"));
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] == "done")
    });

    setup.publish(&on_pull_2(
        "github.pull_request.closed",
        json!({ "merged": true, "github_id": 400 }),
    ));

    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "3" && row[4].contains("merged; rebase"))
    });
    let woke = outbox
        .iter()
        .find(|row| row[1] == "3" && row[4].contains("merged; rebase"))
        .unwrap();
    assert!(
        unmarked(&woke[4])
            .starts_with("This done task reopened as generation 2: #7 merged; rebase #8 onto main"),
        "{woke:?}"
    );
    assert_eq!(task_json(&setup, "3")["stack"][0]["base"], "main");
}

#[test]
fn paused_holds_a_done_entry_its_merged_predecessor_reopens_until_unpause() {
    let setup = stacked_entry_opened("batch-paused-restack");
    let worktree = setup.dir.join("home/worktrees/owner/repo/3");
    let head = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
    let mut green = check(1, 0);
    green.data["pull_request"] = json!(8);
    green.data["head_branch"] = json!("priory/3");
    green.data["base_branch"] = json!("priory/2");
    green.data["head_sha"] = json!(String::from_utf8(head.stdout).unwrap().trim());
    setup.publish(&green.subject("owner/repo#8"));
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "3" && row[4] == "done")
    });
    person(&setup, "pause", &["budget"]);
    let runs = || {
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        db.query_row("SELECT count(*) FROM runs WHERE task = 3", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap()
    };
    let before = runs();

    setup.publish(&on_pull_2(
        "github.pull_request.closed",
        json!({ "merged": true, "github_id": 400 }),
    ));

    let paused = "waits: priory is paused: budget";
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[0] == "3" && row[4] == "ready" && row[7] == paused)
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(held_as(&setup, "3"), ["ready", paused]);
    assert_eq!(runs(), before);
    person(&setup, "unpause", &[]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while runs() == before {
        assert!(Instant::now() < deadline, "task 3 never ran after unpause");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn reviving_a_failed_predecessor_withdraws_the_ask_of_the_entry_that_waits_on_it() {
    let mut setup = batched("batch-predecessor-revived");
    let entries = [entry("e1", "ENG-40", &[]), entry("e2", "ENG-41", &["e1"])];
    setup.calls(&[planned(json!({ "title": "t", "entries": entries }))]);
    batch_add(&setup, &["ENG-40", "ENG-41"]);
    setup.start();
    let go = setup.until("asks", |rows| rows.len() == 1);
    setup.hold("crash");
    person(&setup, "answer", &[&go[0][0], "go", "--revision", "1"]);
    setup.until("asks", |rows| rows.iter().any(|row| row[1] == "3"));
    setup.release("crash");
    setup.memory(0);

    person(&setup, "revive", &["2"]);

    let asks = task_json(&setup, "3")["asks"].clone();
    assert_eq!(asks[0]["withdrawn_reason"], "predecessor-revived", "{asks}");
    assert_eq!(entry_state(&setup, "3"), "held");
    let shown = batch_json(&setup, &["1"]);
    assert!(shown["entries"][1]["after"][0]["met"].is_null(), "{shown}");
}

#[test]
fn an_entrys_issue_closed_outside_the_batch_before_it_starts_asks_to_drop_or_keep_it() {
    let entries = [entry("e1", "ENG-40", &[]), entry("e2", "ENG-41", &["e1"])];
    let close = [json!({ "issue": "ENG-43", "why": "done", "evidence": "#1" })];
    let (setup, ask) = at_the_go(
        "batch-issue-closed",
        json!({ "title": "t", "entries": entries, "close": close }),
    );
    person(&setup, "answer", &[&ask, "go", "--revision", "1"]);
    setup.until("tasks", |rows| rows.len() == 3);

    setup.publish(&moved_to_done("ENG-41"));
    let mut canceled = moved_to_done("ENG-40");
    canceled.data["to"] = json!("Canceled");
    canceled.data["linear_id"] = json!("ENG-40-Canceled");
    setup.publish(&canceled);

    let asks = setup.until("asks", |rows| rows.len() == 2);
    let mut questions: Vec<_> = asks
        .iter()
        .map(|row| [&*row[1], &row[3], &row[4]])
        .collect();
    questions.sort();
    assert_eq!(
        questions,
        [
            [
                "2",
                "ENG-40 is Canceled outside batch 1. Drop the entry?",
                "[\"drop\",\"keep\"]"
            ],
            [
                "3",
                "ENG-41 is Done outside batch 1. Drop the entry?",
                "[\"drop\",\"keep\"]"
            ],
        ]
    );
    let ask_of = |task: &str| asks.iter().find(|row| row[1] == task).unwrap()[0].clone();
    assert_eq!(entry_state(&setup, "2"), "held");

    person(&setup, "answer", &[&ask_of("3"), "keep", "--revision", "1"]);
    person(&setup, "answer", &[&ask_of("2"), "drop", "--revision", "1"]);

    assert_eq!(entry_state(&setup, "2"), "dropped");
    assert_eq!(entry_state(&setup, "3"), "held");
    let shown = batch_json(&setup, &["1"]);
    assert!(shown["entries"][1]["after"][0]["met"].is_null(), "{shown}");
}

#[test]
fn a_task_that_only_follows_a_batch_issue_does_not_take_it_from_the_start() {
    let (setup, ask) = at_the_go(
        "batch-followed",
        json!({ "title": "t", "entries": three_entries() }),
    );
    let mut other = requested(42);
    other.data["hold"] = json!({ "reason": "later" });
    setup.publish(&other);
    setup.until("tasks", |rows| rows.len() == 2);
    person(&setup, "subscribe", &["1", "linear:ENG-40"]);
    person(&setup, "subscribe", &["2", "linear:ENG-41"]);

    person(&setup, "answer", &[&ask, "go", "--revision", "1"]);

    setup.until("tasks", |rows| rows.len() == 5);
    assert_eq!(batch_json(&setup, &["1"])["state"], "going");
}
