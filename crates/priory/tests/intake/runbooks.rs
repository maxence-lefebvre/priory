use super::*;

impl Setup {
    /// Makes the fake `gh` answer `[]` to every call and append its arguments to the file `calls`.
    fn counting(&self) {
        let calls = self.dir.join("calls");
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\necho '[]'\n",
            calls.display()
        );
        Setup::fake_gh(&self.dir, &script);
    }

    /// The `gh` calls of one `priory intake --once`, each the repository it reads.
    fn repos_called(&self) -> Vec<String> {
        let calls = self.dir.join("calls");
        let _ = fs::remove_file(&calls);
        succeeded(&self.intake());
        let calls = fs::read_to_string(calls).unwrap_or_default();
        calls
            .lines()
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

    /// Opens the standalone runbook `key` on the state file, with 19 pull request steps in `repo`.
    fn runbook(&self, key: &str, repo: &str) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute(
            "INSERT INTO runbooks (key, title, by, opened) VALUES (?1, 'Review', 'ana', ?2)",
            [key, "2026-12-01T10:00:00Z"],
        )
        .unwrap();
        for number in 1..=19 {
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
}

#[test]
fn a_runbook_of_19_pull_requests_costs_no_call_in_a_watched_repository_and_5_in_another() {
    let setup = Setup::new("runbook-watches", &[]);
    setup.counting();
    let watched = vec!["owner/repo".to_owned(); 5];
    assert_eq!(setup.repos_called(), watched);

    setup.runbook("runbook:review", "owner/repo");
    assert_eq!(setup.repos_called(), watched);

    setup.runbook("runbook:other", "other/repo");
    let calls = setup.repos_called();
    assert_eq!(calls.len(), 10, "{calls:?}");
    assert_eq!(calls.iter().filter(|repo| *repo == "other/repo").count(), 5);

    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE runbooks SET closed = '2026-12-02T10:00:00Z' WHERE key = 'runbook:other'",
        [],
    )
    .unwrap();
    assert_eq!(setup.repos_called(), watched);
}
