// A count of each table's changes that the listings kept by their tables read
// (docs/design/speed.md, fix 3). A kept body stands while every table its read used counts the
// same, so each table a listing reads needs these triggers: `serve_kept_tests.rs` fails when one
// reads a table without.
pub(super) const SCHEMA_261: &str = concat!(
    "CREATE TABLE IF NOT EXISTS table_revisions (
  name  TEXT PRIMARY KEY,
  value INTEGER NOT NULL
) WITHOUT ROWID;
",
    counts!(
        "abbot_notices",
        "acks",
        "actions",
        "aging",
        "ask_attachments",
        "ask_links",
        "ask_pictures",
        "ask_plan_options",
        "ask_plans",
        "ask_refusals",
        "ask_reviews",
        "ask_revisions",
        "ask_weighs",
        "asks",
        "audits",
        "autopilot_asks",
        "autopilot_state",
        "autopilot_windows",
        "bands",
        "batches",
        "claim_holds",
        "claim_waits",
        "claims",
        "deliveries",
        "deploy_holds",
        "doings",
        "fairness",
        "gates",
        "grants",
        "held_states",
        "holds",
        "inbox",
        "intake_repos",
        "intake_sources",
        "irreversible_asks",
        "jams",
        "kit",
        "lane_weights",
        "leases",
        "log_link",
        "memories_repo",
        "memory_candidates",
        "outbox",
        "outbox_resent",
        "owns",
        "parked_gates",
        "pattern_least",
        "pause",
        "pause_ends",
        "pending_answers",
        "person_claims",
        "pool_status",
        "pull_requests",
        "quiet",
        "recipes",
        "redirects",
        "relations",
        "remote_asks",
        "remote_comment_submissions",
        "remote_submissions",
        "remote_task_posts",
        "remote_task_submissions",
        "results",
        "review_limits",
        "run_dialog_screens",
        "run_dialogs",
        "runner",
        "runs",
        "sends",
        "snoozes",
        "spend_reached",
        "stall_alarms",
        "stalls",
        "step_stages",
        "subscription_deliveries",
        "subscriptions",
        "sweeps",
        "task_ends",
        "task_state_changes",
        "task_touches",
        "task_visits",
        "tasks",
        "todos",
        "trace",
        "undelegable_asks",
        "visits",
        "waits",
        "written_steps"
    ),
    "PRAGMA user_version = 261;
"
);

// Each head read that lists the workflow runs not completed at its head too: one that `same_head`
// asked for at a red check an Actions workflow made (docs/daemon/waits.md#a-rerun-at-the-same-commit).
pub(super) const SCHEMA_262: &str = "CREATE TABLE IF NOT EXISTS head_read_runs (
  resource TEXT NOT NULL,
  head_sha TEXT NOT NULL,
  PRIMARY KEY (resource, head_sha)
) WITHOUT ROWID;
PRAGMA user_version = 262;
";

// The watch list looks up each recently done task's branch in the inbox, and `watches::post`
// keeps the list while the tables it read count the same. The cloud sweep reads each task's last
// cloud run. The queries repeat the expressions.
pub(super) const SCHEMA_263: &str = concat!(
    "CREATE INDEX IF NOT EXISTS inbox_by_branch ON inbox ('github:' || json_extract(data, '$.repo')
  || '@' || json_extract(data, '$.head_branch')) WHERE json_extract(data, '$.head_branch') IS NOT NULL;
CREATE INDEX IF NOT EXISTS runs_with_thread ON runs (task, id) WHERE thread IS NOT NULL;
",
    counts!("closed_subscriptions", "pool_items", "pull_request_links"),
    "PRAGMA user_version = 263;
"
);

// Each start whose worktree or detached checkout a thread of the daemon makes, with its run's
// agent, and for a worktree its repository, its folder, whether the thread makes a new branch and
// the task's last run when the row was written: it counts against `max_running` and holds its
// run's memory until a later pass records the worktree. A daemon that stopped meanwhile clears the
// folder only when no run of the task came since and git shows nothing but the unfinished add.
pub(super) const SCHEMA_264: &str = concat!(
    "CREATE TABLE IF NOT EXISTS starts (
  task   INTEGER PRIMARY KEY,
  agent  TEXT NOT NULL,
  new    INTEGER NOT NULL DEFAULT 0,
  repo   TEXT,
  folder TEXT,
  runs   INTEGER NOT NULL DEFAULT 0,
  at     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
",
    counts!("starts"),
    "PRAGMA user_version = 264;
"
);

// The options of each human step in `irreversible_asks` whose answer lets no irreversible step
// run, so a server holds those for undo. A release before it writes none, which holds nothing. A
// side table, unlike ADD COLUMN, runs again on a file the upgrade tests set back. The Desk reads
// `says` too, to keep a person's uncertain say until it or its copy is confirmed.
pub(super) const SCHEMA_265: &str = concat!(
    "CREATE TABLE IF NOT EXISTS undoable_options (
  workflow TEXT NOT NULL,
  step     TEXT NOT NULL,
  option   TEXT NOT NULL,
  PRIMARY KEY (workflow, step, option)
) WITHOUT ROWID;
",
    counts!("undoable_options", "says"),
    "PRAGMA user_version = 265;
