// A plan a person approved that carries over to a task's approval step (docs/daemon/asks.md, A plan
// approved before its task). `ask_plan_options` holds the options an asker marked as approving the
// plan as it stands, and an outside ask's repository. On the ask's runner, `plan_bindings` holds
// the one request key each approval carries over to. On the task's runner, `task_approvals` holds
// the ask a request named and the request's message id, and `plan_carries` each approval step
// that passed with no ask.
pub(super) const SCHEMA_257: &str = concat!(
    "CREATE TABLE IF NOT EXISTS ask_plan_options (
  ask     INTEGER PRIMARY KEY,
  options TEXT NOT NULL,
  repo    TEXT
);
CREATE TABLE IF NOT EXISTS plan_bindings (
  ask      INTEGER NOT NULL,
  revision INTEGER NOT NULL,
  key      TEXT NOT NULL,
  request  TEXT NOT NULL,
  bound    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  PRIMARY KEY (ask, revision)
);
CREATE TRIGGER IF NOT EXISTS ask_version_bound AFTER INSERT ON plan_bindings BEGIN
  INSERT INTO ask_versions (ask, version) VALUES (NEW.ask, 2)
    ON CONFLICT (ask) DO UPDATE SET version = version + 1;
END;
CREATE TABLE IF NOT EXISTS task_approvals (
  task   INTEGER PRIMARY KEY,
  runner  TEXT,
  ask     INTEGER NOT NULL,
  request TEXT
);
CREATE TABLE IF NOT EXISTS plan_carries (
  id       INTEGER PRIMARY KEY,
  task     INTEGER NOT NULL,
  step     TEXT NOT NULL,
  author   TEXT NOT NULL,
  target   TEXT NOT NULL,
  prompt   INTEGER,
  runner   TEXT,
  ask      INTEGER NOT NULL,
  revision INTEGER NOT NULL,
  answered TEXT NOT NULL,
  contents TEXT NOT NULL,
  files    TEXT NOT NULL,
  carried  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  launched TEXT,
  broken   TEXT,
  closed   TEXT
);
CREATE INDEX IF NOT EXISTS plan_carries_of_task ON plan_carries (task);
",
    bumps!("ask_plan_options", "plan_carries"),
    "PRAGMA user_version = 257;
"
);

// The act of each review that sends more than a comment to GitHub: an approval or a request for
// changes of a pull request no task holds. A review with no row is a comment. A side table, unlike
// ADD COLUMN, runs again on a file the upgrade tests set back.
pub(super) const SCHEMA_258: &str = "CREATE TABLE IF NOT EXISTS review_events (
  call  TEXT PRIMARY KEY,
  event TEXT NOT NULL CHECK (event IN ('APPROVE', 'REQUEST_CHANGES'))
);
PRAGMA user_version = 258;
";
