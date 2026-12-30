//! A start makes its task's worktree on a thread, and a later pass picks it up. Each test holds the
//! fake git in `worktree add`, after git made the worktree in its own folder, until it releases
//! `git-hold-worktree`.

use super::give_held::{KEY, give_to_b};
use super::*;

const HOLD: &str = "git-hold-worktree";

/// How many `worktree add` calls the fake git holds or held.
fn held(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("fake/git-worktree-held"))
        .map_or(0, |held| held.lines().count())
}

#[track_caller]
fn until_held(setup: &Setup, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while held(setup) < count {
        assert!(
            Instant::now() < deadline,
            "git held {} of {count} worktree adds: {}",
            held(setup),
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The runs of task `task`.
fn runs_of(setup: &Setup, task: &str) -> usize {
    with(&setup.rows("runs"), 1, task)
}

fn worktree(setup: &Setup, task: &str) -> PathBuf {
    setup.dir.join("home/worktrees/owner/repo").join(task)
}

/// Asserts that task `task`'s worktree is whole, on its branch.
#[track_caller]
fn whole(setup: &Setup, task: &str) {
    let path = worktree(setup, task);
    assert_eq!(
        fs::read_to_string(path.join("README.md")).unwrap(),
        "demo\n"
    );
    assert_eq!(
        run_git(&path, &["branch", "--show-current"]),
        format!("priory/{task}\n")
    );
}

#[test]
fn held_starts_the_pass_reads_messages_while_a_worktree_is_made_and_the_task_starts_once() {
    let mut setup = Setup::new("held-once");
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);

    setup.publish(&requested(2));
    let tasks = setup.until("tasks", |rows| rows.len() == 2);

    assert_eq!(tasks[0][7], "makes its worktree", "{tasks:?}");
    assert!(setup.rows("runs").is_empty());
    until_held(&setup, 2);
    setup.release(HOLD);
    setup.until("runs", |rows| rows.len() == 2);
    settled(&setup);
    assert_eq!([runs_of(&setup, "1"), runs_of(&setup, "2")], [1, 1]);
    assert_eq!(held(&setup), 2, "each worktree is made once");
    whole(&setup, "1");
    whole(&setup, "2");
}

#[test]
fn held_starts_a_stop_after_git_made_the_worktree_makes_it_again_with_its_setup() {
    let mut setup = Setup::new("held-crash");
    setup.recipes(r#"setup = { shell = "echo ran >> $FAKE_DIR/set-up" }"#);
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);
    assert!(
        worktree(&setup, "1").join("README.md").exists(),
        "git made the worktree in its own folder"
    );

    // The daemon stops before a pass records the worktree and the setup it owes.
    setup.crash();
    setup.start();
    until_held(&setup, 2);
    setup.release(HOLD);

    setup.until("runs", |rows| rows.len() == 1);
    settled(&setup);
    assert_eq!(runs_of(&setup, "1"), 1);
    whole(&setup, "1");
    let ran = fs::read_to_string(setup.dir.join("fake/set-up")).unwrap_or_default();
    assert_eq!(
        ran, "ran\n",
        "the setup ran once, on the worktree made again"
    );
    let clone = setup.dir.join("home/repos/owner/repo");
    run_git(&clone, &["worktree", "prune"]);
    let listed = run_git(&clone, &["worktree", "list", "--porcelain"]);
    assert!(
        listed.contains(&format!(
            "worktree {}\n",
            fs::canonicalize(worktree(&setup, "1")).unwrap().display()
        )),
        "git's entry names the worktree's own folder: {listed}"
    );
}

#[test]
fn held_starts_a_start_waits_while_its_repository_is_cloned_so_the_disk_shows_the_clone() {
    let mut setup = Setup::new("held-clone");
    setup.hold("git-hold-clone");
    setup.publish(&requested(1));
    setup.publish(&requested(2));
    setup.start();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup.dir.join("fake/git-clone-held").exists() {
        assert!(Instant::now() < deadline, "git never cloned owner/repo");
        std::thread::sleep(Duration::from_millis(20));
    }

    let reason = "waits for room: owner/repo is being cloned, so its size is not known yet";
    let tasks = setup.until("tasks", |rows| rows.len() == 2 && rows[1][7] == reason);
    assert_eq!(tasks[0][7], "makes its worktree", "{tasks:?}");
    setup.release("git-hold-clone");

    setup.until("runs", |rows| rows.len() == 2);
    whole(&setup, "1");
    whole(&setup, "2");
}

#[test]
fn held_starts_a_cancel_while_a_worktree_is_made_starts_no_run() {
    let mut setup = Setup::new("held-cancel");
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);

    person(&setup, "cancel", &["1"]);
    setup.until("tasks", |rows| rows[0][4] == "dropped");
    setup.release(HOLD);
    setup.publish(&requested(2));

    setup.until("runs", |rows| with(rows, 1, "2") == 1);
    settled(&setup);
    assert_eq!(runs_of(&setup, "1"), 0);
    assert_eq!(setup.rows("tasks")[0][4], "dropped");
}

#[test]
fn held_starts_a_give_while_a_worktree_is_made_starts_no_run_on_the_old_runner() {
    let mut a = runner("held-give", "a", None);
    let mut b = runner("held-give", "b", Some(&a));
    b.memory(0);
    a.hold(HOLD);
    a.publish(&requested(1));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    until_held(&a, 1);
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    b.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "priory.runner.alive" && row[2] == "b")
    });

    give_to_b(&b);
    a.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "dropped"));
    a.release(HOLD);
    let path = a.dir.join("home/worktrees/owner/repo");
    let deadline = Instant::now() + Duration::from_secs(60);
    while fs::read_dir(&path).map_or(0, |dir| dir.count()) == 0 {
        assert!(Instant::now() < deadline, "a never finished its worktree");
        std::thread::sleep(Duration::from_millis(20));
    }

    settled(&a);
    assert!(a.rows("runs").is_empty(), "{:?}", a.rows("runs"));
    b.until_own_tasks(|rows| rows.iter().any(|row| row[1] == KEY && row[4] == "queued"));
}

