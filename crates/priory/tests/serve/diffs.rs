//! A task's diff over HTTP: its totals on the task, its files and one file's hunks
//! (docs/reference/serve.md, "Diff").

use super::*;
use std::os::unix::fs::PermissionsExt;

/// Git as the tests set repositories up, with a fixed author.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = harness::command("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .output()
        .unwrap();
    succeeded(&output);
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn numbered(lines: std::ops::RangeInclusive<u32>) -> String {
    lines.map(|line| format!("{line}\n")).collect()
}

/// Task 1's repository: a clone whose `main` is also `origin/main`, and the task's worktree on
/// `priory/1`, whose pull request goes into `main`. Each commit's files come from `files`.
struct Repo {
    clone: PathBuf,
    worktree: PathBuf,
}

impl Repo {
    fn new(setup: &Setup) -> Repo {
        let clone = setup.dir.join("home/repos/owner/repo");
        let worktree = setup.dir.join("home/worktrees/owner/repo/1");
        let _ = fs::remove_dir_all(&clone);
        let _ = fs::remove_dir_all(&worktree);
        fs::create_dir_all(&clone).unwrap();
        git(&clone, &["init", "--quiet", "--initial-branch=main"]);
        let repo = Repo { clone, worktree };
        repo.commit(
            &repo.clone,
            &[
                ("a.txt", numbered(1..=50).as_bytes()),
                ("old.txt", numbered(1..=30).as_bytes()),
                ("bin.dat", b"x\0y"),
                ("gone.txt", b"keep\n"),
            ],
            "base",
        );
        repo.publish();
        git(
            &repo.clone,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "priory/1",
                repo.worktree.to_str().unwrap(),
                "main",
            ],
        );
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        db.execute(
            "UPDATE tasks SET worktree = ?1, branch = 'priory/1' WHERE id = 1",
            [repo.worktree.to_str().unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO pull_requests (task, resource, branch, base)
             VALUES (1, 'github:owner/repo#7', 'priory/1', 'main')",
            [],
        )
        .unwrap();
        repo
    }

    /// Writes `files` in `dir` and commits every change there.
    fn commit(&self, dir: &Path, files: &[(&str, &[u8])], message: &str) -> String {
        for (path, bytes) in files {
            fs::write(dir.join(path), bytes).unwrap();
        }
        git(dir, &["add", "--all"]);
        git(dir, &["commit", "--quiet", "--message", message]);
        git(dir, &["rev-parse", "HEAD"])
    }

    /// Sets `origin/main` and `origin/HEAD` to the clone's `main`, as a fetch would.
    fn publish(&self) {
        git(
            &self.clone,
            &["update-ref", "refs/remotes/origin/main", "main"],
        );
        git(
            &self.clone,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
    }

    /// The branch's change: an edit, an added, a renamed, a binary and a deleted file.
    fn change(&self) -> String {
        let edited = numbered(1..=52).replace("\n10\n", "\nten\n");
        git(&self.worktree, &["mv", "old.txt", "new.txt"]);
        git(&self.worktree, &["rm", "--quiet", "gone.txt"]);
        self.commit(
            &self.worktree,
            &[
                ("a.txt", edited.as_bytes()),
                ("added.txt", b"n\n"),
                ("bin.dat", b"x\0z"),
            ],
            "change",
        )
    }
}

fn status_of(files: &Value) -> Vec<(String, Value, Value, Value, Value)> {
    let mut shown: Vec<_> = files
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            (
                file["path"].as_str().unwrap().to_owned(),
                file["old_path"].clone(),
                file["status"].clone(),
                file["added"].clone(),
                file["deleted"].clone(),
            )
        })
        .collect();
    shown.sort_by(|a, b| a.0.cmp(&b.0));
    shown
}

