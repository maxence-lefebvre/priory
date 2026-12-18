// `claims.issue` names the Linear issue a claimed request is about, as `linear:ENG-7`, so a claim of
// another key for the same issue loses on every runner. `skipped_tasks` marks each task that the
// pre-start check ended before its first run, because its issue was closed or already had a pull
// request.
pub(super) const SCHEMA_199: &str = concat!(
    "ALTER TABLE claims ADD COLUMN issue TEXT;
CREATE INDEX IF NOT EXISTS claims_by_issue ON claims (issue) WHERE issue IS NOT NULL;
CREATE TABLE IF NOT EXISTS skipped_tasks (task INTEGER PRIMARY KEY);
",
    bumps!("skipped_tasks"),
    "PRAGMA user_version = 199;\n"
);