#[test]
fn held_starts_a_worktree_being_made_holds_its_agents_shared_session() {
    let mut setup = shared("held-shared");
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.publish(&requested(2));
    setup.start();
    until_held(&setup, 1);

    let reason = "waits for agent implementer: its shared session serves task 1";
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][7] == reason);
    assert_eq!(held(&setup), 1, "task 2 makes no worktree");
    setup.release(HOLD);
    setup.until("runs", |rows| rows.len() == 1);
    assert_eq!(runs_of(&setup, "2"), 0);
}

#[test]
fn held_starts_a_worktree_being_made_counts_against_max_running() {
    let mut setup = Setup::new("held-max");
    let trigger = format!("{TRIGGER}max_running = 1\n");
    fs::write(setup.dir.join("factory/triggers/agent-label.toml"), trigger).unwrap();
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.publish(&requested(2));
    setup.start();
    until_held(&setup, 1);

    let waits = "waits for its trigger: 1 of 1 running";
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][7] == waits);
    setup.release(HOLD);
    setup.until("runs", |rows| rows.len() == 1);
    settled(&setup);

    assert_eq!(setup.rows("tasks")[1][7], waits);
    assert_eq!([runs_of(&setup, "1"), runs_of(&setup, "2")], [1, 0]);
    assert_eq!(held(&setup), 1);
}

#[test]
fn held_starts_a_worktree_being_made_holds_the_memory_its_run_needs_from_a_grant() {
    let mut setup = Setup::new("held-memory");
    let agent = AGENT.replacen("+++\n", "+++\nmemory = \"40GB\"\n", 1);
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);

    let mut grant = acquire(&setup, "40", "true");
    let rows = setup.until("memory", |rows| rows.len() == 1);

    assert_eq!(rows[0][2], "waiting", "{rows:?}");
    setup.release(HOLD);
    setup.until("runs", |rows| rows.len() == 1);
    assert_eq!(setup.rows("memory")[0][2], "waiting");
    grant.kill().unwrap();
    grant.wait().unwrap();
}

#[test]
fn held_starts_a_failed_worktree_blocks_its_task_with_gits_words() {
    let mut setup = Setup::new("held-failed");
    setup.hold(HOLD);
    setup.hold("git-fail-worktree");
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);
    assert_eq!(setup.rows("tasks")[0][7], "makes its worktree");

    setup.release(HOLD);

    let tasks = setup.until("tasks", |rows| rows[0][4] == "blocked");
    assert!(
        tasks[0][7].contains("worktree")
            && tasks[0][7].ends_with("fatal: no room for the worktree"),
        "{tasks:?}"
    );
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn held_starts_two_worktrees_made_at_once_on_one_clone_both_start() {
    let mut setup = Setup::new("held-two");
    setup.cloned();
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.publish(&requested(2));
    setup.start();

    until_held(&setup, 2);
    setup.release(HOLD);

    setup.until("runs", |rows| rows.len() == 2);
    whole(&setup, "1");
    whole(&setup, "2");
}

