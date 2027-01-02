use super::*;

/// A Priory home whose clone of `o/n` comes from a local bare origin that stands in for GitHub,
/// made by `worktree` for task 1.
struct Github {
    dir: PathBuf,
}

impl Drop for Github {
    fn drop(&mut self) {
        GITHUB.with(|github| github.replace(None));
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Github {
    fn new(name: &str) -> Github {
        let dir = std::env::temp_dir().join(format!("priory-fetch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("github/o")).unwrap();
        fs::create_dir_all(dir.join("seed")).unwrap();
        sh(
            &dir,
            &["init", "--quiet", "--bare", "-b", "main", "github/o/n.git"],
        );
        let github = Github { dir };
        sh(&github.seed(), &["init", "--quiet", "-b", "main"]);
        github.push("main", "README.md");
        GITHUB.with(|cell| cell.replace(Some(github.dir.join("github"))));
        assert!(matches!(github.start("1", None, false), Added::New(_)));
        github
    }

    fn seed(&self) -> PathBuf {
        self.dir.join("seed")
    }

    fn origin(&self) -> PathBuf {
        self.dir.join("github/o/n.git")
    }

    fn clone(&self) -> PathBuf {
        self.dir.join("home/repos/o/n")
    }

    /// Commits `file` in the seed on `branch` and pushes it to origin. Returns the commit.
    fn push(&self, branch: &str, file: &str) -> String {
        let seed = self.seed();
        sh(&seed, &["checkout", "--quiet", "-B", branch]);
        let commit = commit(&seed, file, &format!("{file}\n"));
        let origin = self.origin();
        sh(
            &seed,
            &[
                "push",
                "--quiet",
                "--force",
                origin.to_str().unwrap(),
                branch,
            ],
        );
        commit
    }

    fn start(&self, name: &str, from: Option<&str>, vouch: bool) -> Added {
        let home = self.dir.join("home");
        worktree(&home, "o/n", name, from, vouch, false).unwrap().2
    }

    fn fetched(&self, branch: &str) -> bool {
        let tracking = format!("refs/remotes/origin/{branch}");
        run(git(&self.clone()).args(["rev-parse", "--verify", "--quiet", &tracking])).is_ok()
    }
}

#[test]
fn a_new_task_starts_from_the_default_branch_and_fetches_no_other_branch() {
    let github = Github::new("narrow");
    let head = github.push("main", "a.txt");
    github.push("other", "b.txt");

    assert_eq!(github.start("2", None, false), Added::New(head));
    assert!(!github.fetched("other"));
}

#[test]
fn a_stacked_task_starts_from_its_unpushed_local_parent() {
    let github = Github::new("stacked");
    let parent = github.dir.join("home/worktrees/o/n/1");
    let unpushed = commit(&parent, "a.txt", "a\n");
    github.push("main", "b.txt");

    assert_eq!(
        github.start("2", Some("priory/1"), false),
        Added::New(unpushed)
    );
}

#[test]
fn a_vouched_task_starts_from_the_head_github_names_that_the_clone_lacked() {
    let github = Github::new("vouched");
    let head = github.push("main", "a.txt");
    assert!(run(git(&github.clone()).args(["cat-file", "-e", &head])).is_err());

    assert_eq!(github.start("2", None, true), Added::New(head));
}

#[test]
fn a_new_task_follows_a_default_branch_origin_renamed() {
    let github = Github::new("renamed");
    let head = github.push("trunk", "a.txt");
    let origin = github.origin();
    sh(&origin, &["symbolic-ref", "HEAD", "refs/heads/trunk"]);
    sh(&origin, &["branch", "--quiet", "-D", "main"]);

    assert_eq!(github.start("2", None, false), Added::New(head));
    let named = sh(
        &github.clone(),
        &["symbolic-ref", "refs/remotes/origin/HEAD"],
    );
    assert_eq!(named, "refs/remotes/origin/trunk");
}

#[test]
fn a_vouched_task_follows_a_new_default_branch_while_the_old_one_stays() {
    let github = Github::new("moved");
    github.push("main", "a.txt");
    let head = github.push("trunk", "b.txt");
    sh(
        &github.origin(),
        &["symbolic-ref", "HEAD", "refs/heads/trunk"],
    );

    assert_eq!(github.start("2", None, true), Added::New(head.clone()));
    let named = sh(
        &github.clone(),
        &["symbolic-ref", "refs/remotes/origin/HEAD"],
    );
    assert_eq!(named, "refs/remotes/origin/trunk");
    assert_eq!(github.start("3", None, false), Added::New(head));
}

#[test]
fn a_failed_start_names_the_fetch_error_and_the_ask_error() {
    let github = Github::new("gone");
    let origin = github.origin();
    fs::rename(&origin, origin.with_extension("moved")).unwrap();

    let home = github.dir.join("home");
    let reason = worktree(&home, "o/n", "2", None, false, false).unwrap_err();
    let (fetch, ask) = reason.split_once("; ask origin: ").expect(&reason);
    assert!(fetch.starts_with("fetch main: "), "{reason}");
    assert!(fetch.contains("refs/heads/main"), "{reason}");
    assert!(ask.contains("ls-remote"), "{reason}");
}

/// Makes the clone partial as an agent's filtered fetch in its worktree does, then fetches a commit
/// on `branch` whose blob the clone lacks. Returns that commit.
fn filtered(github: &Github, branch: &str) -> String {
    let origin = github.origin();
    sh(&origin, &["config", "uploadpack.allowFilter", "true"]);
    sh(
        &origin,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let worktree = github.dir.join("home/worktrees/o/n/1");
    sh(
        &worktree,
        &["fetch", "--quiet", "--filter=blob:none", "origin"],
    );
    let head = github.push("main", "late.txt");
    sh(&github.clone(), &["fetch", "--quiet", "origin"]);
    sh(&github.clone(), &["branch", branch, &head]);
    head
}

fn isolate(github: &Github, branch: &str, head: &str, folder: &str) -> Result<PathBuf, String> {
    let home = github.dir.join("home");
    let start = crate::cloud::Start {
        tmux: "t".into(),
        home: home.clone(),
        repo: "o/n".into(),
        worktree: home.join("worktrees/o/n/1"),
        branch: branch.into(),
        head: head.into(),
        prompt: String::new(),
        session: None,
        env: crate::script::Env::cleared(),
        account: None,
    };
    let dir = github.dir.join(folder);
    crate::cloud::isolate(&start, &dir).map(|()| dir)
}

fn partial_keys(clone: &Path) -> String {
    let keys = git(clone)
        .args(["config", "--local", "--get-regexp", "promisor|partialclone"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&keys.stdout).into_owned()
}

#[test]
fn a_cloud_start_after_an_agents_filtered_fetch_gets_the_branchs_blobs() {
    let github = Github::new("filtered");
    let head = filtered(&github, "priory/2");
    assert_ne!(partial_keys(&github.clone()), "");

    let dir = isolate(&github, "priory/2", &head, "cloud").unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("late.txt")).unwrap(),
        "late.txt\n"
    );
    assert_eq!(partial_keys(&github.clone()), "");
}

#[test]
fn an_object_origin_refuses_fails_only_a_cloud_start_that_reaches_it() {
    let github = Github::new("refused");
    let old = github.push("old", "old.txt");
    sh(&github.seed(), &["checkout", "--quiet", "main"]);
    let head = filtered(&github, "priory/2");
    sh(&github.clone(), &["branch", "priory/3", &old]);
    let origin = github.origin();
    sh(&origin, &["branch", "--quiet", "-D", "old"]);
    sh(&origin, &["gc", "--quiet", "--prune=now"]);

    let dir = isolate(&github, "priory/2", &head, "cloud").unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("late.txt")).unwrap(),
        "late.txt\n"
    );
    assert_ne!(partial_keys(&github.clone()), "");

    let reason = isolate(&github, "priory/3", &old, "old").unwrap_err();
    assert!(!reason.contains('\n'), "{reason}");
    // Under load, git may end before it relays the `remote: fatal: could not fetch` line, so the
    // clone part names either that line or upload-pack's own `fatal:` line.
    let unfilled = "; the clone stays partial: git fetch of missing objects (1): fatal: ";
    let (clone, refused) = reason.split_once(unfilled).expect(&reason);
    assert!(clone.starts_with("git clone: "), "{reason}");
    assert!(clone.contains("fatal: "), "{reason}");
    let object = refused.rsplit_once("not our ref ").expect(&reason).1;
    assert!(object.chars().all(|c| c.is_ascii_hexdigit()), "{reason}");
}

#[test]
fn two_cloud_starts_on_one_partial_clone_both_start() {
    let github = Github::new("filtered-twice");
    let head = filtered(&github, "priory/2");

    std::thread::scope(|scope| {
        let starts = ["one", "two"].map(|folder| {
            let (github, head) = (&github, &head);
            scope.spawn(move || isolate(github, "priory/2", head, folder))
        });
        for start in starts {
            start.join().unwrap().unwrap();
        }
    });
}

#[test]
fn a_checkout_of_a_partial_clone_gets_the_blobs_it_lacks() {
    let github = Github::new("filtered-checkout");
    let head = filtered(&github, "priory/2");

    let path = checkout(&github.dir.join("home"), "o/n", "s", &head).unwrap();
    assert_eq!(
        fs::read_to_string(path.join("late.txt")).unwrap(),
        "late.txt\n"
    );
}

#[test]
fn a_failed_clone_is_named_by_its_first_fatal_line() {
    let stderr = "remote: warning: lazy fetching disabled; some objects may not be available\n\
        remote: fatal: could not fetch 0264b57e from promisor remote\n\
        error: git upload-pack: git-pack-objects died with error.\n\
        fatal: git upload-pack: aborting due to possible repository corruption on the remote side.\n";

    assert_eq!(
        fatal_line(stderr),
        "remote: fatal: could not fetch 0264b57e from promisor remote"
    );
    let unrelayed = stderr.replace(
        "remote: fatal: could not fetch 0264b57e from promisor remote\n",
        "",
    );
    assert_eq!(
        fatal_line(&unrelayed),
        "fatal: git upload-pack: aborting due to possible repository corruption on the remote side."
    );
    assert_eq!(
        fatal_line("error: one\nerror: two\n"),
        "error: one; error: two"
    );
}

#[test]
fn a_failed_clone_of_a_partial_clone_says_why_it_stays_partial_with_or_without_the_remote_line() {
    let unfilled = || {
        Err(
            "git fetch of missing objects (1): fatal: git upload-pack: not our ref 37081c6"
                .to_owned(),
        )
    };
    let tail = "; the clone stays partial: git fetch of missing objects (1): fatal: git upload-pack: not our ref 37081c6";
    for cause in [
        "remote: fatal: could not fetch 0264b57e from promisor remote",
        "fatal: git upload-pack: aborting due to possible repository corruption on the remote side.",
    ] {
        let reason = stays_partial(&format!("git clone: {cause}"), unfilled());
        assert_eq!(reason, format!("git clone: {cause}{tail}"));
    }
}

#[test]
fn a_count_checkout_clones_again_when_its_count_file_names_another_repository() {
    let github = Github::new("count-moved");
    let home = github.dir.join("home");
    let old = github.push("main", "n.txt");
    let (path, counted, _) = count_checkout(&home, "o/n", "move").unwrap();
    let moved = github.dir.join("github/o/m.git");
    sh(
        &github.dir,
        &[
            "init",
            "--quiet",
            "--bare",
            "-b",
            "main",
            moved.to_str().unwrap(),
        ],
    );
    let seed = github.seed();
    let new = commit(&seed, "m.txt", "m\n");
    sh(&seed, &["push", "--quiet", moved.to_str().unwrap(), "main"]);

    let (again, recounted, branch) = count_checkout(&home, "o/m", "move").unwrap();

    assert_eq!(counted, old);
    assert_eq!(
        (again, recounted, branch),
        (path.clone(), new, "main".to_owned())
    );
    assert!(
        path.join("m.txt").exists(),
        "the checkout holds the new repository's files"
    );
}