"
);

// With `[daemon] skip_quiet`, a pass skips a part while the tables it read count the same, so the
// tables those parts read count their changes too. The start of answer commands reads only the
// unstarted ones, which no pass needs to find by reading every action.
pub(super) const SCHEMA_266: &str = concat!(
    "CREATE INDEX IF NOT EXISTS actions_unstarted_answers ON actions (id)
  WHERE action = 'answer' AND ended IS NULL AND pid IS NULL;
",
    counts!("push_subscriptions", "repeats", "summaries"),
    "PRAGMA user_version = 266;
"
);

// Each task whose last turn an API error ended, with no turn that ended well since: its run, the
// error, how many such turns in a row, when the daemon types its carry-on prompt, or the reason
// it blocks the task with. A release before it never fires `StopFailure`, so it writes no row.
// No foreign key, so a release before it may delete a task or run the row names.
pub(super) const SCHEMA_267: &str = "CREATE TABLE IF NOT EXISTS api_errors (
  task     INTEGER PRIMARY KEY,
  run      INTEGER NOT NULL,
  error    TEXT NOT NULL,
  count    INTEGER NOT NULL DEFAULT 1,
  retry_at TEXT,
  blocks   TEXT
);
PRAGMA user_version = 267;
";

// Each Seen or hand-over a person sent with a hold: the daemon applies it at `due`, unless it is
// withdrawn first, as `pending_answers` holds answers. A withdraw that came before its act is a
// `withdrawn` row with an empty `person`. Each cause's folded desk items, as the last pass saw
// them, and the items that came back once their cause cleared.
pub(super) const SCHEMA_268: &str = concat!(
    "CREATE TABLE IF NOT EXISTS pending_acts (
  call     TEXT PRIMARY KEY,
  act      TEXT NOT NULL CHECK (act IN ('ack', 'handover')),
  kind     TEXT NOT NULL,
  item     TEXT NOT NULL,
  revision INTEGER,
  mark     TEXT,
  person   TEXT NOT NULL,
  due      TEXT NOT NULL,
  created  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  ended    TEXT,
  outcome  TEXT CHECK (outcome IN ('applied', 'withdrawn', 'refused')),
  why      TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS pending_acts_waiting ON pending_acts (act, kind, item)
  WHERE outcome IS NULL;
CREATE INDEX IF NOT EXISTS pending_acts_due ON pending_acts (due) WHERE outcome IS NULL;
CREATE TABLE IF NOT EXISTS ask_takebacks (
  ask      INTEGER PRIMARY KEY,
  revision INTEGER NOT NULL,
  person   TEXT NOT NULL,
  at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE TABLE IF NOT EXISTS fold_members (
  cause TEXT NOT NULL,
  line  TEXT NOT NULL,
  kind  TEXT NOT NULL,
  item  TEXT NOT NULL,
  PRIMARY KEY (cause, kind, item)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS fold_returns (
  kind  TEXT NOT NULL,
  item  TEXT NOT NULL,
  cause TEXT NOT NULL,
  line  TEXT NOT NULL,
  at    TEXT NOT NULL,
  PRIMARY KEY (kind, item)
) WITHOUT ROWID;
",
    bumps!("pending_acts", "fold_returns"),
    counts!("pending_acts", "fold_returns"),
    "PRAGMA user_version = 268;
"
);

// How each `record` command's run before the change went: the merge-base it checked out, and its
// state and reason as `evidence_records` holds the head's (docs/daemon/evidence.md#before-and-after).
pub(super) const SCHEMA_269: &str = concat!(
    "CREATE TABLE IF NOT EXISTS evidence_befores (
  run        INTEGER PRIMARY KEY,
  commit_sha TEXT,
  state      TEXT NOT NULL CHECK (state IN ('recorded', 'refused', 'failed')),
  reason     TEXT
);
",
    bumps!("evidence_befores"),
    "PRAGMA user_version = 269;
"
);

// Each preview a person started with `priory preview`: its task, the digest of its secret, the
// process group of its app with the group leader's start time, its systemd scope, when the app
// first answered on its port, and why it stopped (docs/daemon/previews.md). At most one is live.
pub(super) const SCHEMA_270: &str = concat!(
    "CREATE TABLE IF NOT EXISTS previews (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  task    INTEGER NOT NULL,
  key     TEXT NOT NULL,
  state   TEXT NOT NULL DEFAULT 'wanted' CHECK (state IN ('wanted', 'running', 'stopping', 'stopped')),
  pid     INTEGER,
  pid_started INTEGER,
  unit    TEXT,
  answered TEXT,
  reason  TEXT,
  created TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  started TEXT,
  ended   TEXT
);
",
    bumps!("previews"),
    "PRAGMA user_version = 270;
"
);
