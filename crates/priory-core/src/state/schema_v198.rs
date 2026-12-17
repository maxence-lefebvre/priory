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
