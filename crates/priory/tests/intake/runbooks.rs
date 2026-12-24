use super::*;

/// What GitHub answers for issue `other/repo#5`, a pull request that closed before its repository
/// was watched.
const CLOSED_ISSUE: &str = r#"{"id": 500, "number": 5, "title": "Fix the invoice rounding",
  "body": null, "html_url": "https://github.com/other/repo/pull/5", "user": {"login": "sam"},
  "created_at": "2026-11-01T10:00:00Z", "state": "closed", "pull_request": {}}"#;
const CLOSED_EVENTS: &str = r#"[{"id": 9004, "event": "labeled", "created_at": "2026-11-01T11:00:00Z",
  "actor": {"login": "sam"}}, {"id": 9005, "event": "closed", "created_at": "2026-11-02T10:00:00Z",
  "actor": {"login": "sam"}}]"#;

impl Setup {
    /// Makes the fake `gh` append its arguments to the file `calls`. It fails every call on
    /// `missing/repo`, and on `owner/repo` once the file `down` exists. Pull requests 101 to 119
    /// are open in every repository, and it answers issue `other/repo#5` and its events. It answers
    /// a 404 for any other issue by number, and `[]` otherwise.
    fn counting(&self) {
        let file = |name: &str, text: &str| {
            let path = self.dir.join(name);
            fs::write(&path, text).unwrap();
            path.display().to_string()
        };
        let (issue, events) = (
            file("closed-issue.json", CLOSED_ISSUE),
            file("closed-events.json", CLOSED_EVENTS),
        );
        let open: Vec<_> = (101..=119).map(|number| json!({
            "number": number, "headRefName": format!("fix-{number}"), "headRefOid": "abc",
            "baseRefName": "main", "merged": false, "state": "OPEN", "body": "",
            "updatedAt": "2026-12-01T10:00:00Z", "reviews": { "nodes": [] }, "commits": { "nodes": [] },
        })).collect();
        let open = json!({ "data": { "repository": { "pullRequests": {
            "nodes": open, "pageInfo": { "hasNextPage": false } } } } });
        let open = file("open-pulls.json", &open.to_string());
        // Pull request 7 of other/repo closes once the file `paged` exists, on the newest page too.
        let seven = |state: &str| {
            json!({ "id": 700, "number": 7, "title": "Bump the parser", "body": null,
                "html_url": "https://github.com/other/repo/pull/7", "user": { "login": "sam" },
                "created_at": "2026-12-01T09:00:00Z", "state": state, "pull_request": {} })
        };
        let close = json!({ "id": 9007, "event": "closed", "created_at": "2026-12-02T10:00:00Z",
            "actor": { "login": "sam" } });
        let mut paged = close.clone();
        paged["issue"] = seven("closed");
        let (open7, closed7) = (
            file("open-7.json", &seven("open").to_string()),
            file("closed-7.json", &seven("closed").to_string()),
        );
        let events7 = file("events-7.json", &json!([close]).to_string());
        let page7 = file("page-7.json", &json!([paged]).to_string());
        let (calls, down) = (self.dir.join("calls"), self.dir.join("down"));
        let shut = self.dir.join("paged").display().to_string();
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\n\
             missing() {{ echo 'gh: Not Found (HTTP 404)' >&2; exit 1; }}\n\
             case \"$*\" in \"api repos/missing/repo/\"*|*\"owner=missing \"*) missing ;; esac\n\
             if [ -e '{}' ]; then\n\
             case \"$*\" in \"api repos/owner/repo/\"*|*\"owner=owner \"*) missing ;; esac\n\
             fi\n\
             case \"$*\" in\n\
             *\"-F first=\"*) cat '{open}' ;;\n\
             \"api repos/other/repo/issues/5/events?per_page=100\") cat '{events}' ;;\n\
             \"api repos/other/repo/issues/5\") cat '{issue}' ;;\n\
             \"api repos/other/repo/issues/events?per_page=100&page=1\")\n\
             if [ -e '{shut}' ]; then cat '{page7}'; else echo '[]'; fi ;;\n\
             \"api repos/other/repo/issues/7/events?per_page=100\") cat '{events7}' ;;\n\
             \"api repos/other/repo/issues/7\")\n\
             if [ -e '{shut}' ]; then cat '{closed7}'; else cat '{open7}'; fi ;;\n\
             \"api repos/\"*\"/issues/\"[0-9]*) missing ;;\n\
             *) echo '[]' ;;\n\
             esac\n",
            calls.display(),
            down.display(),
        );
        Setup::fake_gh(&self.dir, &script);
    }

    /// The `gh` calls of one `priory intake --once` that succeeds, each as its arguments.
    fn called(&self) -> Vec<String> {
        let calls = self.dir.join("calls");
        let _ = fs::remove_file(&calls);
        succeeded(&self.intake());
        let calls = fs::read_to_string(calls).unwrap_or_default();
        calls.lines().map(str::to_owned).collect()
    }

    /// The repository each `gh` call of one `priory intake --once` reads.
    fn repos_called(&self) -> Vec<String> {
        self.called()
            .iter()
            .map(|call| {
                let repo = call.split_once("repos/").map_or_else(
                    || {
                        call.split_once("-f owner=")
                            .unwrap()
                            .1
                            .replacen(" -f name=", "/", 1)
                    },
                    |(_, path)| path.to_owned(),
                );
                repo.split(['/', ' ']).take(2).collect::<Vec<_>>().join("/")
            })
            .collect()
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    /// Opens the standalone runbook `key` on the state file, with pull request steps `numbers` in
    /// `repo`.
    fn runbook(&self, key: &str, repo: &str, numbers: impl IntoIterator<Item = u64>) {
        let db = self.db();
        db.execute(
            "INSERT INTO runbooks (key, title, by, opened) VALUES (?1, 'Review', 'ana', ?2)
             ON CONFLICT (key) DO NOTHING",
            [key, "2026-12-01T10:00:00Z"],
        )
        .unwrap();
        for number in numbers {
            let id = format!("s000001-{number}");
            db.execute(
                "INSERT INTO runbook_steps (batch, id, kind, title, by, written)
                 VALUES (?1, ?2, 'pull_request', '', 'ana', '2026-12-01T10:00:00Z')",
                [key, &id],
            )
            .unwrap();
            db.execute(
                "INSERT INTO runbook_pull_requests (batch, id, pull_request) VALUES (?1, ?2, ?3)",
                [key, &id, &format!("github:{repo}#{number}")],
            )
            .unwrap();
        }
    }

    /// The GitHub source's error on the desk, and each repository's fetch error.
    fn health(&self) -> (Option<String>, Vec<(String, Option<String>)>) {
        let db = self.db();
        let source = db
            .query_row(
                "SELECT error FROM intake_sources WHERE source = 'github'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let repos = db
            .prepare("SELECT repo, error FROM intake_repos ORDER BY repo")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        (source, repos)
    }
}

#[test]
fn a_runbook_of_19_pull_requests_costs_no_call_in_a_watched_repository_and_5_in_another() {
    let setup = Setup::new("runbook-watches", &[]);
    setup.counting();
    let watched = vec!["owner/repo".to_owned(); 5];
    assert_eq!(setup.repos_called(), watched);

    setup.runbook("runbook:review", "owner/repo", 101..=119);
    assert_eq!(setup.repos_called(), watched);

    setup.runbook("runbook:other", "other/repo", 101..=119);
    let calls = setup.repos_called();
    let other = calls.iter().filter(|repo| *repo == "other/repo").count();
    assert_eq!((calls.len() - other, other), (5, 5), "{calls:?}");

    let db = setup.db();
    db.execute(
        "UPDATE runbooks SET closed = '2026-12-02T10:00:00Z' WHERE key = 'runbook:other'",
        [],
    )
    .unwrap();
    assert_eq!(setup.repos_called(), watched);
}

#[test]
fn a_factory_of_one_runner_file_polls_its_runbooks_whatever_the_file_is_named() {
    let setup = Setup::new("runbook-one-runner", &[]);
    setup.counting();
    setup.called();
    setup.runbook("runbook:other", "other/repo", [1]);
    let runner = |name: &str| {
        let runners = setup.dir.join("factory/runners");
        let _ = fs::remove_dir_all(&runners);
        write(
            &runners.join(format!("{name}.toml")),
            "platform = { os = \"linux\" }\n",
        );
    };

    for name in [host(), "elsewhere".to_owned()] {
        runner(&name);
        let other = setup.repos_called();
        let other = other.iter().filter(|repo| *repo == "other/repo").count();
        assert!(other >= 5, "{name}: {other} calls on other/repo");
    }
}

#[test]
fn a_repository_only_a_runbook_names_fails_on_its_step_and_a_triggers_keeps_the_alarm() {
    let setup = Setup::new("runbook-missing-repo", &[]);
    setup.counting();
    setup.called();
    setup.runbook("runbook:typo", "missing/repo", [1]);

    let calls = setup.repos_called();

    assert!(calls.iter().any(|repo| repo == "missing/repo"), "{calls:?}");
    let (source, repos) = setup.health();
    assert_eq!(source, None);
    assert_eq!(repos[0].0, "missing/repo");
    assert!(
        repos[0].1.as_deref().unwrap().contains("HTTP 404"),
        "{repos:?}"
    );
    assert_eq!(repos[1], ("owner/repo".to_owned(), None));

    write(&setup.dir.join("down"), "");
    assert_eq!(setup.intake().status.code(), Some(1));
    assert!(setup.health().0.unwrap().contains("owner/repo"));
}

#[test]
fn a_pull_request_that_closed_before_its_repository_was_watched_is_read_once_by_number() {
    let setup = Setup::new("runbook-closed-before", &[]);
    setup.counting();
    setup.called();
    setup.runbook("runbook:old", "other/repo", [6]);
    let by_number = |calls: Vec<String>| -> Vec<String> {
        calls
            .into_iter()
            .filter(|call| {
                call.strip_prefix("api repos/other/repo/issues/")
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
            })
            .collect()
    };
    // Pull request 6 does not exist: one 404, and the poll still succeeds.
    assert_eq!(by_number(setup.called()), ["api repos/other/repo/issues/6"]);

    setup.runbook("runbook:old", "other/repo", [5]);
    assert_eq!(
        by_number(setup.called()),
        [
            "api repos/other/repo/issues/5",
            "api repos/other/repo/issues/5/events?per_page=100",
            "api repos/other/repo/issues/6",
        ]
    );
    let closed: Vec<_> = setup
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind == "github.pull_request.closed")
        .map(|stored| stored.message.data)
        .collect();
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(closed[0]["pull_request"], 5);
    assert_eq!(closed[0]["github_id"], 9005);
    assert_eq!(closed[0]["baseline"], true);
}

#[test]
fn a_close_the_newest_page_holds_is_news_though_the_runbook_also_reads_it_by_number() {
    let setup = Setup::new("runbook-close-in-page", &[]);
    setup.counting();
    setup.called();
    setup.runbook("runbook:bump", "other/repo", [7]);
    // The baseline poll of other/repo stores its cursor; pull request 7 is still open.
    setup.called();

    // A restart forgets what it read by number, and the close is on the newest page too.
    write(&setup.dir.join("paged"), "");
    let calls = setup.called();

    assert!(calls.contains(&"api repos/other/repo/issues/7/events?per_page=100".to_owned()));
    let closes: Vec<_> = setup
        .published()
        .into_iter()
        .filter(|stored| stored.message.kind == "github.pull_request.closed")
        .map(|stored| stored.message.data)
        .collect();
    assert_eq!(closes.len(), 1, "{closes:?}");
    assert_eq!(
        (&closes[0]["github_id"], &closes[0]["baseline"]),
        (&json!(9007), &json!(false))
    );
}
