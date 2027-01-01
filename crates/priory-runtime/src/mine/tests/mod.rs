use super::*;

mod fixtures;
mod phases;

fn added(new_start: usize, lines: &[&str]) -> diff::Hunk {
    diff::Hunk {
        old_start: 3,
        old_len: 0,
        new_start,
        new_len: lines.len(),
        added: lines.iter().map(|line| (*line).to_owned()).collect(),
    }
}

#[test]
fn an_added_hunk_keeps_only_its_lines_inside_a_test_region() {
    let hunk = added(
        4,
        &["", "pub fn two() {}", "", "#[cfg(test)]", "mod tests {}"],
    );

    let part = test_part(&hunk, &|line| line >= 7).unwrap();

    assert_eq!(part, added(7, &["#[cfg(test)]", "mod tests {}"]));
    assert_eq!(test_part(&hunk, &|_| true), Some(hunk.clone()));
    assert_eq!(test_part(&hunk, &|_| false), None);
    let changed = diff::Hunk { old_len: 1, ..hunk };
    assert_eq!(test_part(&changed, &|line| line >= 7), None);
}

/// A new git repository in a fresh folder outside every work tree.
struct Repo {
    dir: PathBuf,
    repo: PathBuf,
}

fn repo(name: &str) -> Repo {
    let dir = std::env::temp_dir().join(format!("priory-mine-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let repo = dir.join("repo");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-q"]);
    Repo { dir, repo }
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Writes each file, or removes it for None, and commits them. Returns the commit's SHA.
fn commit(repo: &Path, files: &[(&str, Option<&str>)], subject: &str) -> String {
    for (path, text) in files {
        let path = repo.join(path);
        let _ = fs::remove_file(&path);
        if let Some(text) = text {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }
    run_git(repo, &["add", "-A"]);
    run_git(repo, &["commit", "-qm", subject]);
    run_git(repo, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn miner(repo: &Repo) -> Miner {
    Miner {
        repo: repo.repo.clone(),
        work: repo.dir.join("state/work"),
        target: repo.dir.join("state/target"),
        state: repo.dir.join("state"),
        began: crate::clock::stopwatch(),
        limit: Duration::from_secs(240),
        tries: 3,
        runs: 1,
        stop: Arc::new(AtomicBool::new(false)),
        worked: AtomicBool::new(false),
        held: Default::default(),
    }
}

/// The verdict of a run that settled the commit.
fn settled(mined: Result<Mined, String>) -> Result<Found, String> {
    match mined.unwrap() {
        Mined::Case { found, .. } => Ok(found),
        Mined::Not { why, .. } => Err(why),
        again => panic!("not settled: {again:?}"),
    }
}

const MANIFEST: &str = "[package]\nname = \"tiny\"\nedition = \"2021\"\n\n[workspace]\n";
const ONE: &str = "pub fn one() -> u32 {\n    1\n}\n";

/// A first commit of the `tiny` crate.
fn start(repo: &Repo) -> String {
    commit(
        &repo.repo,
        &[("Cargo.toml", Some(MANIFEST)), ("src/lib.rs", Some(ONE))],
        "Start",
    )
}

#[test]
fn a_folder_the_miner_did_not_make_is_never_checked_out_or_cleaned() {
    let repo = repo("foreign");
    commit(&repo.repo, &[("a.txt", Some("one\n"))], "Start");
    let second = commit(&repo.repo, &[("a.txt", Some("two\n"))], "Change");
    fs::write(repo.repo.join("a.txt"), "edited\n").unwrap();
    fs::write(repo.repo.join("notes.txt"), "kept\n").unwrap();
    let miner = Miner {
        work: repo.repo.clone(),
        ..miner(&repo)
    };

    let mined = miner.mine(&second);

    assert!(
        mined
            .as_ref()
            .is_err_and(|error| error.contains("not a worktree priory cases mine made")),
        "{mined:?}"
    );
    assert_eq!(
        fs::read_to_string(repo.repo.join("a.txt")).unwrap(),
        "edited\n"
    );
    assert!(repo.repo.join("notes.txt").exists());
}

#[test]
fn the_miners_own_worktree_loses_the_files_git_ignores_between_commits() {
    let repo = repo("ignored");
    commit(&repo.repo, &[(".gitignore", Some("junk/\n"))], "Start");
    let second = commit(&repo.repo, &[("a.txt", Some("one\n"))], "Add a");
    let third = commit(&repo.repo, &[("a.txt", Some("two\n"))], "Change a");
    let miner = miner(&repo);
    assert_eq!(
        settled(miner.mine(&second)),
        Err("adds no Rust test".to_owned())
    );
    fs::create_dir_all(miner.work.join("junk")).unwrap();
    fs::write(miner.work.join("junk/left"), "by a test\n").unwrap();

    miner.checkout(&third, &BTreeSet::new()).unwrap();

    assert!(!miner.work.join("junk").exists());
}

#[test]
fn the_log_worktree_and_target_stay_out_of_the_bank() {
    let repo = repo("bank");
    let bank = repo.dir.join("bank");
    fs::create_dir_all(&bank).unwrap();

    for inside in [
        bank.join("mined.jsonl"),
        bank.join("deep/.work"),
        bank.clone(),
    ] {
        let refused = outside(&bank, &[&inside]);
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.contains("inside the case bank")),
            "{inside:?}: {refused:?}"
        );
    }
    assert_eq!(outside(&bank, &[&repo.dir.join("state/work")]), Ok(()));
}

#[test]
fn the_miner_runs_no_hook_of_the_repository() {
    let repo = repo("hooks");
    let ran = repo.dir.join("hook-ran");
    let hooks = repo.dir.join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    fs::write(&hook, format!("#!/bin/sh\ntouch {}\n", ran.display())).unwrap();
    fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    run_git(
        &repo.repo,
        &["config", "core.hooksPath", &hooks.to_string_lossy()],
    );
    commit(&repo.repo, &[("a.txt", Some("one\n"))], "Start");
    let second = commit(&repo.repo, &[("a.txt", Some("two\n"))], "Change");

    assert_eq!(
        settled(miner(&repo).mine(&second)),
        Err("adds no Rust test".to_owned())
    );

    assert!(!ran.exists());
}

#[test]
fn diff_settings_and_odd_file_names_hide_no_test() {
    let repo = repo("settings");
    run_git(&repo.repo, &["config", "diff.noprefix", "true"]);
    run_git(&repo.repo, &["config", "diff.external", "true"]);
    let parent = start(&repo);
    let test =
        |name: &str| format!("#[test]\nfn {name}() {{\n    assert_eq!(tiny::one(), 1);\n}}\n");
    let accented = test("an_accented_file_works");
    let spaced = test("a_spaced_file_works");
    let inline =
        format!("{ONE}\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn inline_works() {{}}\n}}\n");
    let commit = commit(
        &repo.repo,
        &[
            ("tests/é.rs", Some(&accented)),
            ("tests/a b.rs", Some(&spaced)),
            ("src/lib.rs", Some(&inline)),
        ],
        "Add tests",
    );

    let selection = miner(&repo).select(&parent, &commit).unwrap();

    let mut names: Vec<&str> = selection
        .targets
        .iter()
        .flat_map(|target| target.names.iter().map(String::as_str))
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "a_spaced_file_works",
            "an_accented_file_works",
            "inline_works"
        ]
    );
}

