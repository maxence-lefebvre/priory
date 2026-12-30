//! Where a task's diff comes from: GitHub's commits, fetched into a mirror only Priory writes,
//! whatever an agent writes into the task's clone (docs/reference/serve.md, "Diff").

use super::diffs::{Repo, git, marker, serve, serving};
use super::*;

/// The bytes of a loose object of `kind` holding `content`, compressed as zlib's stored blocks,
/// which git reads like any other.
fn loose(kind: &str, content: &[u8]) -> Vec<u8> {
    let mut raw = format!("{kind} {}\0", content.len()).into_bytes();
    raw.extend_from_slice(content);
    let mut out = vec![0x78, 0x01];
    let mut blocks = raw.chunks(0xffff).peekable();
    while let Some(block) = blocks.next() {
        out.push(u8::from(blocks.peek().is_none()));
        let size = u16::try_from(block.len()).unwrap();
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(!size).to_le_bytes());
        out.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

/// Overwrites object `id` in the clone with `kind` `content`, as an agent in the jail can.
fn plant(repo: &Repo, id: &str, kind: &str, content: &[u8]) {
    let path = repo
        .clone
        .join(".git/objects")
        .join(&id[..2])
        .join(&id[2..]);
    fs::remove_file(&path).unwrap();
    fs::write(&path, loose(kind, content)).unwrap();
}

fn texts(read: &Value) -> Vec<String> {
    let hunks = read["hunks"].as_array().unwrap();
    let lines = hunks
        .iter()
        .flat_map(|hunk| hunk["lines"].as_array().unwrap());
    lines
        .map(|line| line["text"].as_str().unwrap().to_owned())
        .collect()
}

/// Records that the intake read `head` as the head of pull request #7.
pub(super) fn intake_reads(setup: &Setup, id: &str, head: &str) {
    let data = json!({ "repo": "owner/repo", "pull_request": 7, "head_sha": head });
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           (?1, 'github.pull_request.synchronize', 'owner/repo#7', '2026-11-17T11:00:00Z',
            ?2, '[]', 'ignored')",
        [id, &data.to_string()],
    )
    .unwrap();
}

