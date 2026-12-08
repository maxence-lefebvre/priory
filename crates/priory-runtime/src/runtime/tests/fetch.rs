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
