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

// Where each run's read of its session's subagent transcripts stopped, as a JSON object of byte
// offsets by file name (docs/daemon/spend.md). A run that started before has no row and counts no
// subagent turns. And the 1 hour part of each step's cache writes, as `step_tokens` keeps the
// rest, which `prices.toml` may price apart. Side tables, unlike ADD COLUMN, run again on a file
// the upgrade tests set back.
pub(super) const SCHEMA_269: &str = "CREATE TABLE IF NOT EXISTS subagent_reads (
  run     INTEGER PRIMARY KEY,
  offsets TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS step_tokens_1h (
  task           INTEGER NOT NULL,
  time           TEXT NOT NULL,
  cache_write_1h INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS step_tokens_1h_by_task ON step_tokens_1h (task);
CREATE TRIGGER IF NOT EXISTS step_tokens_1h_cleared AFTER UPDATE OF tokens ON tasks
  WHEN NEW.tokens IS NULL AND OLD.tokens IS NOT NULL
BEGIN
  DELETE FROM step_tokens_1h WHERE task = NEW.id;
END;
CREATE TRIGGER IF NOT EXISTS step_tokens_1h_settled AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('done', 'failed', 'dropped')
BEGIN
  DELETE FROM step_tokens_1h WHERE task = NEW.id;
END;
CREATE TRIGGER IF NOT EXISTS step_tokens_1h_added AFTER UPDATE OF tokens ON tasks
  WHEN NEW.tokens IS NOT NULL AND NEW.tokens IS NOT OLD.tokens
    AND coalesce(json_extract(NEW.tokens, '$.cache_write_1h'), 0)
      IS NOT coalesce(json_extract(OLD.tokens, '$.cache_write_1h'), 0)
BEGIN
  INSERT INTO step_tokens_1h (task, time, cache_write_1h)
  VALUES (NEW.id, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
    coalesce(json_extract(NEW.tokens, '$.cache_write_1h'), 0)
      - coalesce(json_extract(OLD.tokens, '$.cache_write_1h'), 0));
END;
PRAGMA user_version = 269;
";

// The gate each task blocked at because no result named a commit: the daemon enters it once every
// pull request of the task merged. A change of the task's state or reason forgets it.
pub(super) const SCHEMA_270: &str = "CREATE TABLE IF NOT EXISTS commitless_gates (
  task INTEGER PRIMARY KEY,
  gate TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS commitless_gates_forgotten AFTER UPDATE OF state, reason ON tasks
  WHEN NEW.state IS NOT OLD.state OR NEW.reason IS NOT OLD.reason
BEGIN
  DELETE FROM commitless_gates WHERE task = NEW.id;
END;
PRAGMA user_version = 270;
";

// What another runner sent of its task's page and of its live run's screen, which only this machine
// wanted, and on the runner, each machine's want of one of its live runs' screens with the hash it
// sent last (docs/daemon/runners.md#a-tasks-detail-on-request).
pub(super) const SCHEMA_271: &str = concat!(
    "CREATE TABLE IF NOT EXISTS remote_task_details (
  runner   TEXT NOT NULL,
  key      TEXT NOT NULL,
  data     TEXT NOT NULL,
  read     TEXT NOT NULL,
  received INTEGER NOT NULL,
  PRIMARY KEY (runner, key)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS remote_screens (
  runner   TEXT NOT NULL,
  run      INTEGER NOT NULL,
  data     TEXT NOT NULL,
  taken    TEXT NOT NULL,
  received INTEGER NOT NULL,
  PRIMARY KEY (runner, run)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS screen_wants (
  run    INTEGER NOT NULL,
  desk   TEXT NOT NULL,
  wanted INTEGER NOT NULL,
  sent   INTEGER,
  hash   TEXT,
  PRIMARY KEY (run, desk)
) WITHOUT ROWID;
",
    bumps!("remote_task_details"),
    counts!("remote_task_details"),
    "PRAGMA user_version = 271;
"
);

// How each `record` command's run before the change went: the merge-base it checked out, and its
// state and reason as `evidence_records` holds the head's (docs/daemon/evidence.md#before-and-after).
pub(super) const SCHEMA_272: &str = concat!(
    "CREATE TABLE IF NOT EXISTS evidence_befores (
  run        INTEGER PRIMARY KEY,
  commit_sha TEXT,
  state      TEXT NOT NULL CHECK (state IN ('recorded', 'refused', 'failed')),
  reason     TEXT
);
",
    bumps!("evidence_befores"),
    "PRAGMA user_version = 272;
"
);

// Each preview a person started with `priory preview`: its task, the digest of its secret, the
// process group of its app with the group leader's start time, its systemd scope, when the app
// first answered on its port, and why it stopped (docs/daemon/previews.md). At most one is live.
pub(super) const SCHEMA_273: &str = concat!(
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
    "PRAGMA user_version = 273;
"
);

// Moves of a task that waits for room (docs/daemon/runners.md#moving-a-task-to-a-runner-with-room):
// the open offer of each key every runner read and the claim that answered it, the wants this
// runner answered, the declines it got, since when each of its tasks waits for room, and each
// move a task of this runner made, out or in.
pub(super) const SCHEMA_274: &str = concat!(
    "CREATE TABLE IF NOT EXISTS task_offers (
  key        TEXT PRIMARY KEY,
  offer      TEXT NOT NULL,
  owner      TEXT NOT NULL,
  dest       TEXT NOT NULL,
  generation INTEGER,
  at         TEXT NOT NULL,
  claim      INTEGER,
  data       TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS offer_answers (
  want  TEXT PRIMARY KEY,
  offer TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS offer_consents (
  key   TEXT PRIMARY KEY,
  task  INTEGER NOT NULL,
  offer TEXT NOT NULL,
  says  TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS offer_declines (
  key    TEXT NOT NULL,
  runner TEXT NOT NULL,
  at     TEXT NOT NULL,
  reason TEXT NOT NULL,
  PRIMARY KEY (key, runner)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS room_waits (
  task  INTEGER PRIMARY KEY,
  since TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS task_moves (
  task   INTEGER PRIMARY KEY,
  key    TEXT NOT NULL,
  src    TEXT NOT NULL,
  dst    TEXT NOT NULL,
  waited INTEGER NOT NULL,
  why    TEXT NOT NULL,
  at     TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS moves_off (
  id     INTEGER PRIMARY KEY CHECK (id = 1),
  runner TEXT NOT NULL
);
",
    counts!("task_moves", "moves_off"),
    "PRAGMA user_version = 274;
"
);

// An outer upsert overrides a trigger's OR REPLACE, so each trigger upserts.
// A report's date, greeting and counts, as a trigger reads them from `NEW.report` of `reports`.
// `comments_open` counts the unresolved threads on rows the report still shows.
macro_rules! report_head {
    () => {
        "json_extract(NEW.report, '$.date'), json_extract(NEW.report, '$.greeting'),
  (SELECT count(*) FROM json_each(NEW.report, '$.sections') AS section,
     json_each(section.value, '$.rows') AS row
   WHERE json_type(row.value, '$.pick') = 'object'
     AND json_extract(row.value, '$.pick.chosen') IS NULL),
  (SELECT count(*) FROM json_each(NEW.report, '$.sections') AS section,
     json_each(section.value, '$.rows') AS row
   WHERE json_type(row.value, '$.pick') = 'object'),
  (SELECT count(*) FROM row_comments AS thread
   WHERE thread.task = NEW.task AND thread.reply_to IS NULL AND NOT thread.resolved
     AND thread.row IN (SELECT json_extract(row.value, '$.id')
       FROM json_each(NEW.report, '$.sections') AS section,
         json_each(section.value, '$.rows') AS row))"
    };
}

// Another runner's report head, from `NEW` of `remote_reports`. A post carries its runner's counts,
// writer and series. A count that is no integer, or a post from a release before them, counts from
// its sections; that post has no writer and the series of its key's trigger when the key names a
// schedule's firing.
macro_rules! remote_report_head {
    () => {
        "json_extract(NEW.report, '$.date'), json_extract(NEW.report, '$.greeting'),
  CASE json_type(NEW.report, '$.picks.open') WHEN 'integer' THEN json_extract(NEW.report, '$.picks.open') ELSE
    (SELECT count(*) FROM json_each(NEW.report, '$.sections') AS section,
       json_each(section.value, '$.rows') AS row
     WHERE json_type(row.value, '$.pick') = 'object'
       AND json_extract(row.value, '$.pick.chosen') IS NULL) END,
  CASE json_type(NEW.report, '$.picks.total') WHEN 'integer' THEN json_extract(NEW.report, '$.picks.total') ELSE
    (SELECT count(*) FROM json_each(NEW.report, '$.sections') AS section,
       json_each(section.value, '$.rows') AS row
     WHERE json_type(row.value, '$.pick') = 'object') END,
  CASE json_type(NEW.report, '$.comments_open') WHEN 'integer' THEN json_extract(NEW.report, '$.comments_open') ELSE
    (SELECT count(DISTINCT json_extract(thread.value, '$.id'))
     FROM json_each(NEW.report, '$.sections') AS section,
       json_each(section.value, '$.rows') AS row, json_each(row.value, '$.comments') AS thread
     WHERE NOT json_extract(thread.value, '$.resolved')) END,
  json_extract(NEW.report, '$.writer'), json_extract(NEW.report, '$.writer.abbot.id'),
  CASE WHEN json_type(NEW.report, '$.series') IS NOT NULL THEN json_extract(NEW.report, '$.series')
    WHEN NEW.key GLOB 'schedule:?*@*'
      AND substr(NEW.key, instr(NEW.key, '@') + 1) GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]*'
    THEN 'trigger/' || substr(NEW.key, 10, instr(NEW.key, '@') - 10) END"
    };
}

macro_rules! report_heads_set {
    () => {
        "date = excluded.date, greeting = excluded.greeting, picks_open = excluded.picks_open,
    picks_total = excluded.picks_total, comments_open = excluded.comments_open"
    };
}

// What the reports list shows of each report without reading the report itself: its date,
// greeting and pick and thread counts, which triggers keep, and its writer and series, which
// the report's first write by this release sets and later writes keep (docs/daemon/reports.md).
pub(super) const SCHEMA_275: &str = concat!(
    "CREATE TABLE IF NOT EXISTS report_heads (
  task          INTEGER PRIMARY KEY,
  date          TEXT,
  greeting      TEXT,
  picks_open    INTEGER NOT NULL,
  picks_total   INTEGER NOT NULL,
  comments_open INTEGER NOT NULL,
  writer        TEXT,
  abbot         TEXT,
  series        TEXT
);
CREATE INDEX IF NOT EXISTS report_heads_by_series ON report_heads (series);
CREATE TABLE IF NOT EXISTS remote_report_heads (
  runner        TEXT NOT NULL,
  task          INTEGER NOT NULL,
  date          TEXT,
  greeting      TEXT,
  picks_open    INTEGER NOT NULL,
  picks_total   INTEGER NOT NULL,
  comments_open INTEGER NOT NULL,
  writer        TEXT,
  abbot         TEXT,
  series        TEXT,
  PRIMARY KEY (runner, task)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS remote_report_heads_by_series ON remote_report_heads (series);
INSERT INTO report_heads (task, date, greeting, picks_open, picks_total, comments_open, writer,
    abbot, series)
  SELECT NEW.task, ",
    report_head!(),
    ",
    CASE WHEN tasks.id IS NOT NULL THEN json_object(
      'abbot', json(CASE WHEN json_extract(tasks.labels, '$.abbot') IS NOT NULL
        THEN json_object('id', json_extract(tasks.labels, '$.abbot'), 'name', NULL) END),
      'trigger', tasks.trigger, 'source', NULL, 'workflow', tasks.workflow) END,
    json_extract(tasks.labels, '$.abbot'),
    CASE WHEN tasks.trigger <> 'cli' THEN 'trigger/' || tasks.trigger END
  FROM reports AS NEW LEFT JOIN tasks ON tasks.id = NEW.task WHERE true
  ON CONFLICT DO NOTHING;
INSERT INTO remote_report_heads (runner, task, date, greeting, picks_open, picks_total,
    comments_open, writer, abbot, series)
  SELECT NEW.runner, NEW.task, ",
    remote_report_head!(),
    "
  FROM remote_reports AS NEW WHERE true
  ON CONFLICT DO NOTHING;
CREATE TRIGGER IF NOT EXISTS report_heads_insert AFTER INSERT ON reports BEGIN
  INSERT INTO report_heads (task, date, greeting, picks_open, picks_total, comments_open)
  SELECT NEW.task, ",
    report_head!(),
    " WHERE true
  ON CONFLICT (task) DO UPDATE SET ",
    report_heads_set!(),
    ";
END;
CREATE TRIGGER IF NOT EXISTS report_heads_update AFTER UPDATE ON reports BEGIN
  INSERT INTO report_heads (task, date, greeting, picks_open, picks_total, comments_open)
  SELECT NEW.task, ",
    report_head!(),
    " WHERE true
  ON CONFLICT (task) DO UPDATE SET ",
    report_heads_set!(),
    ";
END;
CREATE TRIGGER IF NOT EXISTS report_heads_delete AFTER DELETE ON reports BEGIN
  DELETE FROM report_heads WHERE task = OLD.task;
END;
CREATE TRIGGER IF NOT EXISTS remote_report_heads_insert AFTER INSERT ON remote_reports BEGIN
  INSERT INTO remote_report_heads (runner, task, date, greeting, picks_open, picks_total,
    comments_open, writer, abbot, series)
  SELECT NEW.runner, NEW.task, ",
    remote_report_head!(),
    " WHERE true
  ON CONFLICT (runner, task) DO UPDATE SET ",
    report_heads_set!(),
    ", writer = excluded.writer, abbot = excluded.abbot, series = excluded.series;
END;
CREATE TRIGGER IF NOT EXISTS remote_report_heads_update AFTER UPDATE ON remote_reports BEGIN
  INSERT INTO remote_report_heads (runner, task, date, greeting, picks_open, picks_total,
    comments_open, writer, abbot, series)
  SELECT NEW.runner, NEW.task, ",
    remote_report_head!(),
    " WHERE true
  ON CONFLICT (runner, task) DO UPDATE SET ",
    report_heads_set!(),
    ", writer = excluded.writer, abbot = excluded.abbot, series = excluded.series;
END;
CREATE TRIGGER IF NOT EXISTS remote_report_heads_delete AFTER DELETE ON remote_reports BEGIN
  DELETE FROM remote_report_heads WHERE runner = OLD.runner AND task = OLD.task;
END;
PRAGMA user_version = 275;
"
);

// A report's headline and line, which the reports list shows without reading the report, kept
// by triggers beside the report heads (docs/daemon/reports.md).
pub(super) const SCHEMA_276: &str = "CREATE TABLE IF NOT EXISTS report_titles (
  task     INTEGER PRIMARY KEY,
  headline TEXT,
  line     TEXT
);
CREATE TABLE IF NOT EXISTS remote_report_titles (
  runner   TEXT NOT NULL,
  task     INTEGER NOT NULL,
  headline TEXT,
  line     TEXT,
  PRIMARY KEY (runner, task)
) WITHOUT ROWID;
INSERT INTO report_titles (task, headline, line)
  SELECT task, json_extract(report, '$.headline'), json_extract(report, '$.line') FROM reports
  WHERE true ON CONFLICT DO NOTHING;
INSERT INTO remote_report_titles (runner, task, headline, line)
  SELECT runner, task, json_extract(report, '$.headline'), json_extract(report, '$.line')
  FROM remote_reports WHERE true ON CONFLICT DO NOTHING;
CREATE TRIGGER IF NOT EXISTS report_titles_insert AFTER INSERT ON reports BEGIN
  INSERT INTO report_titles (task, headline, line)
  SELECT NEW.task, json_extract(NEW.report, '$.headline'), json_extract(NEW.report, '$.line')
  WHERE true ON CONFLICT (task) DO UPDATE SET headline = excluded.headline, line = excluded.line;
END;
CREATE TRIGGER IF NOT EXISTS report_titles_update AFTER UPDATE ON reports BEGIN
  INSERT INTO report_titles (task, headline, line)
  SELECT NEW.task, json_extract(NEW.report, '$.headline'), json_extract(NEW.report, '$.line')
  WHERE true ON CONFLICT (task) DO UPDATE SET headline = excluded.headline, line = excluded.line;
END;
CREATE TRIGGER IF NOT EXISTS report_titles_delete AFTER DELETE ON reports BEGIN
  DELETE FROM report_titles WHERE task = OLD.task;
END;
CREATE TRIGGER IF NOT EXISTS remote_report_titles_insert AFTER INSERT ON remote_reports BEGIN
  INSERT INTO remote_report_titles (runner, task, headline, line)
  SELECT NEW.runner, NEW.task, json_extract(NEW.report, '$.headline'),
    json_extract(NEW.report, '$.line')
  WHERE true ON CONFLICT (runner, task) DO UPDATE SET headline = excluded.headline,
    line = excluded.line;
END;
CREATE TRIGGER IF NOT EXISTS remote_report_titles_update AFTER UPDATE ON remote_reports BEGIN
  INSERT INTO remote_report_titles (runner, task, headline, line)
  SELECT NEW.runner, NEW.task, json_extract(NEW.report, '$.headline'),
    json_extract(NEW.report, '$.line')
  WHERE true ON CONFLICT (runner, task) DO UPDATE SET headline = excluded.headline,
    line = excluded.line;
END;
CREATE TRIGGER IF NOT EXISTS remote_report_titles_delete AFTER DELETE ON remote_reports BEGIN
  DELETE FROM remote_report_titles WHERE runner = OLD.runner AND task = OLD.task;
END;
PRAGMA user_version = 276;
";

// Each gate a person's `stop` on its breaker's ask ended, with the inbox's newest entry then: a new
// head, a merge or a close after it reopens the gates (docs/daemon/waits.md#a-breakers-options).
// An ended task forgets its rows.
pub(super) const SCHEMA_277: &str = concat!(
    "CREATE TABLE IF NOT EXISTS stopped_watches (
  wait INTEGER PRIMARY KEY,
  ask  INTEGER NOT NULL,
  mark INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS an_ended_task_forgets_its_stopped_watches AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('done', 'failed', 'dropped') AND OLD.state IS NOT NEW.state BEGIN
  DELETE FROM stopped_watches WHERE wait IN (SELECT id FROM waits WHERE task = NEW.id);
END;
",
    bumps!("stopped_watches"),
    "PRAGMA user_version = 277;
"
);

// Why a person's say to a task would be refused, as its owner's held message says it: the copy
// another runner keeps for its page, or on the owner the refusal it last published.
pub(super) const SCHEMA_278: &str = concat!(
    "CREATE TABLE IF NOT EXISTS claim_say_refusals (
  key       TEXT PRIMARY KEY,
  runner    TEXT,
  refusal   TEXT,
  published TEXT
) WITHOUT ROWID;
",
    counts!("claim_say_refusals"),
    "PRAGMA user_version = 278;
"
);

// The JSON object a `run` action with `result = "json"` printed as its last line, by action, and
// the task's generation it belongs to (docs/daemon/tools.md#a-json-result).
pub(super) const SCHEMA_279: &str = concat!(
    "CREATE TABLE IF NOT EXISTS action_results (
  action     INTEGER PRIMARY KEY,
  generation INTEGER NOT NULL,
  object     TEXT NOT NULL
);
",
    bumps!("action_results"),
    "PRAGMA user_version = 279;
"
);

// What finds the part of a report each comment thread is on, and its quote, by comment, and each
// report's open threads on every part (docs/daemon/reports.md#comment-on-a-part). A release before
// it keeps `report_heads.comments_open`, which counts the threads on rows only.
macro_rules! open_threads {
    () => {
        "(SELECT count(*) FROM row_comments AS thread
   WHERE thread.task = NEW.task AND thread.reply_to IS NULL AND NOT thread.resolved
     AND (EXISTS (SELECT 1 FROM report_comment_anchors AS anchor WHERE anchor.comment = thread.id)
       OR thread.row IN (SELECT json_extract(row.value, '$.id')
         FROM json_each(NEW.report, '$.sections') AS section,
           json_each(section.value, '$.rows') AS row)))"
    };
}

pub(super) const SCHEMA_280: &str = concat!(
    "CREATE TABLE IF NOT EXISTS report_comment_anchors (
  comment    INTEGER PRIMARY KEY,
  kind       TEXT NOT NULL,
  section    TEXT,
  key        TEXT,
  quote      TEXT NOT NULL,
  digest     TEXT NOT NULL,
  occurrence INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS report_comment_counts (
  task INTEGER PRIMARY KEY,
  open INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS report_comment_counts_insert AFTER INSERT ON reports BEGIN
  INSERT INTO report_comment_counts (task, open) SELECT NEW.task, ",
    open_threads!(),
    " WHERE true
  ON CONFLICT (task) DO UPDATE SET open = excluded.open;
END;
CREATE TRIGGER IF NOT EXISTS report_comment_counts_update AFTER UPDATE ON reports BEGIN
  INSERT INTO report_comment_counts (task, open) SELECT NEW.task, ",
    open_threads!(),
    " WHERE true
  ON CONFLICT (task) DO UPDATE SET open = excluded.open;
END;
CREATE TRIGGER IF NOT EXISTS report_comment_counts_delete AFTER DELETE ON reports BEGIN
  DELETE FROM report_comment_counts WHERE task = OLD.task;
END;
PRAGMA user_version = 280;
"
);

// A person's comments, reply or reopen on a report whose task ended, as the message to the
// report's abbot that the daemon publishes once the write commits (docs/daemon/reports.md).
pub(super) const SCHEMA_281: &str = "CREATE TABLE IF NOT EXISTS abbot_deliveries (
  key   TEXT PRIMARY KEY,
  abbot TEXT NOT NULL,
  text  TEXT NOT NULL
);
PRAGMA user_version = 281;
";

// The reports a person opened in the reader, by their runner ('' for this machine) and task, and
// for another runner's the task's key, so a number that runner reuses starts unread. The upgrade
// counts each report already stored as read (docs/daemon/reports.md).
pub(super) const SCHEMA_282: &str = concat!(
    "CREATE TABLE IF NOT EXISTS report_reads (
  person  TEXT NOT NULL,
  runner  TEXT NOT NULL,
  task    INTEGER NOT NULL,
  key     TEXT,
  read_at TEXT NOT NULL,
  PRIMARY KEY (person, runner, task)
) WITHOUT ROWID;
INSERT INTO report_reads (person, runner, task, key, read_at)
  SELECT 'me', '', task, NULL, strftime('%Y-%m-%dT%H:%M:%SZ', 'now') FROM reports;
INSERT INTO report_reads (person, runner, task, key, read_at)
  SELECT 'me', runner, task, key, strftime('%Y-%m-%dT%H:%M:%SZ', 'now') FROM remote_reports;
",
    bumps!("report_reads"),
    "PRAGMA user_version = 282;
"
);

