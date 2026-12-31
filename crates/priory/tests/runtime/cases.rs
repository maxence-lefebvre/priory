use super::*;

/// A new empty folder outside every git work tree, which the target folder is not.
fn outside(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn commit(repo: &Path, files: &[(&str, &str)], subject: &str) {
    for (path, text) in files {
        let path = repo.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    for args in [
        &["add", "-A"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "-qm",
            subject,
        ],
    ] {
        let status = harness::command("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }
}

const MANIFEST: &str = "[package]\nname = \"tiny\"\nedition = \"2021\"\n\n[workspace]\n";
const ONE: &str = "pub fn one() -> u32 {\n    1\n}\n";
const TWO: &str = "pub fn one() -> u32 {\n    1\n}\n\npub fn two() -> u32 {\n    2\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn two_is_two() {\n        assert_eq!(two(), 2);\n    }\n}\n";
const ELEVEN: &str = "pub fn one() -> u32 {\n    11\n}\n\npub fn two() -> u32 {\n    2\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn two_is_two() {\n        assert_eq!(two(), 2);\n    }\n}\n";
const MOVED: &str = "pub fn one() -> u32 {\n    11\n}\n\npub fn two() -> u32 {\n    2\n}\n";

#[test]
fn cases_mine_keeps_the_commits_whose_added_tests_fail_before_and_pass_after() {
    let dir = outside("cases-mine");
    let repo = dir.join("repo");
    fs::create_dir_all(&repo).unwrap();
    assert!(
        harness::command("git")
            .args(["init", "-q"])
            .arg(&repo)
            .status()
            .unwrap()
            .success()
    );
    commit(
        &repo,
        &[("Cargo.toml", MANIFEST), ("src/lib.rs", ONE)],
        "Start",
    );
    commit(&repo, &[("src/lib.rs", TWO)], "Add two");
    commit(
        &repo,
        &[
            ("src/lib.rs", ELEVEN),
            (
                "tests/one.rs",
                "#[test]\nfn one_is_eleven() {\n    assert_eq!(tiny::one(), 11);\n}\n",
            ),
        ],
        "Make one eleven",
    );
    commit(
        &repo,
        &[
            ("src/lib.rs", MOVED),
            (
                "tests/two.rs",
                "#[test]\nfn two_is_two() {\n    assert_eq!(tiny::two(), 2);\n}\n",
            ),
        ],
        "Move a test",
    );
    commit(&repo, &[("README.md", "tiny\n")], "Say what it is");
    commit(&repo, &[("VERSION", "1\n")], "Release 1.0.0");
    let out = dir.join("bank");
    let mine = |state: &Path, more: &[&str]| {
        harness::priory()
            .args(["cases", "mine"])
            .arg(&repo)
            .arg("--out")
            .arg(&out)
            .arg("--state")
            .arg(state)
            .args(more)
            .output()
            .unwrap()
    };
    let state = dir.join("state");
    let eleven = harness::command("git")
        .arg("-C")
        .arg(&repo)
        .args(["rev-parse", "--short", "HEAD~3"])
        .output()
        .unwrap();
    let eleven = String::from_utf8(eleven.stdout).unwrap();

    let first = mine(&state, &[]);
    let again = mine(&state, &["--commit", eleven.trim()]);
    let in_bank = mine(&out.join("state"), &[]);

    let summary = "tried 5\nvalid 2: compile 1, fails 1\ninvalid 3: adds no Rust test 1, has no parent 1, only moves tests 1\n";
    assert!(first.status.success(), "{first:?}");
    assert_eq!(String::from_utf8_lossy(&first.stdout), summary);
    assert_eq!(String::from_utf8_lossy(&again.stdout), summary);
    // The short SHA names a commit already logged under its full SHA.
    assert!(
        String::from_utf8_lossy(&again.stderr).is_empty(),
        "{again:?}"
    );
    assert!(!in_bank.status.success(), "{in_bank:?}");
    assert!(
        String::from_utf8_lossy(&in_bank.stderr).contains("is inside the case bank"),
        "{in_bank:?}"
    );
    // The bank holds the cases and nothing that tells which were sealed.
    let entries: Vec<PathBuf> = fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert!(
        entries
            .iter()
            .all(|entry| entry.join("case.toml").is_file()),
        "{entries:?}"
    );
    assert!(state.join("mined.jsonl").is_file());
    let cases: Vec<String> = entries
        .iter()
        .filter_map(|entry| fs::read_to_string(entry.join("case.toml")).ok())
        .collect();
    assert_eq!(cases.len(), 2);
    let two = cases
        .iter()
        .find(|case| case.contains("two_is_two"))
        .unwrap();
    assert!(
        two.contains("kind = \"compile\"") && two.contains("\"--lib\""),
        "{two}"
    );
    let one = cases
        .iter()
        .find(|case| case.contains("one_is_eleven"))
        .unwrap();
    assert!(
        one.contains("kind = \"fails\"") && one.contains("\"one\""),
        "{one}"
    );
    let patches: Vec<String> = fs::read_dir(&out)
        .unwrap()
        .filter_map(|entry| fs::read_to_string(entry.unwrap().path().join("hidden.patch")).ok())
        .collect();
    assert!(
        patches.iter().all(|patch| !patch.contains("    11")),
        "{patches:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cases_seal_moves_a_salted_share_outside_every_checkout_and_keeps_it_there() {
    let dir = outside("cases-seal");
    let bank = dir.join("bank");
    for n in 0..40 {
        let case = bank.join(format!("c{n}"));
        fs::create_dir_all(&case).unwrap();
        fs::write(
            case.join("case.toml"),
            format!("workflow = \"implement\"\nkey = \"commit:{n}\"\nstart = \"a\"\nends_at = \"open-pr\"\npartial = true\ngaps = []\n\n[reference]\npath = []\nlabels = []\n"),
        )
        .unwrap();
    }
    let sealed = dir.join("sealed");
    let salt = dir.join("salt");
    let seal = |into: &Path| {
        harness::priory()
            .args(["cases", "seal"])
            .arg(&bank)
            .arg("--sealed")
            .arg(into)
            .arg("--salt")
            .arg(&salt)
            .output()
            .unwrap()
    };

    let first = seal(&sealed);
    let again = seal(&sealed);
    let inside = seal(Path::new(env!("CARGO_TARGET_TMPDIR")));
    let salt_mode = fs::metadata(&salt).unwrap().permissions().mode() & 0o777;
    fs::remove_file(&salt).unwrap();
    let lost = seal(&sealed);

    assert!(first.status.success(), "{first:?}");
    let moved = fs::read_dir(&sealed).unwrap().count();
    let open = fs::read_dir(&bank).unwrap().count();
    assert_eq!(moved + open, 40);
    assert!((4..=20).contains(&moved), "{moved}");
    assert_eq!(
        String::from_utf8_lossy(&first.stdout),
        format!("sealed {moved} now, {moved} in all; {open} open\n")
    );
    assert_eq!(
        String::from_utf8_lossy(&again.stdout),
        format!("sealed 0 now, {moved} in all; {open} open\n")
    );
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&sealed), 0o700);
    assert_eq!(salt_mode, 0o600);
    assert!(!lost.status.success(), "{lost:?}");
    assert!(
        String::from_utf8_lossy(&lost.stderr).contains("already holds sealed cases"),
        "{lost:?}"
    );
    assert!(!salt.exists());
    assert!(!inside.status.success(), "{inside:?}");
    assert!(
        String::from_utf8_lossy(&inside.stderr).contains("is inside the git work tree"),
        "{inside:?}"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// Git in `dir`, with a name and an email for commits and file submodules allowed.
fn git_in(dir: &Path, args: &[&str]) -> String {
    let output = harness::command("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn cases_mine_from_a_git_alias_in_a_submodule_leaves_the_persons_files() {
    let dir = outside("cases-submodule");
    let history = dir.join("history");
    fs::create_dir_all(&history).unwrap();
    git_in(&history, &["init", "-q"]);
    commit(
        &history,
        &[("Cargo.toml", MANIFEST), ("src/lib.rs", ONE)],
        "Start",
    );
    commit(
        &history,
        &[
            ("src/lib.rs", "pub fn one() -> u32 {\n    2\n}\n"),
            (
                "tests/one.rs",
                "#[test]\nfn one_is_two() {\n    assert_eq!(tiny::one(), 2);\n}\n",
            ),
        ],
        "Make one two",
    );
    let person = dir.join("person");
    fs::create_dir_all(&person).unwrap();
    git_in(&person, &["init", "-q"]);
    commit(&person, &[("README.md", "outer\n")], "Start");
    git_in(
        &person,
        &["submodule", "add", "-q", &history.to_string_lossy(), "sub"],
    );
    git_in(&person, &["commit", "-qm", "Add the submodule"]);
    let sub = person.join("sub");
    fs::write(sub.join("src/lib.rs"), "pub fn one() -> u32 {\n    7\n}\n").unwrap();
    fs::write(sub.join("notes.txt"), "kept\n").unwrap();
    let head = git_in(&sub, &["rev-parse", "HEAD"]);
    let status = git_in(&sub, &["status", "--porcelain"]);
    // What git sets for an alias that runs in a submodule.
    let git_dir = person.join(".git/modules/sub");

    let mined = harness::priory()
        .current_dir(&sub)
        .env("GIT_DIR", &git_dir)
        .args(["cases", "mine", "."])
        .arg("--out")
        .arg(dir.join("bank"))
        .arg("--state")
        .arg(dir.join("state"))
        .output()
        .unwrap();

    assert!(mined.status.success(), "{mined:?}");
    assert_eq!(
        String::from_utf8_lossy(&mined.stdout),
        "tried 2\nvalid 1: fails 1\ninvalid 1: has no parent 1\n",
        "{mined:?}"
    );
    assert_eq!(git_in(&sub, &["rev-parse", "HEAD"]), head);
    assert_eq!(git_in(&sub, &["status", "--porcelain"]), status);
    assert_eq!(
        fs::read_to_string(sub.join("src/lib.rs")).unwrap(),
        "pub fn one() -> u32 {\n    7\n}\n"
    );
    assert!(sub.join("notes.txt").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cases_mine_stops_at_the_cases_in_the_bank_and_skips_the_sealed_ones() {
    let dir = outside("cases-sealed");
    let repo = dir.join("repo");
    fs::create_dir_all(&repo).unwrap();
    git_in(&repo, &["init", "-q"]);
    commit(
        &repo,
        &[("Cargo.toml", MANIFEST), ("src/lib.rs", ONE)],
        "Start",
    );
    for (value, name) in [(2, "two"), (3, "three")] {
        commit(
            &repo,
            &[
                (
                    "src/lib.rs",
                    &format!("pub fn one() -> u32 {{\n    {value}\n}}\n"),
                ),
                (
                    &format!("tests/{name}.rs"),
                    &format!(
                        "#[test]\nfn one_is_{name}() {{\n    assert_eq!(tiny::one(), {value});\n}}\n"
                    ),
                ),
            ],
            &format!("Make one {name}"),
        );
    }
    let (bank, sealed) = (dir.join("bank"), dir.join("sealed"));
    let mine = |state: &str, more: &[&str]| {
        harness::priory()
            .args(["cases", "mine"])
            .arg(&repo)
            .arg("--out")
            .arg(&bank)
            .arg("--state")
            .arg(dir.join(state))
            .args(more)
            .output()
            .unwrap()
    };
    let cases = || -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&bank)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let three = git_in(&repo, &["rev-parse", "HEAD"])[..12].to_owned();
    let two = git_in(&repo, &["rev-parse", "HEAD~1"])[..12].to_owned();

    let first = mine("state", &["--stop-at", "1"]);
    let after_first = cases();
    fs::create_dir_all(&sealed).unwrap();
    fs::rename(bank.join(&three), sealed.join(&three)).unwrap();
    let lost = mine(
        "new-state",
        &["--stop-at", "2", "--sealed", &sealed.to_string_lossy()],
    );

    assert!(first.status.success(), "{first:?}");
    assert_eq!(after_first, std::slice::from_ref(&three));
    assert!(lost.status.success(), "{lost:?}");
    assert_eq!(cases(), [two]);
    assert_eq!(
        String::from_utf8_lossy(&lost.stdout),
        "tried 1\nvalid 1: fails 1\ninvalid 0: \n"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cases_seal_drops_a_bank_copy_of_a_case_already_sealed() {
    let dir = outside("cases-sealed-copy");
    let (bank, sealed) = (dir.join("bank"), dir.join("sealed"));
    let case = "workflow = \"implement\"\nkey = \"commit:1\"\nstart = \"a\"\nends_at = \"open-pr\"\npartial = true\ngaps = []\n\n[reference]\npath = []\nlabels = []\n";
    for folder in [bank.join("c1"), sealed.join("c1")] {
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("case.toml"), case).unwrap();
    }
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o700)).unwrap();
    let salt = dir.join("salt");
    fs::write(&salt, "0123456789abcdef0123456789abcdef\n").unwrap();
    fs::set_permissions(&salt, fs::Permissions::from_mode(0o600)).unwrap();

    let sealing = harness::priory()
        .args(["cases", "seal"])
        .arg(&bank)
        .arg("--sealed")
        .arg(&sealed)
        .arg("--salt")
        .arg(&salt)
        .args(["--share", "0.99"])
        .output()
        .unwrap();

    assert!(sealing.status.success(), "{sealing:?}");
    assert_eq!(
        String::from_utf8_lossy(&sealing.stdout),
        "sealed 0 now, 1 in all; 0 open; dropped 1 already sealed\n"
    );
    assert!(!bank.join("c1").exists());
    assert!(sealed.join("c1/case.toml").is_file());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cases_mine_counts_no_try_in_a_run_where_cargo_failed_every_step() {
    let dir = outside("cases-outage");
    let repo = dir.join("repo");
    fs::create_dir_all(&repo).unwrap();
    git_in(&repo, &["init", "-q"]);
    // Every build fails before it starts, as when a dependency cannot be fetched.
    let manifest = format!("{MANIFEST}\n[dependencies]\nmissing = {{ path = \"missing\" }}\n");
    commit(
        &repo,
        &[("Cargo.toml", &manifest), ("src/lib.rs", ONE)],
        "Start",
    );
    for name in ["a", "b"] {
        commit(
            &repo,
            &[(
                &format!("tests/{name}.rs"),
                &format!("#[test]\nfn {name}_is_one() {{\n    assert_eq!(tiny::one(), 1);\n}}\n"),
            )],
            &format!("Test {name}"),
        );
    }
    let mine = || {
        harness::priory()
            .args(["cases", "mine"])
            .arg(&repo)
            .arg("--out")
            .arg(dir.join("bank"))
            .arg("--state")
            .arg(dir.join("state"))
            .output()
            .unwrap()
    };

    let runs: Vec<_> = (0..4).map(|_| mine()).collect();

    for run in &runs {
        assert_eq!(run.status.code(), Some(1), "{run:?}");
        assert!(
            String::from_utf8_lossy(&run.stderr).contains("failed every step of this run"),
            "{run:?}"
        );
    }
    let log = fs::read_to_string(dir.join("state/mined.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.contains("has no parent"), "{log}");
    let _ = fs::remove_dir_all(&dir);
}
