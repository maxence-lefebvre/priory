use super::*;
use proptest::prelude::*;

fn listening(path: &Path) {
    while !path.exists() {
        std::thread::sleep(Duration::from_millis(10));
    }
}

const UNREAD: &str = r#"{"Err":"unreadable line: unknown field `call`"}"#;

/// A socket file that refuses every connection, as a stopped daemon's does, in a fresh folder.
fn refusing(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("d.sock");
    drop(UnixListener::bind(&path).unwrap());
    // A child another test spawns keeps the listener open until its exec closes it.
    let deadline = crate::clock::stopwatch() + Duration::from_secs(10);
    while UnixStream::connect(&path).is_ok_and(|_| crate::clock::stopwatch() < deadline) {
        std::thread::yield_now();
    }
    path
}

/// A Priory home with a clone of `o/n` from a local bare origin, and task 1's worktree on
/// `priory/1`, made by `worktree`.
struct Home {
    dir: PathBuf,
}

/// Git in `dir` with a fixed identity, failing the test when it fails.
fn sh(dir: &Path, args: &[&str]) -> String {
    run(git(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args))
    .unwrap()
    .trim()
    .to_owned()
}

fn commit(dir: &Path, file: &str, text: &str) -> String {
    fs::write(dir.join(file), text).unwrap();
    sh(dir, &["add", file]);
    sh(dir, &["commit", "--quiet", "-m", file]);
    sh(dir, &["rev-parse", "HEAD"])
}

impl Home {
    fn new(name: &str) -> Home {
        // Unique per Home, so two tests that pass one name never share a folder.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("priory-recover-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let origin = dir.join("origin.git");
        let seed = dir.join("seed");
        fs::create_dir_all(&seed).unwrap();
        sh(
            &dir,
            &["init", "--quiet", "--bare", "-b", "main", "origin.git"],
        );
        sh(&seed, &["init", "--quiet", "-b", "main"]);
        commit(&seed, "README.md", "one\n");
        sh(
            &seed,
            &["push", "--quiet", origin.to_str().unwrap(), "main"],
        );
        let clone = dir.join("home/repos/o/n");
        fs::create_dir_all(clone.parent().unwrap()).unwrap();
        sh(
            &dir,
            &[
                "clone",
                "--quiet",
                "--no-checkout",
                origin.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        let home = Home { dir };
        // By hand: `worktree` would read GitHub's `o/n` for a new one.
        let tree = home.tree();
        let start = ["worktree", "add", "--quiet", "--no-track", "-b", "priory/1"];
        let path = [tree.to_str().unwrap(), "origin/HEAD"];
        sh(&clone, &[&start[..], &path[..]].concat());
        home
    }

    fn home(&self) -> PathBuf {
        self.dir.join("home")
    }

    fn tree(&self) -> PathBuf {
        self.home().join("worktrees/o/n/1")
    }

    fn again(&self) -> Result<Added, String> {
        worktree(&self.home(), "o/n", "1", None, true, false).map(|(_, _, added)| added)
    }
}

std::thread_local! {
    /// The folder that stands in for GitHub on this test's thread: it holds `<owner>/<name>.git`.
    pub(super) static GITHUB: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

mod fetch;
mod harness;
mod hooks;
mod worktrees;

#[test]
fn a_post_gives_up_on_a_connection_and_on_a_silent_answer() {
    let command = post("http://127.0.0.1:4318/v1/traces", Path::new("body.json"));
    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let after = |flag: &str| {
        let at = args.iter().position(|arg| arg == flag);
        at.and_then(|at| args.get(at + 1)).cloned()
    };
    assert_eq!(
        after("--connect-timeout").as_deref(),
        Some("10"),
        "{args:?}"
    );
    let max = command_timeout().as_secs().max(1).to_string();
    assert_eq!(after("--max-time"), Some(max), "{args:?}");
}
