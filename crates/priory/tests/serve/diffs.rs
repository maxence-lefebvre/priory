//! A task's diff over HTTP: its totals on the task, its files and one file's hunks
//! (docs/reference/serve.md, "Diff").

use super::*;
use std::os::unix::fs::PermissionsExt;

/// Git as the tests set repositories up, with a fixed author.
pub(super) fn git(dir: &Path, args: &[&str]) -> String {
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
/// `priory/1`, whose pull request #7 goes into `main`. `github` is a bare repository that git's
/// `insteadOf` serves for GitHub's. Each commit's files come from `files`.
pub(super) struct Repo {
    pub(super) clone: PathBuf,
    pub(super) worktree: PathBuf,
    pub(super) github: PathBuf,
    /// The mirror the server fetches into.
    pub(super) mirror: PathBuf,
}

impl Repo {
    pub(super) fn new(setup: &Setup) -> Repo {
        let clone = setup.dir.join("home/repos/owner/repo");
        let worktree = setup.dir.join("home/worktrees/owner/repo/1");
        let github = setup.dir.join("github/owner/repo.git");
        let mirror = setup.dir.join("home/diffs/owner/repo.git");
        for dir in [&clone, &worktree, &github, &mirror] {
            let _ = fs::remove_dir_all(dir);
        }
        fs::create_dir_all(&clone).unwrap();
        fs::create_dir_all(&github).unwrap();
        git(&clone, &["init", "--quiet", "--initial-branch=main"]);
        git(
            &github,
            &["init", "--quiet", "--bare", "--initial-branch=main"],
        );
        let repo = Repo {
            clone,
            worktree,
            github,
            mirror,
        };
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
    pub(super) fn commit(&self, dir: &Path, files: &[(&str, &[u8])], message: &str) -> String {
        for (path, bytes) in files {
            fs::write(dir.join(path), bytes).unwrap();
        }
        git(dir, &["add", "--all"]);
        git(dir, &["commit", "--quiet", "--message", message]);
        git(dir, &["rev-parse", "HEAD"])
    }

    /// Pushes the clone's `main` to GitHub, and sets `origin/main` and `origin/HEAD` to it, as a
    /// fetch would.
    pub(super) fn publish(&self) {
        self.push_as(&["main:refs/heads/main"]);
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

    /// Force-pushes the clone's `refspecs` to GitHub.
    pub(super) fn push_as(&self, refspecs: &[&str]) {
        let github = self.github.to_str().unwrap();
        let mut args = vec!["push", "--quiet", "--force", github];
        args.extend(refspecs);
        git(&self.clone, &args);
    }

    /// Pushes the task's branch to GitHub, and to its pull request's head.
    pub(super) fn push(&self) {
        self.push_as(&["priory/1:refs/heads/priory/1", "priory/1:refs/pull/7/head"]);
    }

    /// The branch's change, pushed: an edit, an added, a renamed, a binary and a deleted file.
    pub(super) fn change(&self) -> String {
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
        );
        self.push();
        git(&self.worktree, &["rev-parse", "HEAD"])
    }
}

/// `priory serve` with GitHub's address served by the test's bare repositories.
pub(super) fn serving(setup: &Setup) -> Command {
    let mut command = setup.command();
    command
        .env("GIT_CONFIG_COUNT", "1")
        .env(
            "GIT_CONFIG_KEY_0",
            format!(
                "url.file://{}/.insteadOf",
                setup.dir.join("github").display()
            ),
        )
        .env("GIT_CONFIG_VALUE_0", "https://github.com/")
        .args(["serve", &setup.factory()]);
    command
}

pub(super) fn serve(setup: &mut Setup) -> String {
    let command = serving(setup);
    setup.listen(command)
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
    let address = serve(&mut setup);

    let mut task = fetched(&address, "/api/tasks/1");
    let files = api(&address, "/api/tasks/1/files");
    let at = format!("base={base}&head={head}");
    let fetched = task["diff"]
        .as_object_mut()
        .unwrap()
        .remove("fetched")
        .unwrap();
    let edited = api(&address, &format!("/api/tasks/1/diff?path=a.txt&{at}"));
    let renamed = api(&address, &format!("/api/tasks/1/diff?path=new.txt&{at}"));
    let binary = api(&address, &format!("/api/tasks/1/diff?path=bin.dat&{at}"));

    assert_eq!(
        task["diff"],
        json!({
            "state": "ready", "source": "pull_request", "onto": "main", "base": base, "head": head,
            "github": { "head": head, "compared": true, "differs": [] },
            "files": 5, "added": 4, "deleted": 2, "binary": 1,
        })
    );
    assert_eq!(fetched["error"], json!(null), "{fetched}");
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
    let address = serve(&mut setup);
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
        // This runner's own task by its key reads as by its number.
        "/api/tasks/cli%3Adocs-1/files".to_owned(),
    ]
    .map(|path| get(&address, &path, Some(TOKEN)));

    let statuses = refused.each_ref().map(|(status, _)| *status);
    assert_eq!(
        statuses,
        [404, 400, 404, 400, 400, 400, 404, 404, 200],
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
    repo.push();
    let address = serve(&mut setup);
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
    // Git reads a file over 8 MB as binary, without its lines.
    assert_eq!(
        (&huge["too_large"], &huge["hunks"], &huge["binary"]),
        (&json!(true), &json!([]), &json!(true))
    );
}

/// `read`'s hunks as git prints them, from `@@` on, each line ending in `\n`.
fn rebuilt(read: &Value) -> String {
    let range = |start: u64, lines: u64| {
        let start = if lines == 0 { start - 1 } else { start };
        match lines {
            1 => format!("{start}"),
            _ => format!("{start},{lines}"),
        }
    };
    let mut text = String::new();
    for hunk in read["hunks"].as_array().unwrap() {
        let number = |name: &str| hunk[name].as_u64().unwrap();
        let header = hunk["header"].as_str().unwrap();
        text += &format!(
            "@@ -{} +{} @@{}{header}\n",
            range(number("old_start"), number("old_lines")),
            range(number("new_start"), number("new_lines")),
            if header.is_empty() { "" } else { " " },
        );
        for line in hunk["lines"].as_array().unwrap() {
            let mark = match line["kind"].as_str().unwrap() {
                "add" => '+',
                "delete" => '-',
                _ => ' ',
            };
            text += &format!("{mark}{}\n", line["text"].as_str().unwrap());
            if line["no_newline"] == true {
                text += "\\ No newline at end of file\n";
            }
        }
    }
    text
}

/// The hunk lines of git's own patch of `paths`, in the sections that end at `paths[0]`.
fn printed(repo: &Repo, base: &str, head: &str, paths: &[&str]) -> String {
    let end = format!(" b/{}\n", paths[0]);
    let mut args = vec!["diff", "--find-renames", base, head, "--"];
    args.extend(paths);
    let output = harness::command("git")
        .arg("-C")
        .arg(&repo.clone)
        .args(&args)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let mut hunks = String::new();
    let (mut wanted, mut inside) = (false, false);
    for line in text.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            (wanted, inside) = (line.ends_with(&end), false);
        }
        inside |= line.starts_with("@@");
        if wanted && inside {
            hunks += line;
        }
    }
    hunks
}

