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

// What each consumer of the log handled since its last acknowledgement, by message id, so a read
// handed again after a crash skips what it handled (docs/daemon/overview.md). Only the newest rows
// are kept, more than one read holds.
pub(super) const SCHEMA_258: &str = "CREATE TABLE IF NOT EXISTS drained (
  at       INTEGER PRIMARY KEY,
  consumer TEXT NOT NULL,
  id       TEXT NOT NULL,
  UNIQUE (consumer, id)
);
PRAGMA user_version = 258;
";

// What each review of a pull request no task holds sends, and what the post checks again: its
// event, the login the page showed, and whether the person took a second tap for an approval that
// may merge. A task's review has no row, and is a comment. A side table, unlike ADD COLUMN, runs
// again on a file the upgrade tests set back.
pub(super) const SCHEMA_259: &str = "CREATE TABLE IF NOT EXISTS review_events (
  call   TEXT PRIMARY KEY,
  event  TEXT NOT NULL CHECK (event IN ('COMMENT', 'APPROVE', 'REQUEST_CHANGES')),
  login  TEXT,
  merges INTEGER NOT NULL DEFAULT 0
);
PRAGMA user_version = 259;
";

// The lookups each pass and each message makes on the outbox, waits, asks and actions
// (docs/design/speed.md, fixes 5 and 6). Partial where the statements name the same rows.
pub(super) const SCHEMA_260: &str =
    "CREATE INDEX IF NOT EXISTS outbox_by_state ON outbox (state, task);
CREATE INDEX IF NOT EXISTS outbox_by_run ON outbox (run, state);
CREATE INDEX IF NOT EXISTS actions_by_task ON actions (task);
CREATE INDEX IF NOT EXISTS actions_uncertain ON actions (task) WHERE status = 'uncertain';
CREATE INDEX IF NOT EXISTS waits_by_task ON waits (task, kind);
CREATE INDEX IF NOT EXISTS waits_open_by_run ON waits (run) WHERE fired IS NULL AND withdrawn IS NULL;
CREATE INDEX IF NOT EXISTS waits_open_by_kind ON waits (kind)
  WHERE fired IS NULL AND withdrawn IS NULL;
CREATE INDEX IF NOT EXISTS asks_open_by_run ON asks (run) WHERE answer IS NULL AND withdrawn IS NULL;
CREATE INDEX IF NOT EXISTS asks_open_by_name ON asks (name)
  WHERE answer IS NULL AND withdrawn IS NULL;
PRAGMA user_version = 260;
";

// Each start whose worktree a thread of the daemon makes, with its run's agent: it counts against
// `max_running` and holds its run's memory until a later pass picks the worktree up.
pub(super) const SCHEMA_261: &str = "CREATE TABLE IF NOT EXISTS starts (
  task  INTEGER PRIMARY KEY,
  agent TEXT NOT NULL,
  at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 261;
";