/// The rows of `starts`.
fn start_rows(setup: &Setup) -> i64 {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.query_row("SELECT COUNT(*) FROM starts", [], |row| row.get(0))
        .unwrap()
}

#[track_caller]
fn until_cloning(setup: &Setup) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup.dir.join("fake/git-clone-held").exists() {
        assert!(Instant::now() < deadline, "git never cloned owner/repo");
        std::thread::sleep(Duration::from_millis(20));
    }
}

const CLONING: &str = "waits for room: owner/repo is being cloned, so its size is not known yet";

#[test]
fn held_starts_the_pass_reads_messages_while_a_first_clone_is_held_for_two_tasks() {
    let mut setup = Setup::new("held-clone-read");
    setup.hold("git-hold-clone");
    setup.publish(&requested(1));
    setup.publish(&requested(2));
    setup.start();
    until_cloning(&setup);
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][7] == CLONING);

    setup.publish(&requested(3));

    let tasks = setup.until("tasks", |rows| rows.len() == 3);
    assert_eq!(tasks[0][7], "makes its worktree", "{tasks:?}");
    setup.release("git-hold-clone");
    setup.until("runs", |rows| rows.len() == 3);
}

#[test]
fn held_starts_a_failed_first_clone_blocks_its_task_and_the_other_makes_its_own() {
    let mut setup = Setup::new("held-clone-fail");
    setup.hold("git-hold-clone");
    setup.hold("git-fail-clone");
    setup.publish(&requested(1));
    setup.publish(&requested(2));
    setup.start();
    until_cloning(&setup);
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][7] == CLONING);

    setup.release("git-hold-clone");

    // The fake fails only the clone it held, so the second task's own clone works.
    setup.until("runs", |rows| with(rows, 1, "2") == 1);
    let tasks = setup.rows("tasks");
    assert_eq!(tasks[0][4], "blocked", "{tasks:?}");
    assert!(
        tasks[0][7].ends_with("fatal: the clone failed"),
        "{tasks:?}"
    );
    assert_eq!(runs_of(&setup, "1"), 0);
}

#[test]
fn held_starts_a_row_from_before_a_rollback_keeps_the_work_a_run_did_in_its_folder() {
    let mut setup = Setup::new("held-rollback");
    setup.publish(&requested(1));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    settled(&setup);
    let path = worktree(&setup, "1");
    fs::write(path.join("work.txt"), "uncommitted").unwrap();
    setup.crash();
    // The row a release before it left, which it ran the task after.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO starts (task, agent, new, repo, folder)
         VALUES (1, 'implementer', 1, 'owner/repo', '1')",
        [],
    )
    .unwrap();
    drop(db);

    setup.start();
    let deadline = Instant::now() + Duration::from_secs(60);
    while start_rows(&setup) > 0 {
        assert!(Instant::now() < deadline, "the row stayed");
        std::thread::sleep(Duration::from_millis(50));
    }

    assert_eq!(
        fs::read_to_string(path.join("work.txt")).unwrap(),
        "uncommitted"
    );
    assert_eq!(
        run_git(&path, &["branch", "--show-current"]),
        "priory/1\n",
        "the branch stays"
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    assert!(
        log.contains("keeps worktree 1 of task 1: a run used it"),
        "{log}"
    );
}