#[test]
fn a_commit_is_resolved_to_its_full_sha_in_the_repository() {
    let repo = repo("resolve");
    commit(&repo.repo, &[("a.txt", Some("one\n"))], "Start");
    let second = commit(&repo.repo, &[("a.txt", Some("two\n"))], "Change");
    let miner = miner(&repo);

    assert_eq!(miner.resolve(&second[..8]), Ok(second.clone()));
    assert_eq!(miner.resolve("HEAD"), Ok(second.clone()));
    assert!(miner.resolve("0123456789abcdef0123456789").is_err());
    assert!(miner.resolve("--all").is_err());
}

#[test]
fn a_symlink_of_the_parent_is_never_written_through() {
    let test = "#[test]\nfn a_is_one() {\n    assert_eq!(tiny::one(), 1);\n}\n";
    // A link at the test file's own path is removed, so the case stands.
    let repo = repo("symlink");
    let outside = repo.dir.join("outside.rs");
    fs::write(&outside, "// outside\n").unwrap();
    start(&repo);
    fs::create_dir_all(repo.repo.join("tests")).unwrap();
    std::os::unix::fs::symlink(&outside, repo.repo.join("tests/a.rs")).unwrap();
    commit(&repo.repo, &[], "Link a test file outside");
    let file = commit(&repo.repo, &[("tests/a.rs", Some(test))], "Make it a test");
    // A link on a folder of the way refuses the commit.
    let other = self::repo("symlink-folder");
    let folder = other.dir.join("outside");
    fs::create_dir_all(&folder).unwrap();
    start(&other);
    std::os::unix::fs::symlink(&folder, other.repo.join("tests")).unwrap();
    commit(&other.repo, &[], "Link the tests folder outside");
    fs::remove_file(other.repo.join("tests")).unwrap();
    let linked = commit(
        &other.repo,
        &[("tests/b.rs", Some(test))],
        "Test in a real folder",
    );

    let through_file = settled(miner(&repo).mine(&file));
    let through_folder = settled(miner(&other).mine(&linked));

    assert_eq!(fs::read_to_string(&outside).unwrap(), "// outside\n");
    assert_eq!(through_file, Err("passes on the parent".to_owned()));
    assert!(fs::read_dir(&folder).unwrap().next().is_none());
    assert_eq!(
        through_folder,
        Err("a symlink on the parent's path to a hidden file".to_owned())
    );
}

