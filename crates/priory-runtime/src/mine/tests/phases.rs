use super::*;

const TWO: &str = "pub fn one() -> u32 {\n    2\n}\n";

fn log(miner: &Miner, side: &str, name: &str) -> String {
    fs::read_to_string(miner.target.join(side).join(name)).unwrap_or_default()
}

#[test]
fn a_cut_phase_runs_again_and_a_commit_cut_too_often_is_a_timeout() {
    let repo = repo("cut");
    start(&repo);
    let flag = repo.dir.join("slow");
    let slow = |name: &str| {
        format!(
            "#[test]\nfn {name}() {{\n    if std::path::Path::new({:?}).exists() {{\n        std::thread::sleep(std::time::Duration::from_secs(300));\n    }}\n    assert_eq!(tiny::one(), 2);\n}}\n",
            flag.display().to_string()
        )
    };
    let first = commit(
        &repo.repo,
        &[
            ("src/lib.rs", Some(TWO)),
            ("tests/a.rs", Some(&slow("a_is_two"))),
        ],
        "Make one two",
    );
    let second = commit(
        &repo.repo,
        &[("tests/b.rs", Some(&slow("b_is_two")))],
        "Test two again",
    );
    // Both commits built once, so no timed phase below waits on a compile to start.
    settled(miner(&repo).mine(&first)).unwrap();
    let _ = settled(miner(&repo).mine(&second));
    fs::write(&flag, "").unwrap();
    let short = |tries: u32, late: u64| Miner {
        began: crate::clock::stopwatch() - Duration::from_secs(late),
        limit: Duration::from_secs(30),
        tries,
        ..miner(&repo)
    };

    let cut = short(2, 0).mine(&first).unwrap();
    fs::remove_file(&flag).unwrap();
    let resumed = miner(&repo).mine(&first).unwrap();
    fs::write(&flag, "").unwrap();
    // A phase that starts in the run's second half is cut without a try.
    let late = short(1, 25).mine(&second).unwrap();
    let timeout = short(1, 0).mine(&second).unwrap();

    assert_eq!(
        cut,
        Mined::Again {
            why: CUT.to_owned(),
            tries: 1
        }
    );
    assert!(
        matches!(&resumed, Mined::Case { found, tries: 2 } if found.kind == "fails"),
        "{resumed:?}"
    );
    assert!(!log(&miner(&repo), "commit", "test.log").contains("Compiling tiny"));
    assert_eq!(
        late,
        Mined::Again {
            why: CUT.to_owned(),
            tries: 0
        }
    );
    assert_eq!(
        timeout,
        Mined::Not {
            why: "timeout".to_owned(),
            tries: 1
        }
    );
    assert!(
        !repo
            .dir
            .join("state/doing")
            .join(format!("{second}.json"))
            .exists()
    );
}

#[test]
fn a_test_that_aborts_on_the_parent_is_settled_after_the_tries() {
    let repo = repo("abort");
    start(&repo);
    let test = "#[test]\nfn one_is_two() {\n    if tiny::one() != 2 {\n        std::process::abort();\n    }\n}\n";
    let commit = commit(
        &repo.repo,
        &[("src/lib.rs", Some(TWO)), ("tests/two.rs", Some(test))],
        "Make one two",
    );
    let run = || Miner {
        tries: 2,
        ..miner(&repo)
    };

    let first = run();
    let faulted = first.mine(&commit).unwrap();
    let counted = first
        .worked()
        .then(|| first.settle(&commit, cargo::FAULT).unwrap());
    drop(first);
    let second = run();
    let again = second.mine(&commit).unwrap();
    let alone = second.worked();
    let settled = second.settle(&commit, cargo::FAULT).unwrap();

    let fault = Mined::Fault {
        why: cargo::FAULT.to_owned(),
    };
    assert_eq!(faulted, fault);
    assert_eq!(
        counted,
        Some(Mined::Again {
            why: cargo::FAULT.to_owned(),
            tries: 1
        })
    );
    assert_eq!(again, fault);
    // The second run's only cargo step faulted: alone, it is no sign of the commit.
    assert!(!alone);
    assert_eq!(
        settled,
        Mined::Not {
            why: cargo::FAULT.to_owned(),
            tries: 2
        }
    );
}

