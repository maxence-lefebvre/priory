//! A task's diff after its pull request merges or moves, after another task's fetch, and from a
//! damaged mirror (docs/reference/serve.md, "Diff").

use super::diff_sources::intake_reads;
use super::diffs::{Repo, git, serve};
use super::*;

fn db(setup: &Setup) -> rusqlite::Connection {
    rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap()
}

/// Merges the task's branch into GitHub's `main` with a merge commit, as GitHub's merge button does.
fn merge(setup: &Setup, repo: &Repo) {
    git(
        &repo.clone,
        &["merge", "--quiet", "--no-ff", "-m", "merge #7", "priory/1"],
    );
    repo.publish();
    let db = db(setup);
    db.execute("UPDATE pull_requests SET state = 'merged'", [])
        .unwrap();
}

#[test]
fn a_pull_request_merged_with_a_merge_commit_keeps_the_files_it_showed() {
    let mut setup = Setup::new("diff-merged", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let address = serve(&mut setup);
    assert_eq!(api(&address, "/api/tasks/1/files")["total"], json!(5));
    merge(&setup, &repo);
    // The intake reads the merge: a new head hint makes a read due.
    intake_reads(&setup, "merged", &"f".repeat(40));

    let diff = api(&address, "/api/tasks/1")["diff"].clone();

    assert_eq!(
        (&diff["state"], &diff["head"], &diff["files"]),
        (&json!("ready"), &json!(head), &json!(5)),
        "{diff}"
    );
}

#[test]
fn a_pull_request_merged_before_its_first_read_says_its_head_is_in_the_base() {
    let mut setup = Setup::new("diff-merged-first", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    merge(&setup, &repo);
    let address = serve(&mut setup);

    let diff = api(&address, "/api/tasks/1")["diff"].clone();

    let reason = format!("head {} is already in main", &head[..12]);
    assert_eq!(diff, json!({ "state": "none", "reason": reason }));
}

#[test]
fn a_moved_base_is_fetched_on_the_next_read() {
    let mut setup = Setup::new("diff-moved-onto", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    repo.push_as(&["main:refs/heads/release"]);
    let address = serve(&mut setup);
    assert_eq!(api(&address, "/api/tasks/1")["diff"]["onto"], json!("main"));
    db(&setup)
        .execute("UPDATE pull_requests SET base = 'release'", [])
        .unwrap();

    let diff = api(&address, "/api/tasks/1")["diff"].clone();

    assert_eq!(
        (&diff["onto"], &diff["head"]),
        (&json!("release"), &json!(head)),
        "{diff}"
    );
}

#[test]
fn two_ended_tasks_of_one_repository_each_read_their_diff() {
    let mut setup = Setup::new("diff-ended", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    git(&repo.clone, &["branch", "priory/2", "priory/1"]);
    repo.push_as(&["priory/2:refs/heads/priory/2"]);
    let db = db(&setup);
    db.execute("DELETE FROM pull_requests", []).unwrap();
    db.execute(
        "UPDATE tasks SET repo = 'owner/repo', branch = 'priory/' || id, worktree = NULL",
        [],
    )
    .unwrap();
    drop(db);
    let address = serve(&mut setup);

    // Each fetch drops the record of the other ended task.
    let reads: Vec<Value> = [1, 2, 1]
        .iter()
        .map(|task| api(&address, &format!("/api/tasks/{task}/files")))
        .collect();

    for files in reads {
        assert_eq!(
            (&files["head"], &files["total"]),
            (&json!(head), &json!(5)),
            "{files}"
        );
    }
}

#[test]
fn a_stale_ref_lock_or_an_empty_head_in_the_mirror_is_rebuilt() {
    let mut setup = Setup::new("diff-damaged", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let address = serve(&mut setup);
    assert_eq!(api(&address, "/api/tasks/1/files")["head"], json!(head));
    let lock = repo.mirror.join("refs/priory/tasks/1/head.lock");
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    fs::write(&lock, "").unwrap();
    let locked = repo.commit(&repo.worktree, &[("later.txt", b"one\n")], "later");
    repo.push();
    intake_reads(&setup, "locked", &locked);

    let after_lock = api(&address, "/api/tasks/1/files");
    fs::write(repo.mirror.join("HEAD"), "").unwrap();
    let emptied = repo.commit(&repo.worktree, &[("later.txt", b"two\n")], "again");
    repo.push();
    intake_reads(&setup, "emptied", &emptied);
    let after_head = api(&address, "/api/tasks/1/files");

    for (files, head) in [(&after_lock, &locked), (&after_head, &emptied)] {
        assert_eq!(
            (&files["head"], &files["fetched"]["error"]),
            (&json!(head), &json!(null)),
            "{files}"
        );
    }
}

#[test]
fn a_pull_request_of_another_repository_reads_none() {
    let mut setup = Setup::new("diff-other-repo", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    repo.change();
    db(&setup)
        .execute(
            "UPDATE pull_requests SET resource = 'github:other/repo#7'",
            [],
        )
        .unwrap();
    let address = serve(&mut setup);

    let diff = api(&address, "/api/tasks/1")["diff"].clone();

    let reason = "pull request other/repo#7 is not of the task's repository owner/repo";
    assert_eq!(diff, json!({ "state": "none", "reason": reason }));
}