#[test]
fn each_files_hunks_rebuild_the_patch_git_prints() {
    let mut setup = Setup::new("diff-rebuilt", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let shared = numbered(1..=20);
    repo.commit(
        &repo.clone,
        &[
            ("lib", shared.as_bytes()),
            ("link", b"was a file\n"),
            ("run.sh", b"echo\n"),
            ("crlf.txt", b"one\r\ntwo\r\n"),
            ("tail.txt", b"a\nb"),
        ],
        "more",
    );
    repo.publish();
    git(&repo.worktree, &["merge", "--quiet", "main"]);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    // lib moves to src/lib, and a new lib/other takes its old name as a folder.
    git(&repo.worktree, &["mv", "lib", "lib.moved"]);
    fs::create_dir_all(repo.worktree.join("src")).unwrap();
    git(&repo.worktree, &["mv", "lib.moved", "src/lib"]);
    fs::create_dir_all(repo.worktree.join("lib")).unwrap();
    fs::remove_file(repo.worktree.join("link")).unwrap();
    std::os::unix::fs::symlink("run.sh", repo.worktree.join("link")).unwrap();
    let script = repo.worktree.join("run.sh");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let head = repo.commit(
        &repo.worktree,
        &[
            ("src/lib", shared.replace("\n7\n", "\nseven\n").as_bytes()),
            ("lib/other", b"other\n"),
            ("crlf.txt", b"one\r\n2\r\n"),
            ("tail.txt", b"a\nc"),
        ],
        "shapes",
    );
    repo.push();
    let address = serve(&mut setup);
    let files = api(
        &address,
        &format!("/api/tasks/1/files?base={base}&head={head}"),
    );
    let file = |path: &str| {
        let files = files["files"].as_array().unwrap();
        files
            .iter()
            .find(|file| file["path"] == path)
            .unwrap()
            .clone()
    };
    let read = |path: &str| {
        let path = path.replace('/', "%2F");
        api(
            &address,
            &format!("/api/tasks/1/diff?path={path}&base={base}&head={head}"),
        )
    };

    let moved = file("src/lib");
    assert_eq!(
        (&moved["old_path"], &moved["status"]),
        (&json!("lib"), &json!("renamed"))
    );
    assert!(moved["similarity"].as_u64().unwrap() > 50, "{moved}");
    let link = file("link");
    assert_eq!(
        (&link["status"], &link["old_mode"], &link["new_mode"]),
        (&json!("type_changed"), &json!("100644"), &json!("120000"))
    );
    let run = file("run.sh");
    assert_eq!(
        (&run["old_mode"], &run["new_mode"]),
        (&json!("100644"), &json!("100755"))
    );
    for (path, paths) in [
        ("src/lib", &["src/lib", "lib"][..]),
        ("lib/other", &["lib/other"]),
        ("link", &["link"]),
        ("crlf.txt", &["crlf.txt"]),
        ("tail.txt", &["tail.txt"]),
    ] {
        let read = read(path);
        assert_eq!(
            rebuilt(&read),
            printed(&repo, &base, &head, paths),
            "{path}: {read}"
        );
    }
    assert_eq!(read("run.sh")["hunks"], json!([]));
}

/// A script that notes each run in `ran` under `dir`, and that file.
pub(super) fn marker(dir: &Path) -> (String, PathBuf) {
    let marker = dir.join("ran");
    let script = dir.join("hostile.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$0 $*\" >> {}\nexit 0\n",
            marker.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    (script.to_str().unwrap().to_owned(), marker)
}

#[test]
fn the_repository_and_the_environment_cannot_make_a_diff_run_a_program_or_show_another() {
    let mut setup = Setup::new("diff-hostile", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    // The branch carries an attribute that names a diff driver; the clone's config sets it next.
    fs::write(repo.worktree.join(".gitattributes"), "* diff=hostile\n").unwrap();
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = repo.change();
    // A worktree file git would block on, were it read.
    fs::remove_file(repo.worktree.join(".gitattributes")).unwrap();
    let made = harness::command("mkfifo")
        .arg(repo.worktree.join(".gitattributes"))
        .status()
        .unwrap();
    assert!(made.success());
    // A replace object shows another blob under the real head, and a graft another history.
    let decoy = setup.dir.join("decoy");
    fs::write(&decoy, "fix a typo\n").unwrap();
    let decoy = git(&repo.clone, &["hash-object", "-w", decoy.to_str().unwrap()]);
    let real = git(&repo.clone, &["rev-parse", &format!("{head}:a.txt")]);
    git(&repo.clone, &["replace", &real, &decoy]);
    fs::write(repo.clone.join(".git/info/grafts"), format!("{head}\n")).unwrap();
    let (script, marker) = marker(&setup.dir);
    let hooks = setup.dir.join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    for hook in [
        "reference-transaction",
        "post-checkout",
        "post-index-change",
    ] {
        std::os::unix::fs::symlink(&script, hooks.join(hook)).unwrap();
    }
    for (key, value) in [
        ("diff.external", script.as_str()),
        ("diff.hostile.textconv", &script),
        ("diff.hostile.command", &script),
        ("core.pager", &script),
        ("core.fsmonitor", &script),
        ("core.hooksPath", hooks.to_str().unwrap()),
    ] {
        git(&repo.clone, &["config", key, value]);
    }
    let global = setup.dir.join("global.gitconfig");
    fs::write(&global, format!("[diff]\n\texternal = {script}\n")).unwrap();
    let mut command = serving(&setup);
    command
        .env("GIT_EXTERNAL_DIFF", &script)
        .env("GIT_CONFIG_GLOBAL", &global);
    let address = setup.listen(command);

    let started = std::time::Instant::now();
    let task = api(&address, "/api/tasks/1");
    let edited = api(
        &address,
        &format!("/api/tasks/1/diff?path=a.txt&base={base}&head={head}"),
    );

    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    assert_eq!(
        (&task["diff"]["files"], &task["diff"]["base"]),
        (&json!(6), &json!(base)),
        "{task}"
    );
    let texts: Vec<_> = edited["hunks"][0]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["text"].as_str().unwrap().to_owned())
        .collect();
    assert!(texts.contains(&"ten".to_owned()), "{edited}");
    assert!(!texts.contains(&"fix a typo".to_owned()), "{edited}");
    assert!(
        !marker.exists(),
        "{}",
        fs::read_to_string(&marker).unwrap_or_default()
    );
}

#[test]
fn a_missing_object_is_never_fetched() {
    let mut setup = Setup::new("diff-lazy", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.commit(&repo.worktree, &[("far.txt", b"from far away\n")], "far");
    repo.push();
    // The mirror holds both commits, as a fetch leaves them, but one blob is gone.
    fs::create_dir_all(&repo.mirror).unwrap();
    git(&repo.mirror, &["init", "--quiet", "--bare"]);
    let mirror = repo.mirror.to_str().unwrap();
    git(
        &repo.clone,
        &[
            "push",
            "--quiet",
            mirror,
            "main:refs/x/base",
            "priory/1:refs/x/head",
        ],
    );
    let blob = git(&repo.clone, &["rev-parse", &format!("{head}:far.txt")]);
    let objects = repo.mirror.join("objects");
    fs::remove_file(objects.join(&blob[..2]).join(&blob[2..])).unwrap();
    // A partial clone fetches a missing object from its promisor remote, over ssh here.
    let (script, marker) = marker(&setup.dir);
    for (key, value) in [
        ("core.repositoryformatversion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.url", "ssh://example.invalid/repo"),
        ("remote.origin.promisor", "true"),
        ("core.sshCommand", &script),
    ] {
        git(&repo.mirror, &["config", key, value]);
    }
    let address = serve(&mut setup);

    let task = api(&address, "/api/tasks/1");

    assert_eq!(
        task["diff"],
        json!({ "state": "failed", "reason": "git could not read the diff" })
    );
    assert!(
        !marker.exists(),
        "{}",
        fs::read_to_string(&marker).unwrap_or_default()
    );
}

#[test]
fn the_diff_is_githubs_whatever_is_left_of_the_worktree_and_of_the_clones_branch() {
    let mut setup = Setup::new("diff-gone", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    let address = serve(&mut setup);

    // A failed removal leaves the worktree's folder without its git folder.
    fs::remove_dir_all(repo.clone.join(".git/worktrees/1")).unwrap();
    let orphaned = fetched(&address, "/api/tasks/1");
    fs::remove_dir_all(&repo.worktree).unwrap();
    git(&repo.clone, &["worktree", "prune"]);
    git(&repo.clone, &["branch", "--quiet", "-D", "priory/1"]);
    let files = api(&address, "/api/tasks/1/files");

    assert_eq!(
        (&orphaned["diff"]["head"], &orphaned["diff"]["files"]),
        (&json!(head), &json!(5)),
        "{}",
        orphaned["diff"]
    );
    assert_eq!(
        (
            &files["head"],
            &files["total"],
            &files["github"]["compared"]
        ),
        (&json!(head), &json!(5), &json!(false)),
        "{files}"
    );
}

#[test]
fn the_base_comes_from_the_branchs_own_pull_request_and_the_read_says_where_github_differs() {
    let mut setup = Setup::new("diff-github", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = repo.change();
    repo.push_as(&["main:refs/heads/release"]);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    // The task's stack has a later pull request, of another branch, into another base.
    db.execute(
        "INSERT INTO pull_requests (task, resource, branch, base)
         VALUES (1, 'github:owner/repo#8', 'priory/1-next', 'other')",
        [],
    )
    .unwrap();
    // GitHub moved #7 onto release. The intake last read another head, so the read fetches.
    let data = json!({
        "repo": "owner/repo", "pull_request": 7, "base_branch": "release",
        "head_sha": "f".repeat(40), "base_sha": "e".repeat(40),
    });
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           ('edited', 'github.pull_request.edited', 'owner/repo#7', '2026-11-17T11:00:00Z',
            ?1, '[]', 'ignored')",
        [data.to_string()],
    )
    .unwrap();
    drop(db);
    let address = serve(&mut setup);

    let diff = fetched(&address, "/api/tasks/1")["diff"].clone();
    let files = api(&address, "/api/tasks/1/files");

    assert_eq!(
        (&diff["onto"], &diff["head"]),
        (&json!("release"), &json!(head)),
        "{diff}"
    );
    assert_eq!(
        diff["github"],
        json!({ "head": head, "compared": true, "differs": [] })
    );
    assert_eq!(files["github"], diff["github"]);
}

/// Sets `path` in `dir`'s index to a submodule at commit `sha`.
fn gitlink(dir: &Path, path: &str, sha: &str) {
    git(
        dir,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sha},{path}"),
        ],
    );
}

#[test]
fn a_submodule_bump_shows_whatever_gitmodules_says_to_ignore() {
    let mut setup = Setup::new("diff-submodule", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let old = git(&repo.clone, &["rev-parse", "main"]);
    // The clone's HEAD says to ignore every change of the submodule.
    let modules = "[submodule \"sub\"]\n\tpath = sub\n\turl = ../sub\n\tignore = all\n";
    fs::write(repo.clone.join(".gitmodules"), modules).unwrap();
    git(&repo.clone, &["add", ".gitmodules"]);
    gitlink(&repo.clone, "sub", &old);
    // A gitlink has no folder here, so the commits take the index as it is.
    git(&repo.clone, &["commit", "--quiet", "--message", "sub"]);
    let base = git(&repo.clone, &["rev-parse", "HEAD"]);
    repo.publish();
    git(&repo.worktree, &["merge", "--quiet", "main"]);
    gitlink(&repo.worktree, "sub", &"1".repeat(40));
    git(&repo.worktree, &["commit", "--quiet", "--message", "bump"]);
    repo.push();
    let head = git(&repo.worktree, &["rev-parse", "HEAD"]);
    let address = serve(&mut setup);

    let files = api(
        &address,
        &format!("/api/tasks/1/files?base={base}&head={head}"),
    );

    let paths: Vec<_> = files["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| &file["path"])
        .collect();
    assert_eq!(paths, [&json!("sub")], "{files}");
}

/// `graph`, a commit graph of version 1 with SHA-1 ids, with `commit`'s first parent set to
/// `parent`, as an agent could write it into the clone.
fn forge_parent(graph: &Path, commit: &str, parent: &str) {
    let mut bytes = fs::read(graph).unwrap();
    let chunks = usize::from(bytes[6]);
    let offset = |id: &[u8]| {
        let entry = (0..=chunks)
            .map(|at| 8 + 12 * at)
            .find(|e| &bytes[*e..e + 4] == id)
            .unwrap();
        usize::try_from(u64::from_be_bytes(
            bytes[entry + 4..entry + 12].try_into().unwrap(),
        ))
        .unwrap()
    };
    let (ids, data) = (offset(b"OIDL"), offset(b"CDAT"));
    let index = |sha: &str| {
        let wanted: Vec<u8> = (0..20)
            .map(|at| u8::from_str_radix(&sha[2 * at..2 * at + 2], 16).unwrap())
            .collect();
        (0..(data - ids) / 20)
            .find(|at| bytes[ids + 20 * at..ids + 20 * at + 20] == wanted[..])
            .unwrap()
    };
    let (at, to) = (index(commit), index(parent));
    let slot = data + 36 * at + 20;
    bytes[slot..slot + 4].copy_from_slice(&u32::try_from(to).unwrap().to_be_bytes());
    let _ = fs::remove_file(graph);
    fs::write(graph, bytes).unwrap();
}

#[test]
fn a_forged_commit_graph_moves_no_merge_base() {
    let mut setup = Setup::new("diff-graph", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = repo.change();
    let moved = repo.commit(&repo.clone, &[("main_only.txt", b"later\n")], "later");
    repo.publish();
    git(&repo.clone, &["commit-graph", "write", "--reachable"]);
    // The branch's commit now names main's new tip as its parent.
    forge_parent(
        &repo.clone.join(".git/objects/info/commit-graph"),
        &head,
        &moved,
    );
    let forged = git(&repo.clone, &["merge-base", "main", "priory/1"]);
    assert_eq!(forged, moved, "the forged graph moves git's own merge base");
    let address = serve(&mut setup);

    let diff = fetched(&address, "/api/tasks/1")["diff"].clone();

    assert_eq!(
        (&diff["base"], &diff["files"]),
        (&json!(base), &json!(5)),
        "{diff}"
    );
}

#[test]
fn one_files_failed_read_leaves_the_other_files_readable() {
    let mut setup = Setup::new("diff-one-failed", SERVE);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = repo.change();
    let address = serve(&mut setup);
    let at = format!("base={base}&head={head}");
    let files = api(&address, &format!("/api/tasks/1/files?{at}"));
    assert_eq!(files["total"], 5);
    // The list is kept; then one file's blob goes missing.
    let blob = git(&repo.clone, &["rev-parse", &format!("{head}:added.txt")]);
    let objects = repo.mirror.join("objects");
    // The fetch kept a pack: its objects go loose, so one of them can go missing.
    let packs = setup.dir.join("packs");
    fs::rename(objects.join("pack"), &packs).unwrap();
    fs::create_dir(objects.join("pack")).unwrap();
    for pack in fs::read_dir(&packs).unwrap().flatten() {
        if pack.path().extension().is_some_and(|ext| ext == "pack") {
            let unpacked = harness::command("git")
                .arg("-C")
                .arg(&repo.mirror)
                .arg("unpack-objects")
                .stdin(fs::File::open(pack.path()).unwrap())
                .status()
                .unwrap();
            assert!(unpacked.success());
        }
    }
    fs::remove_file(objects.join(&blob[..2]).join(&blob[2..])).unwrap();
    let read = |path: &str| {
        get(
            &address,
            &format!("/api/tasks/1/diff?path={path}&{at}"),
            Some(TOKEN),
        )
    };

    let (broken, _) = read("added.txt");
    let (edited, body) = read("a.txt");

    assert_eq!((broken, edited), (500, 200), "{body}");
}
