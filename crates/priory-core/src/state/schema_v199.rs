// `claim_issues` names the Linear issue each claimed key's request is about, as `linear:ENG-7`, so a
// claim of another key for the same issue loses on every runner. `skipped_tasks` marks each task
// that the pre-start check ended before its first run, because its issue was closed or already had
// a pull request. Side tables, unlike ADD COLUMN, run again on a file the upgrade tests set back.
pub(super) const SCHEMA_199: &str = concat!(
    "CREATE TABLE IF NOT EXISTS claim_issues (
  key   TEXT PRIMARY KEY,
  issue TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS claim_issues_by_issue ON claim_issues (issue);
CREATE TABLE IF NOT EXISTS skipped_tasks (task INTEGER PRIMARY KEY);
",
    bumps!("skipped_tasks"),
    "PRAGMA user_version = 199;\n"
);