#[test]
fn a_test_that_needs_a_new_fixture_is_a_case_only_with_the_fixture() {
    let repo = repo("fixture");
    start(&repo);
    let reads = |name: &str, file: &str, text: &str| {
        format!(
            "#[test]\nfn {name}() {{\n    let path = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/tests/{file}\");\n    assert_eq!(std::fs::read_to_string(path).unwrap(), \"{text}\");\n    assert_eq!(tiny::one(), {text});\n}}\n"
        )
    };
    let only = commit(
        &repo.repo,
        &[
            (
                "tests/fixture.rs",
                Some(&reads("the_fixture_is_one", "one.txt", "1")),
            ),
            ("tests/one.txt", Some("1")),
        ],
        "Test with a fixture",
    );
    let two = "pub fn one() -> u32 {\n    2\n}\n";
    let changed = commit(
        &repo.repo,
        &[
            ("src/lib.rs", Some(two)),
            (
                "tests/two.rs",
                Some(&reads("the_fixture_is_two", "two.txt", "2")),
            ),
            ("tests/two.txt", Some("2")),
        ],
        "Make one two, with a fixture",
    );
    let miner = miner(&repo);

    assert_eq!(
        settled(miner.mine(&only)),
        Err("passes on the parent".to_owned())
    );
    let found = settled(miner.mine(&changed)).unwrap();
    assert_eq!(found.kind, "fails");
    let patch = String::from_utf8_lossy(&found.patch);
    assert!(patch.contains("b/tests/two.txt"), "{patch}");
    assert!(!patch.contains("src/lib.rs"), "{patch}");
}

/// Whether the process `pid` still runs: a zombie has ended.
fn alive(pid: &str) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(") ")
            .is_some_and(|(_, rest)| !rest.starts_with('Z'))
    })
}

