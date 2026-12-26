use super::*;
use serde_json::Value;
use std::os::unix::fs::symlink;

const PLAN: &str = "# Plan\n- a table\n";

/// `priory ask cache.ship` from `folder`, with `--plan` for each of `plans`.
fn ask_in(setup: &Setup, folder: &Path, plans: &[&str]) -> Exit {
    let mut args = vec!["ask", "cache.ship"];
    let fields = fleet_ask(&["ship", "wait"]);
    args.push(&fields);
    for plan in plans {
        args.extend(["--plan", plan]);
    }
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(args)
        .current_dir(folder)
        .output()
        .unwrap()
}

/// A folder of `setup` that holds `plan.md`.
fn work(setup: &Setup) -> PathBuf {
    let folder = setup.dir.join("work");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("plan.md"), PLAN).unwrap();
    folder
}

/// Ask `id`, a name or a number, as `priory asks --json` lists it.
fn listed(setup: &Setup, id: impl Into<Value>) -> Value {
    let id = id.into();
    let output = setup.priory(&["asks", "--json"]);
    let asks: Value = serde_json::from_slice(&output.stdout).unwrap();
    asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no ask {id} in {asks}"))
}

#[test]
fn an_outside_ask_attaches_a_plan_beneath_its_folder_and_refuses_any_other_file() {
    let setup = Setup::new("attach-refusals");
    let folder = work(&setup);
    fs::write(folder.join("notes.md"), "notes").unwrap();
    fs::write(folder.join("big.md"), vec![b'a'; 1024 * 1024 + 1]).unwrap();
    fs::write(setup.dir.join("outside.md"), "outside").unwrap();
    symlink(folder.join("plan.md"), folder.join("link.md")).unwrap();
    let made = harness::command("mkfifo")
        .arg(folder.join("pipe.md"))
        .status()
        .unwrap();
    assert!(made.success());

    for (plans, refused) in [
        (&["link.md"][..], "it is not a regular file beneath"),
        (&["pipe.md"], "it is not a regular file beneath"),
        (&["big.md"], "it is over 1 MB"),
        (&["../outside.md"], "it is not a regular file beneath"),
        (&["gone.md"], "there is no file"),
        (
            &["plan.md", "notes.md", "big.md"],
            "plans takes at most 2 files, not 3",
        ),
    ] {
        let asked = ask_in(&setup, &folder, plans);
        let stderr = String::from_utf8_lossy(&asked.stderr);
        assert!(
            !asked.status.success() && stderr.contains(refused),
            "{plans:?}: {stderr}"
        );
    }
    assert!(setup.rows("asks").is_empty());

    let asked = ask_in(&setup, &folder, &["plan.md"]);

    assert!(asked.status.success(), "{asked:?}");
    let ask = listed(&setup, "cache.ship");
    assert_eq!(ask["approves_plan"], true, "{ask}");
    let part = &ask["plan_file"]["files"][0];
    assert_eq!(
        (&part["path"], &part["text"]),
        (
            &json!(folder.canonicalize().unwrap().join("plan.md")),
            &json!(PLAN)
        ),
        "{ask}"
    );
}

#[test]
fn an_ask_that_names_a_markdown_file_it_does_not_attach_is_stored_with_a_hint() {
    let setup = Setup::new("attach-hint");
    let fields = json!({ "title": "Approve the plan?", "text": "It is in ~/shared/plan.md.",
      "options": ["yes", "no"] });

    let asked = setup.priory(&["ask", "plan.ok", &fields.to_string()]);

    assert!(asked.status.success(), "{asked:?}");
    assert_eq!(
        String::from_utf8_lossy(&asked.stderr),
        "priory ask: the ask names ~/shared/plan.md but attaches no plan, so the person cannot open it: pass --plan ~/shared/plan.md to show it in the ask's Plan section\n"
    );
    assert_eq!(listed(&setup, "plan.ok")["approves_plan"], false);
}

#[test]
fn an_edited_plan_refuses_the_answer_and_a_comment_on_the_next_revision_reaches_deliver() {
    let mut setup = delivering("attach-deliver", "exit 0");
    setup.start();
    listening(&setup);
    let folder = work(&setup);
    assert!(ask_in(&setup, &folder, &["plan.md"]).status.success());
    fs::write(folder.join("plan.md"), "# Plan\n- a column\n").unwrap();

    let stale = setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);
    let answered = setup.priory(&[
        "answer",
        "--expected",
        "2",
        "--comment",
        "plan.md:2",
        "Why a column?",
        "--",
        "cache.ship",
        "ship",
    ]);

    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory answer: the plan of ask cache.ship changed since revision 1: read revision 2 and answer again\n"
    );
    assert!(answered.status.success(), "{answered:?}");
    delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "delivered"
    });
    let sent = &delivered(&setup)[0];
    assert_eq!(sent[..4], ["cache.ship", "2", "cache-worker", "answered"]);
    assert!(
        sent[4].starts_with("ship\n\n1 comment on the plan of revision 2.")
            && sent[4].contains("line 2:\n> - a column\n| Why a column?")
            && sent[4].ends_with("change the plan or say to the person why you kept the line."),
        "{}",
        sent[4]
    );
}

