//! The review page's reads of a pull request no task holds (docs/reference/serve.md, "Pull
//! request").

use super::diffs::{Repo, git, serve};
use super::*;

/// A factory that names owner/repo, and only it.
const NAMED: &str = "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n\n[repos.\"owner/repo\"]\n";

/// The calls the fake gh logged.
fn gh_calls(setup: &Setup) -> Vec<String> {
    let log = fs::read_to_string(setup.dir.join("fake/gh.log")).unwrap_or_default();
    log.lines().map(str::to_owned).collect()
}

/// The fetches and remote reads the fake git logged.
fn git_calls(setup: &Setup) -> usize {
    ["git-fetches", "git-ls-remotes"]
        .iter()
        .map(|log| {
            let text = fs::read_to_string(setup.dir.join("fake").join(log)).unwrap_or_default();
            text.lines().count()
        })
        .sum()
}

/// GitHub's read of pull request #12: `feature` into `main`, by a teammate.
fn pull(setup: &Setup, head: &str, state: &str, merged: bool) {
    let read = json!({
        "body": "## Why\n\n<script>alert(1)</script> stays text.",
        "head": { "sha": head, "ref": "feature" },
        "base": { "ref": "main" },
        "updated_at": "2026-11-17T10:05:00Z",
        "title": "Retry the failed emails",
        "state": state,
        "merged": merged,
        "user": { "login": "teammate" },
        "html_url": "https://github.com/owner/repo/pull/12",
    });
    fs::write(setup.dir.join("fake/pull"), read.to_string()).unwrap();
}

/// A teammate's branch on GitHub, as pull request #12's head, and its head commit.
fn teammate(repo: &Repo) -> String {
    let head = repo.change();
    repo.push_as(&["priory/1:refs/heads/feature", "priory/1:refs/pull/12/head"]);
    head
}

#[test]
fn an_unnamed_repository_or_a_bad_address_is_refused_before_github_or_git_runs() {
    let mut setup = Setup::new("pulls-refused", NAMED);
    setup.seed();
    let _repo = Repo::new(&setup);
    let address = serve(&mut setup);
    let before = gh_calls(&setup).len();

    for read in ["", "/files", "/diff?path=a.txt", "/description"] {
        let (status, body) = get(
            &address,
            &format!("/api/pulls/other/name/12{read}"),
            Some(TOKEN),
        );
        assert_eq!(status, 404, "{read}: {body}");
        let error: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            error["error"],
            "Priory does not know other/name: no factory names it."
        );
    }
    for path in [
        "/api/pulls/-owner/repo/12",
        "/api/pulls/owner/-repo/12",
        "/api/pulls/owner/../12",
        "/api/pulls/../repo/12",
        "/api/pulls/owner/repo/../../12",
        "/api/pulls/owner%2Frepo/x/12",
        "/api/pulls/owner/repo/0",
        "/api/pulls/owner/repo/012",
        "/api/pulls/owner/repo/12x",
        "/api/pulls/owner/repo/-1",
        "/api/pulls/owner/repo",
    ] {
        let (status, body) = get(&address, path, Some(TOKEN));
        assert_eq!(status, 400, "{path}: {body}");
    }
    let (status, _) = get(&address, "/api/pulls/owner/repo/12", None);
    assert_eq!(status, 401, "the token guards these reads too");

    assert_eq!(gh_calls(&setup).len(), before, "no gh call");
    assert_eq!(git_calls(&setup), 0, "no fetch and no remote read");
    let mirror = setup.dir.join("home/diffs/other");
    assert!(
        !mirror.exists(),
        "no mirror of a repository no factory names"
    );
}

#[test]
fn a_pull_request_no_task_holds_reads_github_once_for_its_head_files_and_description() {
    let mut setup = Setup::new("pulls-read", NAMED);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = teammate(&repo);
    pull(&setup, &head, "open", false);
    let address = serve(&mut setup);

    // The factory's own spelling stands for any case of the address.
    let shown = fetched(&address, "/api/pulls/Owner/Repo/12");
    let files = api(&address, "/api/pulls/owner/repo/12/files");
    let hunks = api(
        &address,
        &format!("/api/pulls/owner/repo/12/diff?path=a.txt&base={base}&head={head}"),
    );
    let description = api(&address, "/api/pulls/owner/repo/12/description");

    assert_eq!(
        (
            &shown["read"],
            &shown["repo"],
            &shown["state"],
            &shown["author"],
            &shown["onto"],
            &shown["branch"],
            &shown["task"],
        ),
        (
            &json!("ready"),
            &json!("owner/repo"),
            &json!("open"),
            &json!("teammate"),
            &json!("main"),
            &json!("feature"),
            &json!(null),
        ),
        "{shown}"
    );
    assert_eq!(shown["diff"]["state"], "ready", "{shown}");
    assert_eq!(
        (&shown["diff"]["base"], &shown["diff"]["head"]),
        (&json!(base), &json!(head))
    );
    assert_eq!(files["total"], 5, "{files}");
    assert_eq!(hunks["state"], "ready", "{hunks}");
    assert_eq!(description["state"], "ready", "{description}");
    assert_eq!(
        description["body"],
        "## Why\n\n<script>alert(1)</script> stays text."
    );
    assert_eq!(description["title"], "Retry the failed emails");
    let reads = gh_calls(&setup)
        .iter()
        .filter(|call| call.contains("repos/owner/repo/pulls/12"))
        .count();
    assert_eq!(reads, 1, "one read of GitHub serves the page's four reads");

    let mirror = &repo.mirror;
    let pinned = git(mirror, &["rev-parse", "refs/priory/pulls/12/head"]);
    assert_eq!(pinned, head);
    assert!(mirror.join("priory/pull-12.json").exists());
    assert_eq!(
        git(
            mirror,
            &["for-each-ref", "--format=%(refname)", "refs/priory/tasks/"]
        ),
        "",
        "no task's pins"
    );
}

