//! An investigator's task works in an empty folder of its own, with no worktree, branch or clone
//! (docs/daemon/tools.md#consulting-an-investigator).

use super::*;

/// Makes the fake `claude` log the folder each launch starts in and how many entries it holds.
fn log_folders(setup: &Setup) {
    fs::write(
        setup.dir.join("fake/probe"),
        "printf '%s %s\\n' \"$PWD\" \"$(ls -A | wc -l)\" >> \"$FAKE_DIR/folders.log\"\n",
    )
    .unwrap();
}

fn folders(setup: &Setup) -> Vec<String> {
    fs::read_to_string(setup.dir.join("fake/folders.log"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn an_investigator_runs_in_an_empty_folder_with_no_worktree_or_branch() {
    let mut setup = consulting("consult-folder", "");
    log_folders(&setup);

    investigated(&mut setup);

    let folders = folders(&setup);
    assert_eq!(folders.len(), 3, "{folders:?}");
    assert!(folders[0].contains("/home/worktrees/"), "{folders:?}");
    assert!(folders[1].ends_with("/home/consults/2 0"), "{folders:?}");
    assert!(folders[2].contains("/home/worktrees/"), "{folders:?}");
    let investigation = task_json(&setup, "2");
    assert!(
        investigation
            .get("branch")
            .is_none_or(serde_json::Value::is_null),
        "{investigation}"
    );
    let clone = setup.dir.join("home/repos/owner/repo");
    let branches = git(&clone)
        .args(["for-each-ref", "--format=%(refname:short)", "refs/heads"])
        .output()
        .unwrap();
    let branches = String::from_utf8(branches.stdout).unwrap();
    let branches: Vec<&str> = branches.lines().collect();
    assert!(branches.contains(&"priory/1"), "{branches:?}");
    assert!(!branches.contains(&"priory/2"), "{branches:?}");
    let folder = setup.dir.join("home/consults/2");
    let deadline = Instant::now() + Duration::from_secs(30);
    while folder.exists() {
        assert!(Instant::now() < deadline, "{} stays", folder.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}