#[test]
fn the_diff_starts_at_the_merge_base_with_the_branch_its_pull_request_goes_into() {
    let mut setup = Setup::new("diff-files", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = repo.change();
    // main moves on: its new file is not part of the pull request's diff.
    repo.commit(&repo.clone, &[("main_only.txt", b"later\n")], "later");
    repo.publish();
    let address = setup.start(&["serve", &setup.factory()]);

    let task = api(&address, "/api/tasks/1");
    let files = api(&address, "/api/tasks/1/files");
    let at = format!("base={base}&head={head}");
    let edited = api(&address, &format!("/api/tasks/1/diff?path=a.txt&{at}"));
    let renamed = api(&address, &format!("/api/tasks/1/diff?path=new.txt&{at}"));
    let binary = api(&address, &format!("/api/tasks/1/diff?path=bin.dat&{at}"));

    assert_eq!(
        task["diff"],
        json!({
            "state": "ready", "source": "worktree", "onto": "main", "base": base, "head": head,
            "files": 5, "added": 4, "deleted": 2, "binary": 1,
        })
    );
    assert_eq!((&files["total"], &files["cut"]), (&json!(5), &json!(false)));
    assert_eq!(
        status_of(&files["files"]),
        [
            (
                "a.txt".to_owned(),
                json!(null),
                json!("modified"),
                json!(3),
                json!(1)
            ),
            (
                "added.txt".to_owned(),
                json!(null),
                json!("added"),
                json!(1),
                json!(0)
            ),
            (
                "bin.dat".to_owned(),
                json!(null),
                json!("modified"),
                json!(null),
                json!(null)
            ),
            (
                "gone.txt".to_owned(),
                json!(null),
                json!("deleted"),
                json!(0),
                json!(1)
            ),
            (
                "new.txt".to_owned(),
                json!("old.txt"),
                json!("renamed"),
                json!(0),
                json!(0)
            ),
        ]
    );
    let changed: Vec<_> = edited["hunks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|hunk| hunk["lines"].as_array().unwrap().clone())
        .filter(|line| line["kind"] != "context")
        .map(|line| {
            (
                line["kind"].clone(),
                line["old"].clone(),
                line["new"].clone(),
                line["text"].clone(),
            )
        })
        .collect();
    assert_eq!(
        changed,
        [
            (json!("delete"), json!(10), json!(null), json!("10")),
            (json!("add"), json!(null), json!(10), json!("ten")),
            (json!("add"), json!(null), json!(51), json!("51")),
            (json!("add"), json!(null), json!(52), json!("52")),
        ]
    );
    assert_eq!(edited["hunks"][0]["old_start"], 7, "{edited}");
    assert_eq!(
        (&edited["cut"], &edited["too_large"]),
        (&json!(false), &json!(false))
    );
    assert_eq!(
        (&renamed["old_path"], &renamed["status"], &renamed["hunks"]),
        (&json!("old.txt"), &json!("renamed"), &json!([]))
    );
    assert_eq!(
        (&binary["binary"], &binary["hunks"]),
        (&json!(true), &json!([]))
    );
}

#[test]
fn a_read_of_hunks_names_a_file_of_the_diff_and_both_commits() {
    let mut setup = Setup::new("diff-refusals", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = repo.change();
    let address = setup.start(&["serve", &setup.factory()]);
    let at = format!("base={base}&head={head}");

    let refused = [
        format!("/api/tasks/1/diff?path=main_only.txt&{at}"),
        format!(
            "/api/tasks/1/diff?path=a.txt&base={}&head={head}",
            &base[..7]
        ),
        format!(
            "/api/tasks/1/diff?path=a.txt&base={}&head={head}",
            "0".repeat(40)
        ),
        format!("/api/tasks/1/diff?path=a.txt&base={base}"),
        format!("/api/tasks/1/diff?path=a.txt&{at}&color=1"),
        format!("/api/tasks/1/files?base={base}"),
        "/api/tasks/9/files".to_owned(),
        "/api/tasks/elsewhere:docs-9/files".to_owned(),
    ]
    .map(|path| get(&address, &path, Some(TOKEN)));

    let statuses = refused.each_ref().map(|(status, _)| *status);
    assert_eq!(
        statuses,
        [404, 400, 404, 400, 400, 400, 404, 404],
        "{refused:?}"
    );
    assert!(
        refused[0]
            .1
            .contains("main_only.txt is not a file this diff changes"),
        "{}",
        refused[0].1
    );
    assert!(
        refused[7].1.contains("the diff stays on runner elsewhere"),
        "{}",
        refused[7].1
    );
}

#[test]
fn a_long_file_is_cut_at_its_line_and_byte_caps_and_read_again_from_next() {
    let mut setup = Setup::new("diff-cut", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let wide: String = (0..300).map(|_| format!("{}\n", "w".repeat(999))).collect();
    let head = repo.commit(
        &repo.worktree,
        &[
            ("long.txt", numbered(1..=2500).as_bytes()),
            ("wide.txt", wide.as_bytes()),
            ("huge.txt", "h".repeat(9 << 20).as_bytes()),
        ],
        "long",
    );
    let address = setup.start(&["serve", &setup.factory()]);
    let read = |path: &str, from: usize| {
        api(
            &address,
            &format!("/api/tasks/1/diff?path={path}&base={base}&head={head}&from={from}"),
        )
    };
    let lines = |read: &Value| -> Vec<Value> {
        read["hunks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|hunk| hunk["lines"].as_array().unwrap().clone())
            .collect()
    };

    let first = read("long.txt", 0);
    let rest = read("long.txt", 2000);
    let wide = read("wide.txt", 0);
    let huge = read("huge.txt", 0);

    assert_eq!(
        (&first["cut"], &first["next"]),
        (&json!(true), &json!(2000))
    );
    assert_eq!(lines(&first).len(), 2000);
    assert_eq!((&rest["cut"], &rest["next"]), (&json!(false), &json!(null)));
    let rest = lines(&rest);
    assert_eq!((rest.len(), &rest[0]["new"]), (500, &json!(2001)));
    // 262 lines of 999 bytes fit in 256 KB.
    assert_eq!((&wide["cut"], &wide["next"]), (&json!(true), &json!(262)));
    assert_eq!(
        (&huge["too_large"], &huge["hunks"], &huge["added"]),
        (&json!(true), &json!([]), &json!(1))
    );
}

#[test]
fn the_repository_and_the_environment_cannot_make_a_diff_run_a_program() {
    let mut setup = Setup::new("diff-hostile", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    // The branch carries an attribute that names a diff driver; the clone's config sets it next.
    fs::write(repo.worktree.join(".gitattributes"), "* diff=hostile\n").unwrap();
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = repo.change();
    let marker = setup.dir.join("ran");
    let script = setup.dir.join("hostile.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$0 $*\" >> {}\nexit 0\n",
            marker.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let hooks = setup.dir.join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    for hook in [
        "reference-transaction",
        "post-checkout",
        "post-index-change",
    ] {
        std::os::unix::fs::symlink(&script, hooks.join(hook)).unwrap();
    }
    let script = script.to_str().unwrap();
    for (key, value) in [
        ("diff.external", script),
        ("diff.hostile.textconv", script),
        ("diff.hostile.command", script),
        ("core.pager", script),
        ("core.fsmonitor", script),
        ("core.hooksPath", hooks.to_str().unwrap()),
    ] {
        git(&repo.clone, &["config", key, value]);
    }
    let global = setup.dir.join("global.gitconfig");
    fs::write(&global, format!("[diff]\n\texternal = {script}\n")).unwrap();
    let mut command = setup.command();
    command
        .env("GIT_EXTERNAL_DIFF", script)
        .env("GIT_CONFIG_GLOBAL", &global)
        .args(["serve", &setup.factory()]);
    let address = setup.listen(command);

    let task = api(&address, "/api/tasks/1");
    let edited = api(
        &address,
        &format!("/api/tasks/1/diff?path=a.txt&base={base}&head={head}"),
    );

    assert_eq!(task["diff"]["files"], 6, "{task}");
    assert!(edited["hunks"][0]["lines"].is_array(), "{edited}");
    assert!(
        !marker.exists(),
        "{}",
        fs::read_to_string(&marker).unwrap_or_default()
    );
}

#[test]
fn the_diff_comes_from_the_clone_once_the_worktree_is_gone_and_none_once_the_branch_is() {
    let mut setup = Setup::new("diff-gone", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let address = setup.start(&["serve", &setup.factory()]);

    fs::remove_dir_all(&repo.worktree).unwrap();
    let cloned = api(&address, "/api/tasks/1");
    git(&repo.clone, &["worktree", "prune"]);
    git(&repo.clone, &["branch", "--quiet", "-D", "priory/1"]);
    let files = api(&address, "/api/tasks/1/files");

    assert_eq!(
        (
            &cloned["diff"]["source"],
            &cloned["diff"]["head"],
            &cloned["diff"]["files"]
        ),
        (&json!("clone"), &json!(head), &json!(5))
    );
    let none = json!({ "state": "none", "reason": "branch priory/1 is gone from the clone" });
    assert_eq!(files, none);
    // The detail is shared for up to 2 s while the state does not change.
    eventually("the detail to see the branch gone", || {
        api(&address, "/api/tasks/1")["diff"] == none
    });
}
