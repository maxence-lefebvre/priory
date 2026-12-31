use super::*;

const TWO: &str = "pub fn one() -> u32 {\n    2\n}\n";

/// A test that reads `file`, from the package's folder, and checks that one is two.
fn reads(name: &str, file: &str) -> String {
    format!(
        "#[test]\nfn {name}() {{\n    let path = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/{file}\");\n    assert_eq!(std::fs::read_to_string(path).unwrap().trim(), \"2\");\n    assert_eq!(tiny::one(), 2);\n}}\n"
    )
}

#[test]
fn a_fixture_folder_that_becomes_a_file_gives_a_case() {
    let repo = repo("folder-to-file");
    start(&repo);
    commit(&repo.repo, &[("tests/data/a.txt", Some("1\n"))], "Add data");
    fs::remove_dir_all(repo.repo.join("tests/data")).unwrap();
    let commit = commit(
        &repo.repo,
        &[
            ("src/lib.rs", Some(TWO)),
            ("tests/data", Some("2\n")),
            ("tests/two.rs", Some(&reads("data_is_two", "tests/data"))),
        ],
        "Make one two, with data as a file",
    );

    let found = settled(miner(&repo).mine(&commit)).unwrap();

    assert_eq!(found.kind, "fails");
}

#[test]
fn a_snapshot_and_a_new_file_a_test_names_are_hidden_and_an_unread_example_is_not() {
    let repo = repo("named-fixtures");
    start(&repo);
    commit(
        &repo.repo,
        &[("examples/other.txt", Some("1\n"))],
        "Add an example",
    );
    let snapshot = "#[test]\nfn snapshot_is_two() {\n    assert_eq!(tiny::one().to_string(), include_str!(\"../src/snapshots/two.snap\").trim());\n}\n";
    let commit = commit(
        &repo.repo,
        &[
            ("src/lib.rs", Some(TWO)),
            ("src/snapshots/two.snap", Some("2\n")),
            ("examples/n.txt", Some("2\n")),
            ("examples/other.txt", Some("2\n")),
            ("tests/snap.rs", Some(snapshot)),
            (
                "tests/named.rs",
                Some(&reads("named_is_two", "examples/n.txt")),
            ),
        ],
        "Make one two, with a snapshot and an example",
    );

    let found = settled(miner(&repo).mine(&commit)).unwrap();

    assert_eq!(found.kind, "fails");
    let patch = String::from_utf8_lossy(&found.patch);
    assert!(patch.contains("b/src/snapshots/two.snap"), "{patch}");
    assert!(patch.contains("b/examples/n.txt"), "{patch}");
    assert!(!patch.contains("examples/other.txt"), "{patch}");
}

#[test]
fn a_submodule_under_tests_is_its_own_reason() {
    let repo = repo("submodule-fixture");
    let first = start(&repo);
    let test = "#[test]\nfn one_is_one() {\n    assert_eq!(tiny::one(), 1);\n}\n";
    fs::create_dir_all(repo.repo.join("tests")).unwrap();
    fs::write(repo.repo.join("tests/one.rs"), test).unwrap();
    run_git(&repo.repo, &["add", "tests/one.rs"]);
    run_git(
        &repo.repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{first},tests/sub"),
        ],
    );
    run_git(&repo.repo, &["commit", "-qm", "Add a test and a submodule"]);
    let commit = run_git(&repo.repo, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();

    assert_eq!(
        settled(miner(&repo).mine(&commit)),
        Err("a submodule among the hidden files".to_owned())
    );
}

#[test]
fn a_wide_inter_hunk_context_keeps_a_test_apart_from_the_code() {
    let repo = repo("inter-hunk");
    let lib = "pub fn one() -> u32 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn old() {}\n}\n";
    commit(
        &repo.repo,
        &[("Cargo.toml", Some(MANIFEST)), ("src/lib.rs", Some(lib))],
        "Start",
    );
    let parent = run_git(&repo.repo, &["rev-parse", "HEAD"])
        .trim()
        .to_owned();
    run_git(&repo.repo, &["config", "diff.interHunkContext", "20"]);
    let changed = lib
        .replace("    1\n", "    2\n")
        .replace("    fn old() {}\n", "    fn old() {}\n\n    #[test]\n    fn new() {\n        assert_eq!(super::one(), 2);\n    }\n");
    let commit = commit(
        &repo.repo,
        &[("src/lib.rs", Some(&changed))],
        "Make one two",
    );

    let selection = miner(&repo).select(&parent, &commit).unwrap();

    assert_eq!(selection.targets.len(), 1);
    assert_eq!(selection.targets[0].names, ["new"]);
}

#[test]
fn a_fixture_folder_that_becomes_a_link_is_never_followed_on_a_resume() {
    let repo = repo("folder-to-link");
    start(&repo);
    let parent = commit(
        &repo.repo,
        &[
            ("other/a.txt", Some("1\n")),
            ("tests/data/a.txt", Some("1\n")),
        ],
        "Add data",
    );
    fs::remove_dir_all(repo.repo.join("tests/data")).unwrap();
    std::os::unix::fs::symlink("../other", repo.repo.join("tests/data")).unwrap();
    let test = "#[test]\nfn data_is_one() {\n    let path = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/tests/data/a.txt\");\n    assert_eq!(std::fs::read_to_string(path).unwrap(), \"1\\n\");\n}\n";
    let commit = commit(
        &repo.repo,
        &[("tests/t.rs", Some(test))],
        "Link the data, and test it",
    );
    let miner = miner(&repo);
    let selection = miner.select(&parent, &commit).unwrap();

    let first = miner.parent_side(&parent, &commit, &selection).unwrap();
    let again = miner.parent_side(&parent, &commit, &selection).unwrap();

    assert!(first.is_ok() && again.is_ok(), "{first:?} {again:?}");
    assert_eq!(
        fs::read_to_string(miner.work.join("other/a.txt")).unwrap(),
        "1\n"
    );
    assert!(
        fs::symlink_metadata(miner.work.join("tests/data"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
}
