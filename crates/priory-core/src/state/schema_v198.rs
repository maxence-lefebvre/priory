// `task_posts` holds what this runner last said of each of its tasks, and that post's version, so
// it posts a task again only when a part its page shows changed. `remote_task_posts` keeps the
// newest post of each task another runner holds, which `/api/tasks/<runner>:<key>` serves.
pub(super) const SCHEMA_198: &str = concat!(
    "CREATE TABLE IF NOT EXISTS task_posts (
  task    INTEGER PRIMARY KEY,
  said    TEXT NOT NULL,
  version INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS remote_task_posts (
  runner  TEXT NOT NULL,
  key     TEXT NOT NULL,
  version INTEGER NOT NULL,
  data    TEXT NOT NULL,
  PRIMARY KEY (runner, key)
);
",
    bumps!("remote_task_posts"),
    "PRAGMA user_version = 198;\n"
);

// Each entry an abbot's wake saw again, with how many more times than once. A side table, unlike
// ADD COLUMN, runs again on a file the upgrade tests set back to an older version.
pub(super) const SCHEMA_199: &str = "CREATE TABLE IF NOT EXISTS journal_counts (
  entry TEXT PRIMARY KEY,
  again INTEGER NOT NULL
);
PRAGMA user_version = 199;
";

// The newest entry each journal's digest covered, as the put's message said, and the newest entry
// of its journal each wake's prompt was built after. The index finds an alert's triage entries.
pub(super) const SCHEMA_200: &str = "CREATE TABLE IF NOT EXISTS journal_digests (
  trigger TEXT PRIMARY KEY,
  covers  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS wake_reads (
  task INTEGER PRIMARY KEY,
  seq  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS journal_triage_alerts
  ON journal_entries (trigger, json_extract(body, '$.alert'))
  WHERE kind = 'triage';
PRAGMA user_version = 200;
";