#[test]
fn a_blob_or_a_tree_planted_in_the_clone_under_a_real_id_changes_nothing() {
    let mut setup = Setup::new("diff-planted", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = repo.change();
    // Git does not check a loose object's id on this read: the clone would show the decoy.
    let blob = git(&repo.clone, &["rev-parse", &format!("{head}:a.txt")]);
    plant(&repo, &blob, "blob", b"fix a typo\n");
    let tree = git(&repo.clone, &["rev-parse", &format!("{head}^{{tree}}")]);
    let base_tree = harness::command("git")
        .args(["-C", repo.clone.to_str().unwrap(), "cat-file", "tree"])
        .arg(format!("{base}^{{tree}}"))
        .output()
        .unwrap()
        .stdout;
    plant(&repo, &tree, "tree", &base_tree);
    let planted = git(&repo.clone, &["diff", "--name-only", &base, &head]);
    assert_eq!(planted, "", "the planted tree hides the branch's files");
    let address = serve(&mut setup);

    let files = api(&address, "/api/tasks/1/files");
    let edited = api(
        &address,
        &format!("/api/tasks/1/diff?path=a.txt&base={base}&head={head}"),
    );

    assert_eq!((&files["total"], &files["head"]), (&json!(5), &json!(head)));
    assert!(texts(&edited).contains(&"ten".to_owned()), "{edited}");
    assert!(
        !texts(&edited).contains(&"fix a typo".to_owned()),
        "{edited}"
    );
}

#[test]
fn a_base_moved_in_the_clone_moves_no_base() {
    let mut setup = Setup::new("diff-moved-base", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = repo.change();
    // An agent's commit on top of the branch, as origin/main: it would hide the branch's files.
    let tree = git(&repo.clone, &["rev-parse", &format!("{head}^{{tree}}")]);
    let moved = git(
        &repo.clone,
        &["commit-tree", &tree, "-p", &head, "-m", "agent"],
    );
    git(
        &repo.clone,
        &["update-ref", "refs/remotes/origin/main", &moved],
    );
    let address = serve(&mut setup);

    let diff = fetched(&address, "/api/tasks/1")["diff"].clone();

    assert_eq!(
        (&diff["base"], &diff["head"], &diff["files"]),
        (&json!(base), &json!(head), &json!(5)),
        "{diff}"
    );
}

#[test]
fn a_force_push_shows_the_new_head_and_the_old_pair_still_reads() {
    let mut setup = Setup::new("diff-force-push", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let old = repo.change();
    let address = serve(&mut setup);
    assert_eq!(api(&address, "/api/tasks/1/files")["head"], json!(old));
    fs::write(repo.worktree.join("added.txt"), "rewritten\n").unwrap();
    git(
        &repo.worktree,
        &["commit", "--quiet", "--all", "--amend", "-m", "again"],
    );
    let new = git(&repo.worktree, &["rev-parse", "HEAD"]);
    repo.push();
    intake_reads(&setup, "pushed", &new);

    let files = api(&address, "/api/tasks/1/files");
    let before = api(
        &address,
        &format!("/api/tasks/1/files?base={base}&head={old}"),
    );

    assert_eq!((&files["head"], &files["total"]), (&json!(new), &json!(5)));
    assert_eq!(
        (&before["head"], &before["total"]),
        (&json!(old), &json!(5))
    );
}

#[test]
fn a_deleted_branch_or_a_forks_head_reads_from_the_pull_requests_ref() {
    let mut setup = Setup::new("diff-pull-ref", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    // The branch is deleted after the merge, or lives in a fork: GitHub keeps refs/pull/7/head.
    git(&repo.github, &["update-ref", "-d", "refs/heads/priory/1"]);
    let address = serve(&mut setup);

    let diff = fetched(&address, "/api/tasks/1")["diff"].clone();

    assert_eq!(
        (&diff["source"], &diff["head"], &diff["files"]),
        (&json!("pull_request"), &json!(head), &json!(5)),
        "{diff}"
    );
}

#[test]
fn a_task_without_a_pull_request_reads_its_pushed_branch_or_says_it_is_not_pushed() {
    let mut setup = Setup::new("diff-no-pull", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("DELETE FROM pull_requests", []).unwrap();
    db.execute(
        "UPDATE tasks SET repo = 'owner/repo', branch = 'priory/2' WHERE id = 2",
        [],
    )
    .unwrap();
    drop(db);
    let address = serve(&mut setup);

    let pushed = fetched(&address, "/api/tasks/1")["diff"].clone();
    let unpushed = fetched(&address, "/api/tasks/2")["diff"].clone();

    assert_eq!(
        (&pushed["source"], &pushed["onto"], &pushed["head"]),
        (&json!("branch"), &json!("main"), &json!(head)),
        "{pushed}"
    );
    assert_eq!(
        unpushed,
        json!({ "state": "none", "reason": "branch priory/2 is not on GitHub yet" })
    );
}

#[test]
fn a_commit_not_on_github_yet_is_named_and_the_pushed_head_shows() {
    let mut setup = Setup::new("diff-unpushed", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let pushed = repo.change();
    let local = repo.commit(&repo.worktree, &[("later.txt", b"local\n")], "later");
    let address = serve(&mut setup);

    let diff = fetched(&address, "/api/tasks/1")["diff"].clone();

    assert_eq!((&diff["head"], &diff["files"]), (&json!(pushed), &json!(5)));
    let sentence = format!(
        "commit {} is in the clone and not on GitHub yet: this is the pushed head {}",
        &local[..12],
        &pushed[..12]
    );
    assert_eq!(
        diff["github"],
        json!({ "head": pushed, "compared": true, "differs": [sentence] })
    );
}

#[test]
fn with_github_out_of_reach_a_read_says_why_or_shows_the_last_fetch_with_its_error() {
    let mut setup = Setup::new("diff-offline", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let away = setup.dir.join("github-away");
    fs::rename(setup.dir.join("github"), &away).unwrap();
    let address = serve(&mut setup);
    let never = api(&address, "/api/tasks/1")["diff"].clone();
    fs::rename(&away, setup.dir.join("github")).unwrap();
    intake_reads(&setup, "back", &head);
    let fetched = api(&address, "/api/tasks/1/files");
    fs::rename(setup.dir.join("github"), &away).unwrap();
    intake_reads(&setup, "moved", &"f".repeat(40));

    let last = api(&address, "/api/tasks/1/files");

    assert_eq!(
        never,
        json!({ "state": "failed", "reason": "Priory could not fetch the diff from GitHub" })
    );
    assert_eq!(fetched["fetched"]["error"], json!(null), "{fetched}");
    assert_eq!(
        (&last["head"], &last["total"], &last["fetched"]["error"]),
        (
            &json!(head),
            &json!(5),
            &json!("Priory could not fetch the diff from GitHub")
        ),
        "{last}"
    );
    assert!(last["fetched"]["age_s"].is_u64(), "{last}");
}

#[test]
fn the_clones_config_runs_nothing_and_points_the_fetch_nowhere_else() {
    let mut setup = Setup::new("diff-clone-config", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let (script, ran) = marker(&setup.dir);
    let elsewhere = setup.dir.join("elsewhere.git");
    git(
        &setup.dir,
        &["init", "--quiet", "--bare", elsewhere.to_str().unwrap()],
    );
    for (key, value) in [
        ("core.sshCommand", script.as_str()),
        ("credential.helper", &format!("!{script}")),
        ("remote.origin.url", "ssh://example.invalid/repo"),
        ("uploadpack.packObjectsHook", &script),
        ("core.fsmonitor", &script),
    ] {
        git(&repo.clone, &["config", key, value]);
    }
    let elsewhere = format!("url.file://{}.insteadOf", elsewhere.display());
    git(
        &repo.clone,
        &["config", &elsewhere, "https://github.com/owner/repo.git"],
    );
    let address = setup.listen(serving(&setup));

    let diff = fetched(&address, "/api/tasks/1")["diff"].clone();

    assert_eq!(
        (&diff["head"], &diff["files"]),
        (&json!(head), &json!(5)),
        "{diff}"
    );
    assert!(
        !ran.exists(),
        "{}",
        fs::read_to_string(&ran).unwrap_or_default()
    );
}

#[test]
fn a_fifo_in_the_clones_refs_holds_no_read_past_a_second() {
    let mut setup = Setup::new("diff-clone-fifo", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    // Git blocks on opening a FIFO for reading, as a jailed run can plant one.
    let packed = repo.clone.join(".git/packed-refs");
    let _ = fs::remove_file(&packed);
    let made = harness::command("mkfifo").arg(&packed).status().unwrap();
    assert!(made.success());
    let address = serve(&mut setup);

    let started = std::time::Instant::now();
    let reads: Vec<Value> = (0..3)
        .map(|_| api(&address, "/api/tasks/1/files"))
        .collect();

    // Before the clone's read had its own 1 s and its failure kept, each read took 10 s.
    assert!(started.elapsed().as_secs() < 6, "{:?}", started.elapsed());
    for read in reads {
        assert_eq!(
            (&read["head"], &read["github"]["compared"]),
            (&json!(head), &json!(false)),
            "{read}"
        );
    }
}

#[test]
fn a_pack_a_cut_fetch_left_is_deleted_before_the_next_fetch() {
    let mut setup = Setup::new("diff-partial-pack", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let address = serve(&mut setup);
    assert_eq!(api(&address, "/api/tasks/1/files")["head"], json!(head));
    let partial = repo.mirror.join("objects/pack/tmp_pack_cut");
    fs::write(&partial, vec![0; 1 << 20]).unwrap();
    intake_reads(&setup, "pushed", &"f".repeat(40));

    let files = api(&address, "/api/tasks/1/files");

    assert_eq!(files["head"], json!(head), "{files}");
    assert!(!partial.exists(), "the partial pack is still there");
}

#[test]
fn an_old_history_with_a_zero_padded_mode_is_fetched() {
    let mut setup = Setup::new("diff-zero-padded", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    // A tree git before 1.5 could write: a folder's mode as 040000.
    let tree = git(&repo.clone, &["rev-parse", "main^{tree}"]);
    let mut raw = b"040000 sub\0".to_vec();
    raw.extend((0..20).map(|at| u8::from_str_radix(&tree[2 * at..2 * at + 2], 16).unwrap()));
    let entry = setup.dir.join("old-tree");
    fs::write(&entry, raw).unwrap();
    let padded = git(
        &repo.clone,
        &[
            "hash-object",
            "--literally",
            "-t",
            "tree",
            "-w",
            entry.to_str().unwrap(),
        ],
    );
    let old = git(
        &repo.clone,
        &["commit-tree", &padded, "-p", "main", "-m", "old"],
    );
    git(&repo.clone, &["update-ref", "refs/heads/main", &old]);
    repo.publish();
    let head = repo.change();
    let address = serve(&mut setup);

    let diff = fetched(&address, "/api/tasks/1")["diff"].clone();

    assert_eq!(
        (&diff["state"], &diff["head"]),
        (&json!("ready"), &json!(head)),
        "{diff}"
    );
}