#[test]
fn held_starts_git_a_stopped_daemon_left_running_keeps_the_row_until_it_ends() {
    let mut setup = Setup::new("held-left-running");
    setup.recipes(r#"setup = { shell = "echo ran >> $FAKE_DIR/set-up" }"#);
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);
    setup.crash();
    // Stands for the checkout git of the stopped daemon's add, which still writes the folder.
    let mut git = harness::command("sleep")
        .arg("600")
        .current_dir(worktree(&setup, "1"))
        .spawn()
        .unwrap();

    setup.start();
    let reason = "makes its worktree again once the last daemon's git ends: a process runs in it";
    let tasks = setup.until("tasks", |rows| rows[0][7].starts_with(reason));
    git.kill().unwrap();
    git.wait().unwrap();

    assert_eq!(tasks[0][4], "queued", "{tasks:?}");
    assert_eq!(start_rows(&setup), 1, "the row stays");
    assert!(worktree(&setup, "1").join("README.md").exists());
    until_held(&setup, 2);
    setup.release(HOLD);
    setup.until("runs", |rows| rows.len() == 1);
    settled(&setup);
    let ran = fs::read_to_string(setup.dir.join("fake/set-up")).unwrap_or_default();
    assert_eq!(
        ran, "ran\n",
        "the setup ran once, on the worktree made again"
    );
}

/// Waits until no row of `starts` is left.
#[track_caller]
fn until_no_start_rows(setup: &Setup) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while start_rows(setup) > 0 {
        assert!(Instant::now() < deadline, "the row stayed");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn held_starts_a_commit_made_on_a_detached_head_while_the_daemon_is_down_blocks_its_task() {
    let mut setup = Setup::new("held-detached");
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);
    setup.crash();
    let path = worktree(&setup, "1");
    run_git(&path, &["checkout", "-q", "--detach"]);
    fs::write(path.join("mine.txt"), "a person's work").unwrap();
    run_git(&path, &["add", "."]);
    let who = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
    run_git(&path, &[&who[..], &["commit", "-q", "-m", "mine"]].concat());
    let commit = run_git(&path, &["rev-parse", "HEAD"]);

    setup.start();

    let tasks = setup.until("tasks", |rows| rows[0][4] == "blocked");
    assert!(
        tasks[0][7].contains("its HEAD is a commit that no other ref holds")
            && tasks[0][7].contains("priory resume 1"),
        "{tasks:?}"
    );
    assert_eq!(run_git(&path, &["rev-parse", "HEAD"]), commit);
    assert!(path.join("mine.txt").exists());
    setup.release(HOLD);
    settled(&setup);
    assert!(setup.rows("runs").is_empty());
    assert_eq!(held(&setup), 1, "no start made it again");
}

#[test]
fn held_starts_a_folder_that_stays_while_its_task_is_held_blocks_the_task_once_released() {
    let mut setup = Setup::new("held-hold");
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);
    let held = setup.priory(&["hold", "1", "--reason", "later"]);
    assert!(held.status.success(), "{held:?}");
    setup.until("tasks", |rows| rows[0][4] == "held");
    setup.crash();
    let path = worktree(&setup, "1");
    run_git(&path, &["checkout", "-q", "--detach"]);
    fs::write(path.join("mine.txt"), "a person's work").unwrap();
    run_git(&path, &["add", "."]);
    let who = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
    run_git(&path, &[&who[..], &["commit", "-q", "-m", "mine"]].concat());
    let commit = run_git(&path, &["rev-parse", "HEAD"]);

    setup.start();
    settled(&setup);
    let released = setup.priory(&["release", "1"]);
    assert!(released.status.success(), "{released:?}");

    let tasks = setup.until("tasks", |rows| {
        rows[0][4] != "queued" && rows[0][4] != "held"
    });
    setup.release(HOLD);
    settled(&setup);
    assert_eq!(tasks[0][4], "blocked", "{tasks:?}");
    assert!(
        tasks[0][7].contains("its HEAD is a commit that no other ref holds"),
        "{tasks:?}"
    );
    assert!(setup.rows("runs").is_empty());
    assert_eq!(run_git(&path, &["rev-parse", "HEAD"]), commit);
}

#[test]
fn held_starts_a_half_made_folder_that_cannot_go_to_the_trash_blocks_its_task() {
    let mut setup = Setup::new("held-other-disk");
    setup.recipes(r#"setup = { shell = "echo ran >> $FAKE_DIR/set-up" }"#);
    let other = PathBuf::from(format!("/dev/shm/priory-held-{}", std::process::id()));
    fs::create_dir_all(&other).unwrap();
    fs::create_dir_all(setup.dir.join("home")).unwrap();
    std::os::unix::fs::symlink(&other, setup.dir.join("home/worktrees")).unwrap();
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);
    setup.crash();
    setup.release(HOLD);

    setup.start();

    let tasks = setup.until("tasks", |rows| rows[0][4] == "blocked");
    settled(&setup);
    let _ = fs::remove_dir_all(&other);
    assert!(
        tasks[0][7].contains("could not be removed or moved aside"),
        "{tasks:?}"
    );
    assert!(setup.rows("runs").is_empty());
    assert!(!setup.dir.join("fake/set-up").exists());
}

