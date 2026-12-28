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