// The report a person's message to an abbot is about, by its `heard` entry's id, which the talk
// shows with the message. Its trigger drops a row with its entry (docs/reference/abbots.md#messages).
pub(super) const SCHEMA_283: &str = "CREATE TABLE IF NOT EXISTS journal_abouts (
  id    TEXT PRIMARY KEY,
  about TEXT NOT NULL
) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS journal_abouts_gone AFTER DELETE ON journal_entries BEGIN
  DELETE FROM journal_abouts WHERE id = OLD.id;
END;
PRAGMA user_version = 283;
";

// A person's say to a running task, which the run's tool hook shows during the turn. Its `token`
// in the run's transcript proves the agent got it. A `later` say is too long for a call, or waits
// behind one that is, and is typed after the turn (docs/daemon/routing.md#a-persons-say-during-a-turn).
pub(super) const SCHEMA_284: &str = "CREATE TABLE IF NOT EXISTS say_news (
  id      INTEGER PRIMARY KEY,
  task    INTEGER NOT NULL,
  run     INTEGER NOT NULL,
  prompt  INTEGER NOT NULL,
  said    TEXT NOT NULL,
  token   TEXT NOT NULL,
  created TEXT NOT NULL,
  offered TEXT,
  offset  INTEGER,
  read    TEXT,
  ended   TEXT,
  later   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS say_news_by_run ON say_news (run) WHERE read IS NULL AND ended IS NULL;
CREATE INDEX IF NOT EXISTS say_news_by_task ON say_news (task);
PRAGMA user_version = 284;
";

// The Claude account a run started on, by its name in the runner file and the account's id. A run
// with no row ran on the main account (docs/daemon/spend.md#several-accounts).
pub(super) const SCHEMA_285: &str = "CREATE TABLE IF NOT EXISTS run_accounts (
  run      INTEGER PRIMARY KEY,
  name     TEXT NOT NULL,
  identity TEXT
);
PRAGMA user_version = 285;
";

// A session a person dropped with `priory fresh`, which no run resumes again
// (docs/daemon/sessions.md#starting-a-new-session-by-hand).
pub(super) const SCHEMA_286: &str = "CREATE TABLE IF NOT EXISTS dropped_sessions (
  session TEXT PRIMARY KEY,
  task    INTEGER NOT NULL,
  dropped TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 286;
";
