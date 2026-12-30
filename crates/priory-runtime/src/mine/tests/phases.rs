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
    fs::write(&flag, "").unwrap();
    let short = |tries: u32, late: u64| Miner {
        began: Instant::now() - Duration::from_secs(late),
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
    let miner = Miner {
        tries: 2,
        ..miner(&repo)
    };

    let first = miner.mine(&commit).unwrap();
    let second = miner.mine(&commit).unwrap();

    assert_eq!(
        first,
        Mined::Again {
            why: cargo::FAULT.to_owned(),
            tries: 1
        }
    );
    assert_eq!(
        second,
        Mined::Not {
            why: cargo::FAULT.to_owned(),
            tries: 2
        }
    );
}

const WORKSPACE: &str = "[workspace]\nmembers = [\"dep\", \"tiny\"]\nresolver = \"2\"\n\n[workspace.package]\nversion = \"1.0.0\"\nedition = \"2021\"\n";
const DEP: &str = "[package]\nname = \"dep\"\nversion.workspace = true\nedition.workspace = true\n";
const TINY: &str = "[package]\nname = \"tiny\"\nversion.workspace = true\nedition.workspace = true\n\n[dependencies]\ndep = { path = \"../dep\" }\n";

#[test]
fn a_new_workspace_version_rebuilds_no_crate_and_stays_out_of_the_case() {
    let repo = repo("pin");
    let start = commit(
        &repo.repo,
        &[
            ("Cargo.toml", Some(WORKSPACE)),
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
        &[("Cargo.toml", Some(&WORKSPACE.replace("1.0.0", "1.1.0")))],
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
    assert_eq!(
        run_git(&miner.work, &["diff", "HEAD", "--name-only"]),
        "Cargo.toml\n"
    );
    assert_eq!(
        run_git(&miner.work, &["show", "HEAD:Cargo.toml"]),
        WORKSPACE
    );
}