#[test]
fn a_stopped_miner_kills_cargo_and_the_tests_it_runs() {
    let repo = repo("stop");
    start(&repo);
    let pid = repo.dir.join("test.pid");
    let slow = format!(
        "#[test]\nfn waits_for_the_stop() {{\n    std::fs::write({:?}, std::process::id().to_string()).unwrap();\n    std::thread::sleep(std::time::Duration::from_secs(300));\n}}\n",
        pid.display().to_string()
    );
    let commit = commit(
        &repo.repo,
        &[("tests/slow.rs", Some(&slow))],
        "Add a slow test",
    );
    let miner = miner(&repo);
    let stop = miner.stop.clone();
    let mining = crate::clock::spawn(move || miner.mine(&commit));
    let deadline = crate::clock::stopwatch() + Duration::from_secs(180);
    while !pid.exists() {
        assert!(
            crate::clock::stopwatch() < deadline,
            "the slow test never started"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(200));
    let pid = fs::read_to_string(&pid).unwrap();

    stop.store(true, Ordering::SeqCst);

    let deadline = crate::clock::stopwatch() + Duration::from_secs(20);
    while alive(&pid) && crate::clock::stopwatch() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    if alive(&pid) {
        let _ = Command::new("kill").args(["-KILL", &pid]).status();
        panic!("the test outlived the stop");
    }
    let mined = mining.join().unwrap();
    assert!(mined.is_err_and(|error| error.contains("stopped")));
}

/// The variables `command` removes from the environment it inherits.
fn removed(command: &Command) -> Vec<String> {
    command
        .get_envs()
        .filter(|(_, value)| value.is_none())
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn git_and_cargo_take_no_repository_from_the_environment() {
    let repo = repo("environment");
    let target = Target {
        package: "tiny".to_owned(),
        flags: vec!["--lib".to_owned()],
        names: vec!["a".to_owned()],
    };

    for command in [
        crate::runtime::git(&repo.repo),
        crate::runtime::gh(),
        miner(&repo).cargo("commit", &target, false),
    ] {
        let removed = removed(&command);
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
        ] {
            assert!(
                removed.iter().any(|gone| gone == name),
                "{name}: {removed:?}"
            );
        }
    }
}

#[test]
fn a_fixture_reaches_the_patch_with_its_mode_its_link_and_its_bytes() {
    let repo = repo("fixture-shapes");
    start(&repo);
    commit(
        &repo.repo,
        &[(".gitignore", Some("ignored.txt\n"))],
        "Ignore",
    );
    fs::create_dir_all(repo.repo.join("tests")).unwrap();
    fs::write(repo.repo.join("tests/run.sh"), "#!/bin/sh\necho ran\n").unwrap();
    fs::set_permissions(
        repo.repo.join("tests/run.sh"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    fs::write(repo.repo.join("tests/ignored.txt"), "kept\n").unwrap();
    fs::write(repo.repo.join("tests/latin.txt"), b"caf\xe9\n").unwrap();
    std::os::unix::fs::symlink("latin.txt", repo.repo.join("tests/link.txt")).unwrap();
    run_git(&repo.repo, &["add", "-f", "tests"]);
    let two = "pub fn one() -> u32 {\n    2\n}\n";
    let test = "#[test]\nfn one_is_two() {\n    assert_eq!(tiny::one(), 2);\n}\n";
    let commit = commit(
        &repo.repo,
        &[("src/lib.rs", Some(two)), ("tests/two.rs", Some(test))],
        "Make one two, with fixtures",
    );
    let parent = run_git(&repo.repo, &["rev-parse", &format!("{commit}^")]);
    let check = repo.dir.join("check");
    run_git(
        &repo.repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            &check.to_string_lossy(),
            parent.trim(),
        ],
    );

    let found = settled(miner(&repo).mine(&commit)).unwrap();

    fs::write(repo.dir.join("hidden.patch"), &found.patch).unwrap();
    run_git(
        &check,
        &[
            "apply",
            "--index",
            &repo.dir.join("hidden.patch").to_string_lossy(),
        ],
    );
    let left = run_git(
        &check,
        &["diff", "--cached", "--name-only", &commit, "--", "tests"],
    );
    assert_eq!(
        left, "",
        "the patch leaves these tests files unlike the commit"
    );
}

#[test]
fn a_repository_named_by_a_subfolder_hides_the_tests_of_every_folder() {
    let repo = repo("subfolder");
    let parent = start(&repo);
    fs::create_dir_all(repo.repo.join("docs")).unwrap();
    let test = "#[test]\nfn one_is_one() {\n    assert_eq!(tiny::one(), 1);\n}\n";
    let commit = commit(
        &repo.repo,
        &[("docs/x.md", Some("x\n")), ("tests/one.rs", Some(test))],
        "Add a test",
    );
    let miner = Miner {
        repo: repo.repo.join("docs"),
        ..miner(&repo)
    };

    let selection = miner.select(&parent, &commit).unwrap();

    assert_eq!(selection.targets.len(), 1);
    assert_eq!(selection.targets[0].names, ["one_is_one"]);
}

#[test]
fn a_commit_git_cannot_read_is_a_fault_and_not_a_verdict() {
    let repo = repo("no-commit");
    start(&repo);

    let mined = miner(&repo).mine("0123456789abcdef0123456789abcdef01234567");

    assert!(mined.is_err(), "{mined:?}");
}

#[test]
fn a_leftover_parent_folder_does_not_get_past_the_bank_check() {
    let repo = repo("dot-dot");
    let bank = repo.dir.join("bank");
    fs::create_dir_all(&bank).unwrap();
    let sneaky = repo.dir.join("missing/../bank/inside");

    assert!(outside(&bank, &[&sneaky]).is_err());
    assert!(seal::folder(&sneaky, &bank).is_err());
    assert!(!bank.join("inside").exists());
}

#[test]
fn a_state_folder_in_a_checkout_is_refused() {
    let repo = repo("state-checkout");
    let bank = repo.dir.join("bank");
    fs::create_dir_all(&bank).unwrap();

    let refused = state(&repo.repo.join("state"), &bank, &[]);
    let kept = state(&repo.dir.join("state"), &bank, &[]);

    assert!(
        refused
            .as_ref()
            .is_err_and(|error| error.contains("git work tree")),
        "{refused:?}"
    );
    assert_eq!(kept, Ok(()));
}

#[test]
fn a_test_moved_in_the_root_package_only_moves_tests() {
    let repo = repo("moved-root");
    let test = "#[test]\nfn one_is_one() {\n    assert_eq!(tiny::one(), 1);\n}\n";
    commit(
        &repo.repo,
        &[
            ("Cargo.toml", Some(MANIFEST)),
            ("src/lib.rs", Some(ONE)),
            ("tests/a.rs", Some(test)),
        ],
        "Start",
    );
    let moved = commit(
        &repo.repo,
        &[("tests/a.rs", None), ("tests/b.rs", Some(test))],
        "Move a test",
    );

    assert_eq!(
        settled(miner(&repo).mine(&moved)),
        Err("only moves tests".to_owned())
    );
}

#[test]
fn a_bank_inside_the_worktree_or_the_target_is_refused() {
    let repo = repo("bank-in-work");
    let miner = miner(&repo);

    for bank in [miner.work.join("bank"), miner.target.join("bank")] {
        let refused = state(
            &repo.dir.join("state"),
            &bank,
            &[&miner.work, &miner.target],
        );
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.contains("keep it outside the miner's worktree")),
            "{bank:?}: {refused:?}"
        );
    }
}

