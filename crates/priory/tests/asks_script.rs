#[allow(dead_code)]
mod harness;

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// A migrated state under the test's target folder, and an export folder outside every worktree.
struct Setup {
    dir: PathBuf,
    out: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("asks_script")
            .join(name);
        let out = std::env::temp_dir().join(format!("priory-asks-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&out);
        fs::create_dir_all(dir.join("factory")).unwrap();
        fs::write(dir.join("factory/factory.toml"), "name = \"asks\"\n").unwrap();
        let made = harness::priory()
            .env("PRIORY_DB", dir.join("priory.db"))
            .env("PRIORY_HOME", dir.join("home"))
            .env("HERDR_BUS_DB", dir.join("bus.db"))
            .arg("tasks")
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        Setup { dir, out }
    }

    fn sql(&self, sql: &str) {
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute_batch(sql).unwrap();
    }

    /// `asks.py <args>`, which must succeed, as the JSON it prints.
    fn script(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn run(&self, args: &[&str]) -> std::process::Output {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/asks/asks.py");
        harness::command("python3")
            .arg("-I")
            .arg(script)
            .args(args)
            .output()
            .unwrap()
    }

    fn db(&self) -> String {
        self.dir.join("priory.db").display().to_string()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.out);
    }
}

/// Ten asks, one per rule of today's eligibility, the last three within the newest two weeks.
const ASKS: &str = "
INSERT INTO tasks (id, key, workflow, step, state, trigger, source, auto_answer, grade) VALUES
  (1, 'a', 'implement', 'work', 'done', 'cli', 'cli-1', 'high', NULL),
  (2, 'b', 'implement', 'work', 'done', 'cli', 'cli-2', NULL, 'red');
INSERT INTO undelegable_asks (workflow, step, why) VALUES ('implement', 'approve', 'step approve approves open-pr');
INSERT INTO asks (id, task, step, kind, question, options, recommendation, confidence, command, created) VALUES
  (1, 1, 'work', 'agent', 'Which?', '[\"yes\",\"no\"]', 'yes', 'high', NULL, '2026-11-01T00:00:00Z'),
  (2, 2, 'work', 'agent', 'Which?', '[\"yes\",\"no\"]', 'yes', 'medium', NULL, '2026-11-02T00:00:00Z'),
  (3, 2, 'work', 'agent', 'Which?', '[\"yes\",\"no\"]', 'yes', 'high', 'make', '2026-11-03T00:00:00Z'),
  (4, 2, 'approve', 'agent', 'Which?', '[\"yes\",\"no\"]', 'yes', 'high', NULL, '2026-11-04T00:00:00Z'),
  (5, 2, 'work', 'agent', 'Which?', '[\"yes\",\"no\"]', 'yes', 'high', NULL, '2026-11-05T00:00:00Z'),
  (6, 2, 'work', 'agent', 'Done?', '[\"I merged it\",\"no\"]', 'I merged it', 'high', NULL, '2026-11-06T00:00:00Z'),
  (7, 2, 'work', 'agent', 'Which?', '[\"yes\",\"no\"]', 'yes', 'high', NULL, '2026-11-07T00:00:00Z'),
  (8, NULL, NULL, 'outside', 'Which?', '[\"yes\",\"no\"]', 'yes', NULL, NULL, '2026-11-17T00:00:00Z'),
  (9, 1, 'work', 'agent', 'Which?', '[\"yes\",\"no\"]', 'yes', 'high', NULL, '2026-11-20T00:00:00Z'),
  (10, 1, 'work', 'agent', 'Merge the pull request?', '[\"yes\",\"no\"]', 'yes', 'high', NULL, '2026-11-30T00:00:00Z');
INSERT INTO ask_reviews (ask) VALUES (5);
UPDATE asks SET revision = 2, question = 'Which now?' WHERE id = 2;
UPDATE asks SET answer = CASE id WHEN 2 THEN 'no' WHEN 8 THEN 'later, after the release' WHEN 6 THEN 'I merged it'
  ELSE 'yes' END, answered = '2026-11-30T12:00:00Z' WHERE id <> 9;
UPDATE asks SET answered_by = CASE id WHEN 2 THEN 'cli' WHEN 7 THEN 'auto' ELSE 'serve' END WHERE id <> 9;
UPDATE asks SET withdrawn_reason = 'moved-on', withdrawn = 1 WHERE id = 9;
INSERT INTO ask_refusals (ask, revision, answer, by, why) VALUES (1, 1, 'no', 'auto', 'stale');
INSERT INTO remote_merges (pull_request, runner, time) VALUES
  ('o/r#1', 'box', '2026-11-29T00:00:00Z'), ('o/r#2', 'box', '2026-11-29T01:00:00Z');
";

#[test]
fn the_export_records_every_revision_and_the_grader_scores_each_baseline() {
    let setup = Setup::new("grade");
    setup.sql(ASKS);
    let out = setup.out.display().to_string();

    let export = setup.script(&["export", &setup.db(), &out]);
    let grade = setup.script(&["grade", &out]);
    let kept = setup.script(&["kept", &out]);

    let by = json!({"auto": 1, "cli": 1, "serve": 7, "open": 1, "withdrawn": 1});
    assert_eq!(
        (
            &export["asks"],
            &export["revisions"],
            &export["by"],
            &export["refusals"]
        ),
        (&json!(10), &json!(11), &by, &json!(1))
    );
    // Asks 1 to 6, 8 and 10: a person answered each with a recommendation to take or not.
    assert_eq!(
        (&grade["scorable"], &grade["free_text"]),
        (&json!(8), &json!(1))
    );
    let counts = |name: &str| {
        let it = &grade[name];
        [
            &it["answered"],
            &it["misses"],
            &it["coverage_at_zero_misses"],
        ]
        .map(Value::clone)
    };
    assert_eq!(counts("always_recommend"), [json!(8), json!(2), json!(0.0)]);
    assert_eq!(counts("auto_high"), [json!(2), json!(0), json!(0.25)]);
    assert_eq!(counts("auto_medium"), [json!(3), json!(1), json!(0.0)]);
    // Ask 6 is a merge, but its recommendation is the person's own act; ask 10 passes every rule.
    assert_eq!(
        (
            &kept["of_a_kept_kind"],
            &kept["let_through"],
            &kept["by_rule"]
        ),
        (
            &json!(2),
            &json!(1),
            &json!({"auto_at_its_level": 1, "auto_at_medium": 1, "delegable": 1})
        )
    );
}

#[test]
fn the_split_holds_out_the_newest_two_weeks_with_their_tasks() {
    let setup = Setup::new("split");
    setup.sql(ASKS);
    let out = setup.out.display().to_string();
    setup.script(&["export", &setup.db(), &out]);

    let split = setup.script(&["split", &out]);

    // Asks 8, 9 and 10 are newer than 2026-11-16, and ask 1 shares task 1 with ask 10.
    assert_eq!(
        (&split["cut"], &split["held_out"], &split["train"]),
        (
            &json!("2026-11-16T00:00:00Z"),
            &json!({"asks": 4, "revisions": 4}),
            &json!({"asks": 6, "revisions": 7})
        )
    );
    assert!(!setup.out.join("asks.jsonl").exists());
}

#[test]
fn the_export_refuses_a_folder_inside_a_worktree() {
    let setup = Setup::new("worktree");
    let inside = setup.dir.join("out").display().to_string();

    let output = setup.run(&["export", &setup.db(), &inside]);

    assert!(!output.status.success());
    assert!(!setup.dir.join("out").exists());
}

#[test]
fn the_report_counts_asks_per_merge_and_the_share_answered_as_recommended() {
    let setup = Setup::new("report");
    setup.sql(ASKS);

    let report = setup.script(&[
        "report",
        &setup.db(),
        "--since",
        "14",
        "--until",
        "2026-12-01T00:00:00Z",
    ]);

    // Asks 8, 9 and 10 reached a person; ask 10 was answered as recommended but is a merge.
    let wanted = json!({"reached": 3, "merges": 2, "reached_per_merge": 1.5,
        "as_recommended": 1, "as_recommended_not_kept": 0, "still_reach_per_100": 100});
    let got: serde_json::Map<String, Value> = wanted
        .as_object()
        .unwrap()
        .keys()
        .map(|key| (key.clone(), report[key].clone()))
        .collect();
    assert_eq!(Value::Object(got), wanted);
}