#[test]
fn held_starts_a_task_that_ended_while_a_process_kept_its_worktree_keeps_its_reason_and_its_row() {
    let mut setup = Setup::new("held-ended");
    setup.recipes(r#"setup = { shell = "echo ran >> $FAKE_DIR/set-up" }"#);
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE tasks SET state = 'dropped', reason = 'a person cancelled it'",
        [],
    )
    .unwrap();
    drop(db);
    // Stands for the checkout git of the stopped daemon's add, which still writes the folder.
    let mut git = harness::command("sleep")
        .arg("600")
        .current_dir(worktree(&setup, "1"))
        .spawn()
        .unwrap();

    setup.start();
    let log = setup.dir.join("daemon.log");
    let deadline = Instant::now() + Duration::from_secs(60);
    let kept = "keeps worktree 1 of task 1, which ended, until a revive judges it again";
    while !fs::read_to_string(&log).unwrap_or_default().contains(kept) {
        assert!(
            Instant::now() < deadline,
            "the daemon never judged the folder"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let tasks = setup.rows("tasks");
    assert_eq!(
        (tasks[0][4].as_str(), tasks[0][7].as_str()),
        ("dropped", "a person cancelled it")
    );
    assert_eq!(start_rows(&setup), 1, "the folder stays, so the row stays");
    git.kill().unwrap();
    git.wait().unwrap();

    setup.priory(&["revive", "1"]);
    until_held(&setup, 2);
    setup.release(HOLD);
    setup.until("runs", |rows| rows.len() == 1);
    settled(&setup);
    whole(&setup, "1");
    let ran = fs::read_to_string(setup.dir.join("fake/set-up")).unwrap_or_default();
    assert_eq!(ran, "ran\n", "the setup ran on the worktree made again");
}

#[test]
fn held_starts_a_task_revived_after_it_ended_while_its_worktree_was_made_makes_it_again() {
    let mut setup = Setup::new("held-revived");
    setup.recipes(r#"setup = { shell = "echo ran >> $FAKE_DIR/set-up" }"#);
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE tasks SET state = 'dropped'", [])
        .unwrap();
    drop(db);
    setup.start();
    until_no_start_rows(&setup);

    setup.priory(&["revive", "1"]);
    until_held(&setup, 2);
    setup.release(HOLD);

    setup.until("runs", |rows| rows.len() == 1);
    settled(&setup);
    whole(&setup, "1");
    let ran = fs::read_to_string(setup.dir.join("fake/set-up")).unwrap_or_default();
    assert_eq!(ran, "ran\n", "the setup ran on the worktree made again");
}

#[test]
fn held_starts_an_ended_tasks_kept_row_holds_no_room_of_its_trigger() {
    let mut setup = Setup::new("held-starts-kept-row-room");
    let trigger = format!("{TRIGGER}max_running = 1\n");
    fs::write(setup.dir.join("factory/triggers/agent-label.toml"), trigger).unwrap();
    setup.hold(HOLD);
    setup.publish(&requested(1));
    setup.start();
    until_held(&setup, 1);
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE tasks SET state = 'dropped', reason = 'a person cancelled it'",
        [],
    )
    .unwrap();
    let mut busy = harness::command("sleep")
        .arg("600")
        .current_dir(worktree(&setup, "1"))
        .spawn()
        .unwrap();
    setup.start();
    let log = setup.dir.join("daemon.log");
    let deadline = Instant::now() + Duration::from_secs(60);
    while !fs::read_to_string(&log)
        .unwrap_or_default()
        .contains("keeps worktree 1 of task 1")
    {
        assert!(Instant::now() < deadline, "the row was not kept");
        std::thread::sleep(Duration::from_millis(50));
    }
    busy.kill().unwrap();
    busy.wait().unwrap();
    setup.release(HOLD);

    setup.publish(&requested(2));

    let deadline = Instant::now() + Duration::from_secs(60);
    while runs_of(&setup, "2") == 0 {
        assert!(Instant::now() < deadline, "{:?}", setup.rows("tasks"));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        start_rows(&setup),
        1,
        "the ended task's row stays for a revive"
    );
}