#[test]
fn a_removed_worktree_folder_is_made_again() {
    let repo = repo("removed-work");
    commit(&repo.repo, &[("a.txt", Some("one\n"))], "Start");
    let second = commit(&repo.repo, &[("a.txt", Some("two\n"))], "Change");
    let miner = miner(&repo);
    miner.checkout(&second, &BTreeSet::new()).unwrap();
    fs::remove_dir_all(&miner.work).unwrap();

    miner.checkout(&second, &BTreeSet::new()).unwrap();

    assert_eq!(
        fs::read_to_string(miner.work.join("a.txt")).unwrap(),
        "two\n"
    );
}

#[test]
fn a_worktree_at_its_commit_keeps_the_miners_own_files_and_loses_the_others() {
    let repo = repo("kept");
    commit(&repo.repo, &[("a.txt", Some("one\n"))], "Start");
    let second = commit(&repo.repo, &[("a.txt", Some("two\n"))], "Change");
    let miner = miner(&repo);
    let own: BTreeSet<String> = ["Cargo.lock".to_owned()].into();
    miner.checkout(&second, &own).unwrap();
    fs::write(miner.work.join("Cargo.lock"), "built\n").unwrap();

    miner.checkout(&second, &own).unwrap();
    let kept = miner.work.join("Cargo.lock").exists();
    fs::write(miner.work.join("junk.txt"), "left\n").unwrap();
    miner.checkout(&second, &own).unwrap();

    assert!(kept);
    assert!(!miner.work.join("junk.txt").exists());
    assert!(!miner.work.join("Cargo.lock").exists());
}

#[test]
fn a_second_miner_on_the_same_state_or_worktree_is_refused() {
    let repo = repo("locks");
    commit(&repo.repo, &[("a.txt", Some("one\n"))], "Start");
    let second = commit(&repo.repo, &[("a.txt", Some("two\n"))], "Change");
    let first = miner(&repo);
    assert_eq!(
        settled(first.mine(&second)),
        Err("adds no Rust test".to_owned())
    );
    let same_state = miner(&repo);
    let same_work = Miner {
        state: repo.dir.join("other-state"),
        ..miner(&repo)
    };

    let refused = [same_state.mine(&second), same_work.mine(&second)];

    assert!(
        refused[0]
            .as_ref()
            .is_err_and(|error| error.contains("uses this state folder")),
        "{refused:?}"
    );
    assert!(
        refused[1]
            .as_ref()
            .is_err_and(|error| error.contains("uses this worktree")),
        "{refused:?}"
    );
}
