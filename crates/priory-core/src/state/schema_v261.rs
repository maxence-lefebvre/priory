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

// Where each run's read of its session's subagent transcripts stopped, as a JSON object of byte
// offsets by file name (docs/daemon/spend.md). Null for a run that started before, which counts
// no subagent turns.
pub(super) const SCHEMA_265: &str = "ALTER TABLE runs ADD COLUMN subagents TEXT;
PRAGMA user_version = 265;
";

// The 1 hour part of each step's cache writes, which `prices.toml` may price apart.
pub(super) const SCHEMA_266: &str = "ALTER TABLE step_tokens ADD COLUMN cache_write_1h INTEGER NOT NULL DEFAULT 0;
DROP TRIGGER IF EXISTS step_tokens_added;
CREATE TRIGGER step_tokens_added AFTER UPDATE OF tokens ON tasks
  WHEN NEW.tokens IS NOT NULL AND NEW.tokens IS NOT OLD.tokens
BEGIN
  INSERT INTO step_tokens (task, time, input, output, cache_read, cache_write, cache_write_1h)
  VALUES (NEW.id, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
    coalesce(json_extract(NEW.tokens, '$.input'), 0) - coalesce(json_extract(OLD.tokens, '$.input'), 0),
    coalesce(json_extract(NEW.tokens, '$.output'), 0) - coalesce(json_extract(OLD.tokens, '$.output'), 0),
    coalesce(json_extract(NEW.tokens, '$.cache_read'), 0)
      - coalesce(json_extract(OLD.tokens, '$.cache_read'), 0),
    coalesce(json_extract(NEW.tokens, '$.cache_write'), 0)
      - coalesce(json_extract(OLD.tokens, '$.cache_write'), 0),
    coalesce(json_extract(NEW.tokens, '$.cache_write_1h'), 0)
      - coalesce(json_extract(OLD.tokens, '$.cache_write_1h'), 0));
END;
PRAGMA user_version = 266;
";