#[test]
fn a_cargo_killed_by_a_signal_is_a_fault_and_leaves_no_test_running() {
    let repo = repo("cargo-killed");
    start(&repo);
    let pid = repo.dir.join("test.pid");
    let slow = format!(
        "#[test]\nfn waits() {{\n    std::fs::write({:?}, std::process::id().to_string()).unwrap();\n    std::thread::sleep(std::time::Duration::from_secs(300));\n}}\n",
        pid.display().to_string()
    );
    let commit = commit(
        &repo.repo,
        &[("tests/slow.rs", Some(&slow))],
        "Add a slow test",
    );
    let miner = miner(&repo);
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
    let test = fs::read_to_string(&pid).unwrap();
    let stat = fs::read_to_string(format!("/proc/{test}/stat")).unwrap();
    let cargo = stat
        .rsplit_once(") ")
        .unwrap()
        .1
        .split(' ')
        .nth(1)
        .unwrap()
        .to_owned();

    Command::new("kill")
        .args(["-KILL", &cargo])
        .status()
        .unwrap();

    let mined = mining.join().unwrap();
    let deadline = crate::clock::stopwatch() + Duration::from_secs(20);
    while alive(&test) && crate::clock::stopwatch() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    if alive(&test) {
        let _ = Command::new("kill").args(["-KILL", &test]).status();
        panic!("the test outlived its cargo");
    }
    assert_eq!(
        mined.unwrap(),
        Mined::Fault {
            why: cargo::FAULT.to_owned()
        }
    );
}

const WORKSPACE: &str = "[workspace]\nmembers = [\"dep\", \"tiny\"]\nresolver = \"2\"\n\n[workspace.package]\nversion = \"1.0.0\"\nedition = \"2021\"\n";
const DEP: &str = "[package]\nname = \"dep\"\nversion.workspace = true\nedition.workspace = true\n";
const TINY: &str = "[package]\nname = \"tiny\"\nversion.workspace = true\nedition.workspace = true\n\n[dependencies]\ndep = { path = \"../dep\" }\n";

/// The lock of the two packages at `version`, as cargo writes it.
fn lock(version: &str) -> String {
    format!(
        "version = 4\n\n[[package]]\nname = \"dep\"\nversion = \"{version}\"\n\n[[package]]\nname = \"tiny\"\nversion = \"{version}\"\ndependencies = [\n \"dep\",\n]\n"
    )
}

#[test]
fn a_new_workspace_version_rebuilds_no_crate_and_stays_out_of_the_case() {
    let repo = repo("pin");
    let start = commit(
        &repo.repo,
        &[
            ("Cargo.toml", Some(WORKSPACE)),
            ("Cargo.lock", Some(&lock("1.0.0"))),
            ("dep/Cargo.toml", Some(DEP)),
            ("dep/src/lib.rs", Some("pub fn base() -> u32 {\n    1\n}\n")),
            ("tiny/Cargo.toml", Some(TINY)),
            (
                "tiny/src/lib.rs",
                Some("pub fn one() -> u32 {\n    dep::base()\n}\n"),
            ),
        ],
        "Start",
    );
    let test = |name: &str, value: u32| {
        format!("#[test]\nfn {name}() {{\n    assert_eq!(tiny::one(), {value});\n}}\n")
    };
    let old = commit(
        &repo.repo,
        &[
            (
                "tiny/src/lib.rs",
                Some("pub fn one() -> u32 {\n    dep::base() + 1\n}\n"),
            ),
            ("tiny/tests/a.rs", Some(&test("one_is_two", 2))),
        ],
        "Make one two",
    );
    commit(
        &repo.repo,
        &[
            ("Cargo.toml", Some(&WORKSPACE.replace("1.0.0", "1.1.0"))),
            ("Cargo.lock", Some(&lock("1.1.0"))),
        ],
        "Bump the version",
    );
    let new = commit(
        &repo.repo,
        &[
            (
                "tiny/src/lib.rs",
                Some("pub fn one() -> u32 {\n    dep::base() + 2\n}\n"),
            ),
            ("tiny/tests/b.rs", Some(&test("one_is_three", 3))),
        ],
        "Make one three",
    );
    let miner = miner(&repo);

    settled(miner.mine(&new)).unwrap();
    let found = settled(miner.mine(&old)).unwrap();

    for side in ["commit", "parent"] {
        let built = log(&miner, side, "build.log");
        assert!(built.contains("Compiling tiny"), "{side}: {built}");
        assert!(!built.contains("Compiling dep"), "{side}: {built}");
    }
    assert_eq!(found.parent, start);
    let patch = String::from_utf8_lossy(&found.patch);
    assert!(
        !patch.contains("Cargo.toml") && !patch.contains("Cargo.lock"),
        "{patch}"
    );
    let changed = run_git(&miner.work, &["diff", "HEAD", "--name-only"]);
    assert!(
        changed.lines().all(|path| pin::FILES.contains(&path)),
        "{changed}"
    );
    assert_eq!(
        run_git(&miner.work, &["show", "HEAD:Cargo.toml"]),
        WORKSPACE
    );
}