#[test]
fn a_pull_request_an_active_task_holds_names_that_task_with_no_github_read() {
    let mut setup = Setup::new("pulls-held", NAMED);
    setup.seed();
    setup
        .db()
        .execute_batch(
            "UPDATE tasks SET branch = 'priory/1' WHERE id = 1;
             INSERT INTO pull_requests (task, resource, branch, base)
               VALUES (1, 'github:Owner/Repo#12', 'priory/1', 'main');",
        )
        .unwrap();
    let address = serve(&mut setup);
    let before = gh_calls(&setup).len();

    let shown = api(&address, "/api/pulls/owner/repo/12");

    assert_eq!(shown["task"], 1, "{shown}");
    assert_eq!(shown["key"], "cli:docs-1");
    assert_eq!(gh_calls(&setup).len(), before);
}

#[test]
fn a_task_that_reviews_waits_on_subscribes_to_or_stacked_past_the_pull_request_keeps_the_page() {
    let mut setup = Setup::new("pulls-not-owned", NAMED);
    setup.seed();
    let db = setup.db();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source, repo, branch) VALUES
           (20, 'github:owner/repo:pulls/12:review:1', 'review', 'review', 'asleep', 'none/misc', 'github', 'r', 'owner/repo', 'priory/20'),
           (21, 'cli:watch-1', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 's', 'owner/repo', 'priory/21'),
           (22, 'cli:stack-1', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 't', 'owner/repo', 'priory/22-top');
         INSERT INTO subscriptions (task, resource) VALUES (21, 'github:owner/repo#12');
         INSERT INTO pull_requests (task, resource, branch, base) VALUES
           (22, 'github:owner/repo#12', 'priory/22-api', 'main'),
           (22, 'github:owner/repo#13', 'priory/22-top', 'priory/22-api');",
    )
    .unwrap();
    drop(db);
    let address = serve(&mut setup);

    let shown = api(&address, "/api/pulls/owner/repo/12");

    assert_eq!(shown["task"], Value::Null, "{shown}");
    assert!(shown["read"].is_string(), "{shown}");
}

#[test]
fn a_pull_request_merged_with_a_merge_commit_and_first_opened_after_shows_its_diff() {
    let mut setup = Setup::new("pulls-merge-commit", NAMED);
    setup.seed();
    let repo = Repo::new(&setup);
    let base = git(&repo.clone, &["rev-parse", "main"]);
    let head = teammate(&repo);
    git(
        &repo.clone,
        &[
            "merge",
            "--quiet",
            "--no-ff",
            "--message",
            "merge",
            "priory/1",
        ],
    );
    repo.publish();
    pull(&setup, &head, "closed", true);
    let mut read: Value =
        serde_json::from_str(&fs::read_to_string(setup.dir.join("fake/pull")).unwrap()).unwrap();
    read["base"]["sha"] = json!(base);
    fs::write(setup.dir.join("fake/pull"), read.to_string()).unwrap();
    let address = serve(&mut setup);

    let merged = fetched(&address, "/api/pulls/owner/repo/12");

    assert_eq!(merged["state"], "merged", "{merged}");
    assert_eq!(merged["diff"]["state"], "ready", "{merged}");
    assert_eq!(merged["diff"]["head"], json!(head), "{merged}");
    assert_eq!(merged["diff"]["files"], 5, "{merged}");
}

#[test]
fn a_merged_an_unknown_a_hidden_or_an_unanswered_pull_request_says_what_is_true() {
    let mut setup = Setup::new("pulls-states", NAMED);
    setup.seed();
    let repo = Repo::new(&setup);
    let head = teammate(&repo);
    pull(&setup, &head, "closed", true);
    let address = serve(&mut setup);

    let merged = fetched(&address, "/api/pulls/owner/repo/12");
    assert_eq!(merged["state"], "merged", "{merged}");
    assert_eq!(merged["diff"]["state"], "ready", "{merged}");

    let fake = setup.dir.join("fake");
    fs::remove_file(fake.join("pull")).unwrap();
    fs::write(fake.join("pull-404"), "").unwrap();
    let unknown = api(&address, "/api/pulls/owner/repo/99");
    assert_eq!(
        (&unknown["read"], &unknown["reason"], &unknown["diff"]),
        (
            &json!("missing"),
            &json!("GitHub has no pull request #99 in owner/repo. Check the number."),
            &json!(null)
        ),
        "{unknown}"
    );

    fs::write(fake.join("repo-gone"), "").unwrap();
    let gone = api(&address, "/api/pulls/owner/repo/98");
    assert_eq!(
        gone["reason"],
        "GitHub shows Priory's login no repository owner/repo: it was deleted or renamed, or that login cannot read it."
    );

    fs::remove_file(fake.join("pull-404")).unwrap();
    fs::write(fake.join("pull-403"), "").unwrap();
    let refused = api(&address, "/api/pulls/owner/repo/97");
    assert_eq!(refused["read"], "refused", "{refused}");
    assert_eq!(
        refused["reason"],
        "GitHub refused Priory's login a read of owner/repo#97: give that login read access to owner/repo."
    );

    fs::remove_file(fake.join("pull-403")).unwrap();
    fs::write(fake.join("pull-fail"), "").unwrap();
    let away = api(&address, "/api/pulls/owner/repo/96");
    assert_eq!(
        (&away["read"], &away["reason"]),
        (
            &json!("away"),
            &json!("GitHub did not answer. Read it again in a minute.")
        ),
        "{away}"
    );
    assert_eq!(
        away["diff"]["state"], "failed",
        "no fetch pinned #96: {away}"
    );
}
