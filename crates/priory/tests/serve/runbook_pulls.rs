use super::runbooks::Served;
use super::*;

/// Pull requests of `owner/repo` as the intake left them, each open with a green check: #21 a
/// draft, #22 never one, #23 a draft marked ready, #24 a draft with a failing check too, and #25 a
/// draft that merged.
const DRAFTS: &str = r#"
INSERT INTO inbox (id, time, type, subject, data, links, outcome)
WITH pulls (number) AS (VALUES (21), (22), (23), (24), (25))
SELECT 'o' || number, '2026-11-17T10:00:00Z', 'github.pull_request.opened', 'owner/repo#' || number,
  json_object('repo', 'owner/repo', 'pull_request', number, 'head_sha', 'h' || number,
    'title', 'Pull ' || number), '[]', 'ignored' FROM pulls
UNION ALL
SELECT 't' || number, '2026-11-17T10:05:00Z', 'github.check_run.completed', 'owner/repo#' || number,
  json_object('repo', 'owner/repo', 'pull_request', number, 'head_sha', 'h' || number,
    'name', 'test', 'conclusion', 'success'), '[]', 'ignored' FROM pulls
UNION ALL
SELECT 'd' || number, '2026-11-17T10:01:00Z', 'github.pull_request.draft_state', 'owner/repo#' || number,
  json_object('repo', 'owner/repo', 'pull_request', number, 'head_sha', 'h' || number,
    'draft', json('true')), '[]', 'ignored' FROM pulls WHERE number != 22;
INSERT INTO inbox (id, time, type, subject, data, links, outcome) VALUES
  ('r23', '2026-11-17T10:10:00Z', 'github.pull_request.draft_state', 'owner/repo#23',
   '{"repo":"owner/repo","pull_request":23,"head_sha":"h23","draft":false}', '[]', 'ignored'),
  ('f24', '2026-11-17T10:06:00Z', 'github.check_run.completed', 'owner/repo#24',
   '{"repo":"owner/repo","pull_request":24,"head_sha":"h24","name":"lint","conclusion":"failure"}', '[]', 'ignored'),
  ('m25', '2026-11-17T11:00:00Z', 'github.pull_request.closed', 'owner/repo#25',
   '{"repo":"owner/repo","pull_request":25,"merged":true}', '[]', 'ignored');
UPDATE revision SET value = value + 1;
"#;

/// Each step's title and status, as `/api/runbooks` lists the first runbook.
fn statuses(served: &Served) -> Vec<(String, String)> {
    api(&served.address, "/api/runbooks")["runbooks"][0]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            let text = |field: &str| step[field].as_str().unwrap().to_owned();
            (text("title"), text("status"))
        })
        .collect()
}

#[test]
fn a_draft_pull_request_step_reads_draft_whatever_its_checks_until_it_is_marked_ready() {
    let served = Served::new("runbook-drafts");
    let db = rusqlite::Connection::open(served.setup.dir.join("priory.db")).unwrap();
    db.execute_batch(DRAFTS).unwrap();
    let lines = json!(["#21", "#22", "#23", "#24", "#25"]);
    served.wrote(
        "/api/runbooks",
        json!({ "title": "Review", "repo": "owner/repo", "lines": lines }),
    );

    assert_eq!(
        statuses(&served),
        [
            ("Pull 21", "draft"),
            ("Pull 22", "ready to review"),
            ("Pull 23", "ready to review"),
            ("Pull 24", "draft"),
            ("Pull 25", "merged"),
        ]
        .map(|(title, status)| (title.to_owned(), status.to_owned()))
    );
    let shown = served.show("review");
    let drafts: Vec<&Value> = shown["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| &step["pull_requests"][0]["draft"])
        .collect();
    assert_eq!(drafts, [true, false, false, true, false]);
    let printed = served.setup.priory(&["runbook", "show", "review"]);
    succeeded(&printed);
    let printed = String::from_utf8_lossy(&printed.stdout);
    let row = printed
        .lines()
        .find(|line| line.contains("Pull 21"))
        .unwrap();
    assert!(row.contains("draft"), "{printed}");
}

#[test]
fn runbook_add_puts_a_pull_request_step_where_it_is_told_once_and_reads_its_live_state() {
    let served = Served::new("runbook-add-pulls");
    served.wrote(
        "/api/runbooks",
        json!({ "title": "Review", "lines": ["$ make backfill"] }),
    );
    let [backfill] = <[String; 1]>::try_from(served.ids("review")).unwrap();
    let factory = served.setup.factory();
    let add = |args: &[&str]| {
        let mut all = vec!["runbook", "add", &factory, "review"];
        all.extend_from_slice(args);
        all.extend(["--by", "ana"]);
        served.setup.priory(&all)
    };
    for args in [
        &["--pull-request", "owner/repo#31"][..],
        &[
            "--pull-request",
            "https://github.com/owner/repo/pull/32",
            "--top",
        ],
        &[
            "--pull-request",
            "owner/repo#33",
            "--after",
            &backfill,
            "--title",
            "Review the export",
        ],
    ] {
        succeeded(&add(args));
        served.fold();
    }

    let shown = served.show("review");
    let steps: Vec<(&Value, &Value, &Value)> = shown["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| (&step["operation"], &step["pull_request"], &step["title"]))
        .collect();
    assert_eq!(
        steps,
        [
            (
                &json!("pull_request"),
                &json!("github:owner/repo#32"),
                &json!("owner/repo#32")
            ),
            (&json!("command"), &Value::Null, &json!("make backfill")),
            (
                &json!("pull_request"),
                &json!("github:owner/repo#33"),
                &json!("Review the export")
            ),
            (
                &json!("pull_request"),
                &json!("github:owner/repo#31"),
                &json!("owner/repo#31")
            ),
        ]
    );

    let again = add(&["--pull-request", "Owner/Repo#31"]);
    assert!(!again.status.success());
    let said = String::from_utf8_lossy(&again.stderr);
    assert!(
        said.contains("runbook:review already has Owner/Repo#31, at step 4"),
        "{said}"
    );
    let (status, said) = served.post(
        "/api/runbooks/review/steps",
        json!({ "kind": "pull_request", "pull_request": "github:owner/repo#32" }),
    );
    assert_eq!(status, 422, "{said}");
    let bare = add(&["--pull-request", "#12"]);
    assert!(!bare.status.success());
    let said = String::from_utf8_lossy(&bare.stderr);
    assert!(
        said.contains("--pull-request names #12 with no repository"),
        "{said}"
    );
    served.fold();
    assert_eq!(served.ids("review").len(), 4);

    let db = rusqlite::Connection::open(served.setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "INSERT INTO inbox (id, time, type, subject, data, links, outcome) VALUES
           ('o31', '2026-11-17T10:00:00Z', 'github.pull_request.opened', 'owner/repo#31',
            '{\"repo\":\"owner/repo\",\"pull_request\":31,\"head_sha\":\"h31\",\"title\":\"Export\"}',
            '[]', 'ignored'),
           ('d31', '2026-11-17T10:01:00Z', 'github.pull_request.draft_state', 'owner/repo#31',
            '{\"repo\":\"owner/repo\",\"pull_request\":31,\"head_sha\":\"h31\",\"draft\":true}',
            '[]', 'ignored');
         UPDATE revision SET value = value + 1;",
    )
    .unwrap();
    assert_eq!(served.show("review")["steps"][3]["status"], "draft");
}
