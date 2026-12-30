//! A task's diff after its pull request merges or moves, after another task's fetch, and from a
//! damaged mirror (docs/reference/serve.md, "Diff").

use super::diff_sources::intake_reads;
use super::diffs::{Repo, git, serve, serving};
use super::*;
use std::os::unix::fs::PermissionsExt;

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

    let diff = fetched(&address, "/api/tasks/1")["diff"].clone();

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
    assert_eq!(
        fetched(&address, "/api/tasks/1")["diff"]["onto"],
        json!("main")
    );
    db(&setup)
        .execute("UPDATE pull_requests SET base = 'release'", [])
        .unwrap();

    let diff = fetched(&address, "/api/tasks/1")["diff"].clone();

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

/// Commits a change on the task's branch, pushes it and has the intake read it, so the next read
/// fetches.
fn push_again(setup: &Setup, repo: &Repo, text: &str) -> String {
    let head = repo.commit(&repo.worktree, &[("later.txt", text.as_bytes())], text);
    repo.push();
    intake_reads(setup, text, &head);
    head
}

/// A file in the mirror that a rebuild would delete.
fn mark(repo: &Repo) -> PathBuf {
    let marker = repo.mirror.join("kept");
    fs::write(&marker, "").unwrap();
    marker
}

#[test]
fn a_stale_ref_lock_is_dropped_and_the_mirror_kept() {
    let mut setup = Setup::new("diff-ref-lock", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let address = serve(&mut setup);
    assert_eq!(api(&address, "/api/tasks/1/files")["head"], json!(head));
    let marker = mark(&repo);
    let lock = repo.mirror.join("refs/priory/tasks/1/head.lock");
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    fs::write(&lock, "").unwrap();
    let later = push_again(&setup, &repo, "later");

    let files = api(&address, "/api/tasks/1/files");

    assert_eq!(
        (&files["head"], &files["fetched"]["error"]),
        (&json!(later), &json!(null)),
        "{files}"
    );
    assert!(marker.exists(), "the mirror was rebuilt");
}

#[test]
fn a_mirror_git_cannot_open_is_rebuilt_once_a_day() {
    let mut setup = Setup::new("diff-empty-head", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    repo.change();
    let address = serve(&mut setup);
    api(&address, "/api/tasks/1/files");
    fs::write(repo.mirror.join("HEAD"), "").unwrap();
    let rebuilt = push_again(&setup, &repo, "one");
    let first = api(&address, "/api/tasks/1/files");
    // A restart forgets nothing: the time of the rebuild is kept beside the mirror.
    let address = serve(&mut setup);
    fs::write(repo.mirror.join("HEAD"), "").unwrap();
    push_again(&setup, &repo, "two");

    // The reads before the fetch ends use the pins from before the restart.
    let reason = "the mirror of this repository is damaged again within 24 h of its rebuild: \
                  delete it to fetch it again";
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let second = loop {
        let diff = fetched(&address, "/api/tasks/1")["diff"].clone();
        if diff["reason"] == reason || std::time::Instant::now() > deadline {
            break diff;
        }
        std::thread::sleep(Duration::from_millis(100));
    };

    assert_eq!(
        (&first["head"], &first["fetched"]["error"]),
        (&json!(rebuilt), &json!(null)),
        "{first}"
    );
    assert_eq!(second, json!({ "state": "failed", "reason": reason }));
    assert_eq!(fs::read(repo.mirror.join("HEAD")).unwrap(), b"");
}

#[test]
fn an_object_that_fails_gits_checks_keeps_the_mirror_and_the_other_tasks_diff() {
    let mut setup = Setup::new("diff-hostile", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    // A tree with a `.git` entry, which git refuses to check out: #8's head holds one.
    let blob = git(&repo.clone, &["rev-parse", "main:a.txt"]);
    let mut raw = b"100644 .git\0".to_vec();
    raw.extend((0..20).map(|at| u8::from_str_radix(&blob[2 * at..2 * at + 2], 16).unwrap()));
    let entry = setup.dir.join("hostile-tree");
    fs::write(&entry, raw).unwrap();
    let tree = git(
        &repo.clone,
        &["hash-object", "--literally", "-t", "tree", "-w"]
            .into_iter()
            .chain([entry.to_str().unwrap()])
            .collect::<Vec<_>>(),
    );
    let hostile = git(
        &repo.clone,
        &["commit-tree", &tree, "-p", "main", "-m", "x"],
    );
    repo.push_as(&[&format!("{hostile}:refs/pull/8/head")]);
    let db = db(&setup);
    db.execute(
        "UPDATE tasks SET repo = 'owner/repo', branch = 'priory/2' WHERE id = 2",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO pull_requests (task, resource, branch, base)
         VALUES (2, 'github:owner/repo#8', 'priory/2', 'main')",
        [],
    )
    .unwrap();
    drop(db);
    let address = serve(&mut setup);
    assert_eq!(api(&address, "/api/tasks/1/files")["head"], json!(head));
    let marker = mark(&repo);

    let refused = fetched(&address, "/api/tasks/2")["diff"].clone();
    let other = api(&address, "/api/tasks/1/files");

    let reason = "GitHub sent an object that fails git's checks";
    assert_eq!(refused, json!({ "state": "failed", "reason": reason }));
    assert_eq!((&other["head"], &other["total"]), (&json!(head), &json!(5)));
    assert!(marker.exists(), "the mirror was rebuilt");
}

#[test]
fn a_full_disk_keeps_the_mirror_and_the_pinned_commits() {
    let mut setup = Setup::new("diff-full-disk", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let full = setup.dir.join("disk-full");
    let bin = setup.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let real = harness::command("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    let real = String::from_utf8(real.stdout).unwrap();
    // Git, but each fetch fails as on a full disk once `disk-full` exists.
    let fake = format!(
        "#!/bin/sh\nif [ -e '{}' ]; then for arg in \"$@\"; do if [ \"$arg\" = fetch ]; then \
         echo 'fatal: write error: No space left on device' >&2; exit 128; fi; done; fi\n\
         exec '{}' \"$@\"\n",
        full.display(),
        real.trim()
    );
    fs::write(bin.join("git"), fake).unwrap();
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = serving(&setup);
    let path = std::env::var("PATH").unwrap_or_default();
    command.env("PATH", format!("{}:{path}", bin.display()));
    let address = setup.listen(command);
    assert_eq!(api(&address, "/api/tasks/1/files")["head"], json!(head));
    let marker = mark(&repo);
    fs::write(&full, "").unwrap();
    push_again(&setup, &repo, "later");

    let files = api(&address, "/api/tasks/1/files");

    assert_eq!(
        (&files["head"], &files["total"], &files["fetched"]["error"]),
        (
            &json!(head),
            &json!(5),
            &json!("the disk of Priory home is full")
        ),
        "{files}"
    );
    assert!(marker.exists(), "the mirror was rebuilt");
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