#[test]
fn a_runs_ask_attaches_its_worktrees_plan_and_a_comment_reaches_its_next_prompt() {
    let mut setup = Setup::with_workflow("attach-run", STEPS);
    fs::write(
        setup.dir.join("fake/probe"),
        format!(
            "mkdir -p .priory && printf '{}' > .priory/plan.md\n",
            PLAN.replace('\n', "\\n")
        ),
    )
    .unwrap();
    let mut asked = ask();
    asked["arguments"]["plans"] = json!([".priory/plan.md"]);
    setup.calls(&[asked]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let ask = listed(&setup, 1);
    assert_eq!(ask["plan_file"]["files"][0]["text"], PLAN, "{ask}");

    let answered = setup.priory(&[
        "answer",
        "--revision",
        "1",
        "--comment",
        ".priory/plan.md:2",
        "Why a table?",
        "1",
        "sqlite",
    ]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = &setup.typed()[1];
    assert!(
        typed.starts_with(
            "Answer to ask 1 (revision 1): sqlite\n\n1 comment on the plan of revision 1."
        ) && typed.contains(", .priory/plan.md, line 2:\n> - a table\n| Why a table?"),
        "{typed}"
    );
}

#[test]
fn another_runner_gets_an_attached_plan_with_the_asks_post() {
    let mut a = runner("attach-mirror", "a", None);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    listening(&a);
    let folder = work(&a);

    assert!(ask_in(&a, &folder, &["plan.md"]).status.success());

    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let posted = on_log(&a, "priory.ask.posted");
        if posted
            .iter()
            .any(|post| post.data["plan_file"]["files"][0]["text"] == PLAN)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no post with the plan: {posted:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_task_that_ends_saying_its_plan_waits_for_approval_leaves_a_to_do_on_the_desk() {
    let mut setup = Setup::with_workflow("attach-unseen", STEPS);
    let mut ended = result("passed");
    ended["arguments"]["summary"] =
        json!("Billing plan ready for red-zone approval\n\nThe brief ends at the plan.");
    setup.calls(&[result("ready"), ended]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let desk = setup.rows("desk");
    let todo = desk.iter().find(|row| row[1] == "todo");
    assert!(
        todo.is_some_and(|row| row.iter().any(|cell| cell
            == "Task 1 (github:owner/repo#42) ended saying a plan waits for approval, with no ask open: read its result and decide.")),
        "{desk:?}"
    );
}

/// A task asleep on a run's ask that runs `go` on `deploy` and attaches its worktree's plan.
fn asleep_on_a_command_ask_with_a_plan(name: &str) -> Setup {
    let mut setup = Setup::with_workflow(name, STEPS);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[asks.targets]\nops = \"ops\"\n",
    )
    .unwrap();
    let go = setup.dir.join("factory/ops/go");
    fs::create_dir_all(go.parent().unwrap()).unwrap();
    fs::write(
        &go,
        "#!/bin/sh\necho \"$PWD|$1|\" >> runs.log\necho deployed\n",
    )
    .unwrap();
    fs::set_permissions(&go, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        setup.dir.join("fake/probe"),
        format!(
            "mkdir -p .priory && printf '{}' > .priory/plan.md\n",
            PLAN.replace('\n', "\\n")
        ),
    )
    .unwrap();
    let mut asked = command_ask(json!({ "argv": ["./go", "now"], "target": "ops" }));
    asked["arguments"]["plans"] = json!([".priory/plan.md"]);
    setup.calls(&[asked]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup
}

/// `priory answer` to ask 1 at revision 1 with one comment on the plan's line 2.
fn answer_with_a_comment(setup: &Setup, run: bool, text: &str) -> Exit {
    let mut args = vec![
        "answer",
        "--revision",
        "1",
        "--comment",
        ".priory/plan.md:2",
        "Why a table?",
    ];
    if run {
        args.push("--run");
    }
    args.extend(["1", text]);
    setup.priory(&args)
}

#[test]
fn a_commented_answer_that_picks_a_commands_option_runs_it_once_and_the_comment_reaches_the_run() {
    let setup = asleep_on_a_command_ask_with_a_plan("attach-command");
    let ops = setup.dir.join("factory/ops");

    let refused = answer_with_a_comment(&setup, false, "deploy");
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr)
            .contains("when answered \"deploy\": answer again with --run"),
        "{refused:?}"
    );
    let answered = answer_with_a_comment(&setup, true, "deploy");

    assert!(answered.status.success(), "{answered:?}");
    assert!(
        String::from_utf8_lossy(&answered.stdout).starts_with("ask 1 answered: running"),
        "{answered:?}"
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        fs::read_to_string(ops.join("runs.log")).unwrap(),
        format!("{}|now|\n", ops.display())
    );
    let typed = &setup.typed()[1];
    assert!(
        typed.contains("which ran [\"./go\",\"now\"]") && typed.contains("| Why a table?"),
        "{typed}"
    );
}

#[test]
fn a_commented_answer_in_the_persons_own_words_runs_no_command_and_the_comment_reaches_the_run() {
    let setup = asleep_on_a_command_ask_with_a_plan("attach-written");

    let answered = answer_with_a_comment(&setup, true, "deploy tomorrow instead");

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        !setup.dir.join("factory/ops/runs.log").exists(),
        "no command ran"
    );
    let typed = &setup.typed()[1];
    assert!(
        typed.contains("deploy tomorrow instead") && typed.contains("| Why a table?"),
        "{typed}"
    );
}
