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

// What an abbot's caps read: the trace by type and time, so a window's spend reads only its priced
// records; the seven-day reading each time it changes, whose rise prices a percent of the week; the
// rate last priced from them; each abbot's breaker, open until a person answers its ask; and the
// desk line of each abbot whose percent caps hold nothing for want of a rate.
pub(super) const SCHEMA_201: &str =
    "CREATE INDEX IF NOT EXISTS trace_by_type_time ON trace (type, time);
CREATE TABLE IF NOT EXISTS usage_samples (
  at        TEXT PRIMARY KEY,
  used      REAL NOT NULL,
  resets_at TEXT
);
CREATE TABLE IF NOT EXISTS abbot_rate (
  id            INTEGER PRIMARY KEY CHECK (id = 1),
  sample        TEXT NOT NULL,
  usd_per_point REAL
);
CREATE TABLE IF NOT EXISTS abbot_breakers (
  abbot         TEXT PRIMARY KEY,
  tripped       TEXT NOT NULL,
  ask           INTEGER NOT NULL,
  offer         TEXT NOT NULL,
  until         TEXT,
  resumed_until TEXT
);
CREATE TABLE IF NOT EXISTS abbot_notices (
  abbot TEXT PRIMARY KEY,
  line  TEXT NOT NULL
);
PRAGMA user_version = 201;
";

// A file an early build of schema 201 wrote lacks the notices and the trace's index by type and
// time. Its unused index by time alone stays, since an additive migration drops nothing.
pub(super) const SCHEMA_202: &str =
    "CREATE INDEX IF NOT EXISTS trace_by_type_time ON trace (type, time);
CREATE TABLE IF NOT EXISTS abbot_notices (
  abbot TEXT PRIMARY KEY,
  line  TEXT NOT NULL
);
PRAGMA user_version = 202;
";

// Each abbot a person retired, as the newest `priory.abbot.set` on the log left it.
pub(super) const SCHEMA_203: &str = "CREATE TABLE IF NOT EXISTS abbot_states (
  abbot   TEXT PRIMARY KEY,
  retired INTEGER NOT NULL,
  at      TEXT NOT NULL,
  message TEXT NOT NULL
);
PRAGMA user_version = 203;
";

// The tracker items each task here and each runner's claim is about, with the claim's workflow,
// and how and when each claim's task ended, so a second request of one subject and workflow joins
// or settles under any key.
pub(super) const SCHEMA_204: &str = "CREATE TABLE IF NOT EXISTS task_subjects (
  task    INTEGER NOT NULL,
  subject TEXT NOT NULL,
  PRIMARY KEY (task, subject)
);
CREATE INDEX IF NOT EXISTS task_subjects_by_subject ON task_subjects (subject);
CREATE TABLE IF NOT EXISTS claim_subjects (
  key      TEXT NOT NULL,
  subject  TEXT NOT NULL,
  workflow TEXT,
  PRIMARY KEY (key, subject)
);
CREATE INDEX IF NOT EXISTS claim_subjects_by_subject ON claim_subjects (subject);
CREATE TABLE IF NOT EXISTS claim_ends (
  key        TEXT PRIMARY KEY,
  outcome    TEXT NOT NULL,
  decided_by TEXT,
  ended      TEXT
);
PRAGMA user_version = 204;
";

// The order each person keeps the abbots in, as a JSON list of ids.
pub(super) const SCHEMA_205: &str = "CREATE TABLE IF NOT EXISTS abbot_orders (
  person TEXT PRIMARY KEY,
  ids    TEXT NOT NULL
);
PRAGMA user_version = 205;
";

// The trace by the task each record names, and the tasks by the abbot they belong to, so an
// abbot's panel prices and lists only the tasks it shows.
pub(super) const SCHEMA_206: &str =
    "CREATE INDEX IF NOT EXISTS trace_by_task ON trace (CAST(json_extract(event, '$.data.task') AS INTEGER));
CREATE INDEX IF NOT EXISTS tasks_by_abbot ON tasks (json_extract(labels, '$.abbot'));
PRAGMA user_version = 206;
";

// `report_posts` holds the revision of each report this runner last posted. `remote_reports`
// keeps the newest post of each report another runner holds, and `report_outcomes` what a runner
// made of a pick or comment verb another machine sent it, and `report_parts` the parts of a report
// still on their way, with when each came. `report_replay` asks a runner's first tick to apply the
// report posts a release before it recorded as ignored. `report_history` says when this runner
// began posting, before which its reports are history it posts a few at a time, from `next`.
pub(super) const SCHEMA_207: &str = concat!(
    "CREATE TABLE IF NOT EXISTS report_posts (
  task     INTEGER PRIMARY KEY,
  revision INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS remote_reports (
  runner   TEXT NOT NULL,
  task     INTEGER NOT NULL,
  key      TEXT NOT NULL,
  revision INTEGER NOT NULL,
  written  INTEGER NOT NULL,
  put      TEXT NOT NULL,
  report   TEXT NOT NULL,
  cut      INTEGER,
  PRIMARY KEY (runner, task)
);
CREATE TABLE IF NOT EXISTS report_outcomes (
  submission TEXT PRIMARY KEY,
  runner     TEXT NOT NULL,
  outcome    TEXT NOT NULL,
  line       TEXT,
  why        TEXT
);
CREATE TABLE IF NOT EXISTS report_parts (
  runner   TEXT NOT NULL,
  task     INTEGER NOT NULL,
  revision INTEGER NOT NULL,
  part     INTEGER NOT NULL,
  parts    INTEGER NOT NULL,
  body     TEXT NOT NULL,
  received INTEGER NOT NULL,
  PRIMARY KEY (runner, task, revision, part)
);
CREATE TABLE IF NOT EXISTS report_replay (pending INTEGER NOT NULL);
INSERT INTO report_replay (pending) SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM report_replay);
CREATE TABLE IF NOT EXISTS report_history (
  since TEXT NOT NULL,
  next  INTEGER NOT NULL
);
INSERT INTO report_history (since, next)
  SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 0 WHERE NOT EXISTS (SELECT 1 FROM report_history);
",
    bumps!("remote_reports"),
    "PRAGMA user_version = 207;\n"
);

// `abbot_status_posts` holds what this runner last posted of each abbot, that post's epoch and
// version, when it posted it and when it last read the abbot. `remote_abbot_status` keeps each
// other runner's newest post per abbot, by epoch then version, with its newest wake's start. `abbot_status_replay` asks a first tick to apply the posts a
// release before it recorded as ignored.
pub(super) const SCHEMA_208: &str = concat!(
    "CREATE TABLE IF NOT EXISTS abbot_status_posts (
  abbot   TEXT PRIMARY KEY,
  epoch   INTEGER NOT NULL,
  version INTEGER NOT NULL,
  posted  INTEGER NOT NULL,
  checked INTEGER NOT NULL,
  said    TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS remote_abbot_status (
  runner  TEXT NOT NULL,
  abbot   TEXT NOT NULL,
  epoch   INTEGER NOT NULL,
  version INTEGER NOT NULL,
  at      TEXT NOT NULL,
  newest  TEXT,
  status  TEXT NOT NULL,
  PRIMARY KEY (runner, abbot)
);
CREATE TABLE IF NOT EXISTS abbot_status_replay (pending INTEGER NOT NULL);
INSERT INTO abbot_status_replay (pending)
  SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM abbot_status_replay);
",
    bumps!("remote_abbot_status"),
    "PRAGMA user_version = 208;\n"
);

// Each agent ask that asks a person to review something, which nothing answers but a person.
pub(super) const SCHEMA_209: &str = "CREATE TABLE IF NOT EXISTS ask_reviews (
  ask INTEGER PRIMARY KEY
);
PRAGMA user_version = 209;
";

// `result_links` and `ask_links` hold the links a result and an ask's current revision carry, as
// a JSON list (docs/reference/tools.md#links). A report keeps its links in its own JSON.
pub(super) const SCHEMA_210: &str = concat!(
    "CREATE TABLE IF NOT EXISTS result_links (
  run   INTEGER PRIMARY KEY,
  links TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS ask_links (
  ask   INTEGER PRIMARY KEY,
  links TEXT NOT NULL
);
",
    bumps!("result_links", "ask_links"),
    "PRAGMA user_version = 210;\n"
);

// A task's results, and the tasks of a key, which each tick reads for every claim.
pub(super) const SCHEMA_211: &str = "CREATE INDEX IF NOT EXISTS results_by_task ON results (task);
CREATE INDEX IF NOT EXISTS tasks_by_key ON tasks (key);
PRAGMA user_version = 211;
";

// Each runner's features from its newest alive message, and its newest want, for `priory runners`.
// One row per runner, which each newer message replaces.
pub(super) const SCHEMA_212: &str = "CREATE TABLE IF NOT EXISTS runner_features (
  runner   TEXT PRIMARY KEY,
  features TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS runner_wants (
  runner TEXT PRIMARY KEY,
  want   TEXT NOT NULL,
  time   TEXT NOT NULL,
  data   TEXT NOT NULL
);
PRAGMA user_version = 212;
";

// Partial indexes for the inbox reads of every pass: the requests the intake model decides, the
// unread reports, and the waiting requests `reoffer` offers again. Each query names its outcome
// or type as a literal, so its plan reads the index from the time it is prepared.
pub(super) const SCHEMA_213: &str =
    "CREATE INDEX IF NOT EXISTS inbox_deciding ON inbox (seq) WHERE outcome = 'deciding';
CREATE INDEX IF NOT EXISTS inbox_unread_reports ON inbox (seq)
  WHERE type = 'priory.report' AND read IS NULL;
CREATE INDEX IF NOT EXISTS inbox_offered ON inbox (outcome, seq)
  WHERE outcome = 'elsewhere' OR outcome = 'skipped';
PRAGMA user_version = 213;
";

// When each part of an open step's tokens was read: one row per update of `tasks.tokens`, holding
// what it added, so a window counts only the tokens read inside it. A step's rows go when its tokens
// clear or its task settles. An open step from before dates its tokens at the step's start.
pub(super) const SCHEMA_214: &str = "CREATE TABLE IF NOT EXISTS step_tokens (
  task        INTEGER NOT NULL,
  time        TEXT NOT NULL,
  input       INTEGER NOT NULL,
  output      INTEGER NOT NULL,
  cache_read  INTEGER NOT NULL,
  cache_write INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS step_tokens_by_task ON step_tokens (task);
CREATE TRIGGER IF NOT EXISTS step_tokens_added AFTER UPDATE OF tokens ON tasks
  WHEN NEW.tokens IS NOT NULL AND NEW.tokens IS NOT OLD.tokens
BEGIN
  INSERT INTO step_tokens (task, time, input, output, cache_read, cache_write) VALUES (NEW.id,
    strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
    coalesce(json_extract(NEW.tokens, '$.input'), 0) - coalesce(json_extract(OLD.tokens, '$.input'), 0),
    coalesce(json_extract(NEW.tokens, '$.output'), 0) - coalesce(json_extract(OLD.tokens, '$.output'), 0),
    coalesce(json_extract(NEW.tokens, '$.cache_read'), 0)
      - coalesce(json_extract(OLD.tokens, '$.cache_read'), 0),
    coalesce(json_extract(NEW.tokens, '$.cache_write'), 0)
      - coalesce(json_extract(OLD.tokens, '$.cache_write'), 0));
END;
CREATE TRIGGER IF NOT EXISTS step_tokens_cleared AFTER UPDATE OF tokens ON tasks
  WHEN NEW.tokens IS NULL AND OLD.tokens IS NOT NULL
BEGIN
  DELETE FROM step_tokens WHERE task = NEW.id;
END;
CREATE TRIGGER IF NOT EXISTS step_tokens_settled AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('done', 'failed', 'dropped')
BEGIN
  DELETE FROM step_tokens WHERE task = NEW.id;
END;
INSERT INTO step_tokens (task, time, input, output, cache_read, cache_write)
  SELECT id, coalesce(entered, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    coalesce(json_extract(tokens, '$.input'), 0), coalesce(json_extract(tokens, '$.output'), 0),
    coalesce(json_extract(tokens, '$.cache_read'), 0), coalesce(json_extract(tokens, '$.cache_write'), 0)
  FROM tasks WHERE tokens IS NOT NULL AND state NOT IN ('done', 'failed', 'dropped')
    AND NOT EXISTS (SELECT 1 FROM step_tokens WHERE step_tokens.task = tasks.id);
PRAGMA user_version = 214;
";

// The lines each merged pull request added and deleted, as the sweep counted them in Priory's clone,
// without its generated files. Null lines mark a merge whose commit the clone lacked when `tried`.
pub(super) const SCHEMA_215: &str = "CREATE TABLE IF NOT EXISTS merge_lines (
  pull_request TEXT PRIMARY KEY,
  added        INTEGER,
  deleted      INTEGER,
  generated    INTEGER,
  tried        TEXT NOT NULL
);
PRAGMA user_version = 215;
";

// The inbox messages of a queued prompt, which a merge of queued prompts moves and the outbox's
// foreign key checks on each delete.
pub(super) const SCHEMA_216: &str =
    "CREATE INDEX IF NOT EXISTS inbox_by_outbox ON inbox (outbox) WHERE outbox IS NOT NULL;
PRAGMA user_version = 216;
";

// The factory folder and the home of the daemon that last started on this file under its lock, so
// a `--once` beside it can tell whether it routes for the same factory.
pub(super) const SCHEMA_217: &str = "CREATE TABLE IF NOT EXISTS daemon_factory (
  id     INTEGER PRIMARY KEY CHECK (id = 1),
  folder TEXT NOT NULL,
  home   TEXT NOT NULL
);
PRAGMA user_version = 217;
";

// Each automatic repair the daemon woke a worker for: a conflict with the base at a head, or a
// gate whose head no check ran on. A second one of the same state asks a person instead.
pub(super) const SCHEMA_218: &str = "CREATE TABLE IF NOT EXISTS repairs (
  task     INTEGER NOT NULL,
  resource TEXT NOT NULL,
  kind     TEXT NOT NULL CHECK (kind IN ('conflict', 'no-checks')),
  head_sha TEXT NOT NULL,
  base_sha TEXT,
  wait     INTEGER NOT NULL,
  created  TEXT NOT NULL,
  PRIMARY KEY (task, resource, kind, head_sha)
);
PRAGMA user_version = 218;
";

// The branch on `origin` that a cloud run's session pushed to, once the daemon took a commit of it.
// A table of its own for the same reason as `cloud_heads`.
// And when the daemon asked a session that reported pushed work it could not find to add the
// run's trailer, once per run.
pub(super) const SCHEMA_219: &str = "CREATE TABLE IF NOT EXISTS cloud_pushed_branches (
  run    INTEGER PRIMARY KEY,
  branch TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS cloud_trailer_asks (
  run   INTEGER PRIMARY KEY,
  asked TEXT NOT NULL
);
PRAGMA user_version = 219;
";

// The pull request a task's link moved to: one of its own open ones that a result's commit or a
// close chose over the latest. `steps::pull_request` reads it while that pull request is open.
pub(super) const SCHEMA_220: &str = "CREATE TABLE IF NOT EXISTS pull_request_links (
  task     INTEGER PRIMARY KEY,
  resource TEXT NOT NULL
);
PRAGMA user_version = 220;
";

// Each red check a task's agent was told of at a head of a pull request, so the same failure
// wakes it once: `failure` is the check's `name (conclusion)`, with `: error` when known, and `seq`
// the inbox entry whose prompt told it. `counted` marks a telling with no gate that the next
// gate's fix-loop breaker compares with, until a breaker's ask ends the streak.
pub(super) const SCHEMA_221: &str = "CREATE TABLE IF NOT EXISTS red_heads (
  task     INTEGER NOT NULL,
  resource TEXT NOT NULL,
  head_sha TEXT NOT NULL,
  failure  TEXT NOT NULL,
  seq      INTEGER NOT NULL,
  counted  INTEGER NOT NULL,
  PRIMARY KEY (task, resource, head_sha, failure)
);
PRAGMA user_version = 221;
";

// Each runbook that belongs to no batch, keyed `runbook:<slug>`. Its steps, gates, notes and order
// sit in the `runbook_*` tables under that key. A release before it refused writes to such a key:
// each start rebuilds a runbook with a message above the inbox seq `until`, which this release
// moves past every runbook message it folds. `fold` is the fold version of the release that last
// started.
pub(super) const SCHEMA_222: &str = concat!(
    "CREATE TABLE IF NOT EXISTS runbooks (
  key       TEXT PRIMARY KEY,
  title     TEXT NOT NULL,
  issue     TEXT,
  task      TEXT,
  by        TEXT NOT NULL,
  opened    TEXT NOT NULL,
  closed    TEXT,
  closed_by TEXT,
  reason    TEXT
);
CREATE TABLE IF NOT EXISTS runbook_backfill (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  until INTEGER NOT NULL,
  fold  INTEGER NOT NULL
);
INSERT INTO runbook_backfill (id, until, fold) SELECT 1, 0, 0
WHERE NOT EXISTS (SELECT 1 FROM runbook_backfill);
",
    bumps!("runbooks"),
    "PRAGMA user_version = 222;
"
);

// The pull request each `pull_request` runbook step names, such as `github:acme/shop#301`, a side
// table so the upgrade tests can run it again. Its status is read from the inbox on each request.
// A release before it refuses such a step, and the first start after it rebuilds the runbook.
pub(super) const SCHEMA_223: &str = "CREATE TABLE IF NOT EXISTS runbook_pull_requests (
  batch        TEXT NOT NULL,
  id           TEXT NOT NULL,
  pull_request TEXT NOT NULL,
  PRIMARY KEY (batch, id)
);
PRAGMA user_version = 223;
";

// The runner of the message that first opened each standalone runbook, null from a view-only
// machine. The holder comes from it and the runner files: a side table, so the upgrade tests can
// run it again. A release before it opens a runbook with no row, and the first start after it
// rebuilds every runbook.
pub(super) const SCHEMA_224: &str = "CREATE TABLE IF NOT EXISTS runbook_holders (
  key    TEXT PRIMARY KEY,
  runner TEXT
);
PRAGMA user_version = 224;
";

// Each later check a task's agent left with `check_later`, by the check's key: `until` as resolved
// and as written, a hash of its text, and how many times it was published again after it ended
// without a run. The check's task lives on whichever runner claims the key; this row stays with
// its parent.
pub(super) const SCHEMA_225: &str = "CREATE TABLE IF NOT EXISTS later_checks (
  key     TEXT PRIMARY KEY,
  task    INTEGER NOT NULL,
  title   TEXT NOT NULL,
  until   TEXT NOT NULL,
  written TEXT NOT NULL,
  text    TEXT NOT NULL,
  attempt INTEGER NOT NULL DEFAULT 0,
  created TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE INDEX IF NOT EXISTS later_checks_by_task ON later_checks (task);
PRAGMA user_version = 225;
";

// Indexes for the hourly prune of heartbeats: each foreign key into the inbox, and the rows of the
// types it deletes. `runners::prune` writes the same types as literals, so its DELETEs use them.
pub(super) const SCHEMA_226: &str = "CREATE INDEX IF NOT EXISTS results_by_inbox ON results (inbox)
  WHERE inbox IS NOT NULL;
CREATE INDEX IF NOT EXISTS actions_by_inbox ON actions (inbox) WHERE inbox IS NOT NULL;
CREATE INDEX IF NOT EXISTS waits_by_inbox ON waits (inbox) WHERE inbox IS NOT NULL;
CREATE INDEX IF NOT EXISTS inbox_beats ON inbox (julianday(time))
  WHERE type IN ('priory.runner.alive', 'priory.diocese.alive') AND outcome = 'noted';
CREATE INDEX IF NOT EXISTS inbox_posts ON inbox (seq)
  WHERE type IN ('priory.task.posted', 'priory.runner.wanted');
PRAGMA user_version = 226;
";

// The copy queued of each prompt whose run's input row read empty with no submit: a dialog may have
// taken its paste. The original stays `uncertain` and no longer blocks its task or shows on the desk.
// `merged` says another prompt joined the copy, so a late submit of the original leaves it queued.
// Each prompt typed into a run, with the step it was typed at and whether a `UserPromptSubmit` came
// on its run after it, so a prompt the agent took under other words gets no copy, even once a next
// step carries it. And since when a dialog on a run's pane, or a pane tmux cannot read, holds its
// prompts back. Side tables, so the upgrade tests can run them again.
pub(super) const SCHEMA_227: &str = concat!(
    "CREATE TABLE IF NOT EXISTS outbox_resent (
  outbox INTEGER PRIMARY KEY,
  copy   INTEGER NOT NULL,
  merged INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS outbox_resent_by_copy ON outbox_resent (copy);
CREATE TABLE IF NOT EXISTS outbox_typed (
  outbox    INTEGER PRIMARY KEY,
  step      TEXT NOT NULL,
  submitted INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS run_dialogs (
  run    INTEGER PRIMARY KEY,
  since  TEXT NOT NULL,
  unread INTEGER NOT NULL DEFAULT 0,
  pushed INTEGER NOT NULL DEFAULT 0
);
",
    bumps!("outbox_resent", "run_dialogs"),
    "PRAGMA user_version = 227;
"
);

// Each `deployed` condition of a hold, by its `holds` row: what it waits for, and what the inbox's
// deployment events last said of it. `until` on the `holds` row is the end of its delay.
// And the words of each later check that waits for a deploy, whose `until` stays empty: a side
// table, unlike ADD COLUMN, runs again on a file the upgrade tests set back.
pub(super) const SCHEMA_228: &str = "CREATE TABLE IF NOT EXISTS deploy_holds (
  hold         INTEGER PRIMARY KEY,
  repo         TEXT NOT NULL,
  environment  TEXT NOT NULL,
  pull_request INTEGER,
  sha          TEXT,
  then_minutes INTEGER,
  give_up_days INTEGER NOT NULL,
  give_up      TEXT NOT NULL,
  deployed     TEXT,
  deployment   INTEGER,
  rolled_back  TEXT,
  unreadable   TEXT
);
CREATE TABLE IF NOT EXISTS later_check_waits (
  key   TEXT PRIMARY KEY,
  waits TEXT NOT NULL
);
PRAGMA user_version = 228;
";

// Each task that started ahead of the head of the queue while that head waited for room. A head
// gives at most `admission::PASSES` of them in one wait.
pub(super) const SCHEMA_229: &str = "CREATE TABLE IF NOT EXISTS queue_passes (
  head INTEGER NOT NULL,
  task INTEGER NOT NULL,
  PRIMARY KEY (head, task)
);
PRAGMA user_version = 229;
";

// The last reason a paste of each prompt failed, so the daemon logs a reason once and the prompt
// keeps why it went back to the queue or became `uncertain`.
pub(super) const SCHEMA_230: &str = "CREATE TABLE IF NOT EXISTS outbox_failures (
  outbox INTEGER PRIMARY KEY,
  why    TEXT NOT NULL,
  at     TEXT NOT NULL
);
PRAGMA user_version = 230;
";

// The desk's `comment` rows read a week of pull request comments by time, not the whole inbox.
pub(super) const SCHEMA_231: &str = "CREATE INDEX IF NOT EXISTS inbox_pull_comments ON inbox (time)
  WHERE type IN ('github.pull_request.comment', 'github.pull_request_review_comment',
    'github.pull_request_review.submitted');
PRAGMA user_version = 231;
";

// Each red head the daemon reads the pull request's head for before it tells the owner: the red
// check's inbox entry `seq` at `head_sha` of `resource`, read from `after`, in Unix seconds.
pub(super) const SCHEMA_232: &str = "CREATE TABLE IF NOT EXISTS head_reads (
  resource TEXT NOT NULL,
  head_sha TEXT NOT NULL,
  seq      INTEGER NOT NULL,
  after    INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (resource, head_sha)
);
PRAGMA user_version = 232;
";

// Each answer a person sent with a hold: the daemon applies it at `due`, unless it is withdrawn
// first. `outcome` stays null while it waits, so each revision of an ask holds at most one waiting
// answer. A withdraw that came before its answer is a `withdrawn` row with an empty `answer`.
pub(super) const SCHEMA_233: &str = concat!(
    "CREATE TABLE IF NOT EXISTS pending_answers (
  call     TEXT PRIMARY KEY,
  ask      INTEGER NOT NULL,
  revision INTEGER NOT NULL,
  answer   TEXT NOT NULL,
  by       TEXT NOT NULL,
  run      INTEGER NOT NULL DEFAULT 0,
  due      TEXT NOT NULL,
  created  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  ended    TEXT,
  outcome  TEXT CHECK (outcome IN ('applied', 'withdrawn', 'refused')),
  why      TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS pending_answers_waiting ON pending_answers (ask, revision)
  WHERE outcome IS NULL;
CREATE INDEX IF NOT EXISTS pending_answers_due ON pending_answers (due) WHERE outcome IS NULL;
",
    bumps!("pending_answers"),
    "PRAGMA user_version = 233;
"
);

// Who answered or dismissed each delivery's ask, as the deliver command is told it. A side table,
// unlike ADD COLUMN, runs again on a file the upgrade tests set back to an older version.
pub(super) const SCHEMA_234: &str = "CREATE TABLE IF NOT EXISTS delivery_answerers (
  delivery INTEGER PRIMARY KEY,
  by       TEXT NOT NULL
);
PRAGMA user_version = 234;
";

// Each outside ask a session asked as an MCP task: `owner` is the session that may poll it, and a
// cancelled one is followed no more. A delivery a poll collected gets a `delivery_collections` row.
pub(super) const SCHEMA_235: &str = "CREATE TABLE IF NOT EXISTS ask_tasks (
  id        TEXT PRIMARY KEY,
  ask       INTEGER NOT NULL,
  owner     TEXT NOT NULL,
  created   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  cancelled TEXT
);
CREATE INDEX IF NOT EXISTS ask_tasks_followed ON ask_tasks (ask) WHERE cancelled IS NULL;
CREATE INDEX IF NOT EXISTS deliveries_of_ask ON deliveries (ask, revision);
CREATE TABLE IF NOT EXISTS delivery_collections (
  delivery  INTEGER PRIMARY KEY,
  task      TEXT NOT NULL,
  collected TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 235;
";

// The index `GET /api/search` reads: `search`'s columns, with a prefix index on terms of 1 to 3
// characters, so a word still being typed matches in one read instead of a merge of every term
// it starts. FTS5 cannot add one to `search`, and dropping it would shut out the releases before.
pub(super) const SCHEMA_236: &str = "CREATE VIRTUAL TABLE IF NOT EXISTS typeahead USING fts5 (
  title, request, tldr, results, tokenize = 'porter unicode61', prefix = '1 2 3');
INSERT INTO typeahead (rowid, title, request, tldr, results) SELECT * FROM task_text
  WHERE task NOT IN (SELECT rowid FROM typeahead);
CREATE TRIGGER IF NOT EXISTS typeahead_task_created AFTER INSERT ON tasks BEGIN
  INSERT INTO typeahead (rowid, title, request, tldr, results)
    SELECT * FROM task_text WHERE task = NEW.id;
END;
CREATE TRIGGER IF NOT EXISTS typeahead_tldr_changed AFTER UPDATE OF tldr ON tasks BEGIN
  DELETE FROM typeahead WHERE rowid = NEW.id;
  INSERT INTO typeahead (rowid, title, request, tldr, results)
    SELECT * FROM task_text WHERE task = NEW.id;
END;
CREATE TRIGGER IF NOT EXISTS typeahead_result_stored AFTER INSERT ON results BEGIN
  DELETE FROM typeahead WHERE rowid = NEW.task;
  INSERT INTO typeahead (rowid, title, request, tldr, results)
    SELECT * FROM task_text WHERE task = NEW.task;
END;
PRAGMA user_version = 236;
";

// The line each person's Since I looked counts from: the end of their visit before this one, and
// their last look with a person behind it. A side table, as 234 is, so the upgrade tests can run it
// again.
pub(super) const SCHEMA_237: &str = "CREATE TABLE IF NOT EXISTS visit_lines (
  person TEXT PRIMARY KEY,
  line   TEXT,
  looked TEXT NOT NULL
);
PRAGMA user_version = 237;
";

// When each checks gate timed out, so its read of the pull request's head counts only after it,
// and the pull requests whose timeout woke a task for a moved head since a person was last asked.
pub(super) const SCHEMA_238: &str = "CREATE TABLE IF NOT EXISTS gate_timeouts (
  wait INTEGER PRIMARY KEY,
  seq  INTEGER NOT NULL,
  at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE TABLE IF NOT EXISTS moved_wakes (
  task     INTEGER NOT NULL,
  resource TEXT NOT NULL,
  PRIMARY KEY (task, resource)
);
CREATE TRIGGER IF NOT EXISTS an_ended_task_clears_its_timeouts AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('done', 'failed', 'dropped') AND OLD.state IS NOT NEW.state BEGIN
  DELETE FROM moved_wakes WHERE task = NEW.id;
  DELETE FROM gate_timeouts WHERE wait IN (SELECT id FROM waits WHERE task = NEW.id);
END;
CREATE TRIGGER IF NOT EXISTS a_spent_gate_clears_its_timeout AFTER UPDATE OF fired, withdrawn
  ON waits WHEN NEW.fired IS NOT NULL
  OR (NEW.withdrawn IS NOT NULL AND NEW.withdrawn_reason IS NOT 'asked') BEGIN
  DELETE FROM gate_timeouts WHERE wait = NEW.id;
END;
PRAGMA user_version = 238;
";

// The results that name a commit, so an event at a pull request's head finds the task that pushed it.
pub(super) const SCHEMA_239: &str =
    "CREATE INDEX IF NOT EXISTS results_by_commit ON results (commit_sha)
  WHERE commit_sha IS NOT NULL;
PRAGMA user_version = 239;
";

// What each screenshot or recording was made at: its viewport, its colour scheme, and the item it
// replaces, a before beside its after. A side table, since `evidence` refuses every update, and so
// the upgrade tests can run it again. Each row is written with its item, which bumps the revision.
pub(super) const SCHEMA_240: &str = "CREATE TABLE IF NOT EXISTS evidence_shots (
  evidence INTEGER PRIMARY KEY,
  width    INTEGER CHECK (width BETWEEN 1 AND 10000),
  height   INTEGER CHECK (height BETWEEN 1 AND 10000),
  scheme   TEXT CHECK (scheme IN ('light', 'dark')),
  replaces INTEGER,
  CHECK ((width IS NULL) = (height IS NULL))
);
CREATE TRIGGER IF NOT EXISTS evidence_shots_are_never_changed BEFORE UPDATE ON evidence_shots
  BEGIN SELECT RAISE(ABORT, 'evidence is never changed'); END;
PRAGMA user_version = 240;
";

// How long each checks gate's checks have been undecided: at which head, since when, or since the
// gate was stored when null, whether green stopped the clock, and the undecided time spent before.
pub(super) const SCHEMA_241: &str = "CREATE TABLE IF NOT EXISTS gate_clocks (
  wait    INTEGER PRIMARY KEY,
  head    TEXT,
  since   TEXT,
  decided INTEGER NOT NULL DEFAULT 0,
  spent_s INTEGER NOT NULL DEFAULT 0
);
CREATE TRIGGER IF NOT EXISTS an_ended_task_clears_its_clocks AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('done', 'failed', 'dropped') AND OLD.state IS NOT NEW.state BEGIN
  DELETE FROM gate_clocks WHERE wait IN (SELECT id FROM waits WHERE task = NEW.id);
END;
CREATE TRIGGER IF NOT EXISTS a_spent_gate_clears_its_clock AFTER UPDATE OF fired, withdrawn
  ON waits WHEN NEW.fired IS NOT NULL
  OR (NEW.withdrawn IS NOT NULL AND NEW.withdrawn_reason IS NOT 'asked') BEGIN
  DELETE FROM gate_clocks WHERE wait = NEW.id;
END;
PRAGMA user_version = 241;
";

/// A person's say to a done task whose pull request no event named yet, kept until `until`.
pub(super) const SCHEMA_242: &str = "CREATE TABLE IF NOT EXISTS late_says (
  id       INTEGER PRIMARY KEY,
  task     INTEGER NOT NULL,
  text     TEXT NOT NULL,
  until    TEXT NOT NULL,
  ended    TEXT,
  ended_as TEXT CHECK (ended_as IN ('sent', 'refused')),
  reply    TEXT,
  CHECK ((ended IS NULL) = (ended_as IS NULL))
);
CREATE INDEX IF NOT EXISTS late_says_open ON late_says (id) WHERE ended IS NULL;
PRAGMA user_version = 242;
";

// The systemd scope of each run that may still hold processes: written at the run's first sample,
// and deleted once the run ended and its scope is gone, so an ended task's leftovers can be ended.
// `owner` names the boot and the daemon's home, and `inode` the scope's cgroup folder, so a daemon
// on a copied state file, or after a reboot, never signals a scope it did not record.
pub(super) const SCHEMA_243: &str = "CREATE TABLE IF NOT EXISTS run_scopes (
  run   INTEGER PRIMARY KEY,
  scope TEXT NOT NULL,
  owner TEXT NOT NULL,
  inode INTEGER NOT NULL
);
PRAGMA user_version = 243;
";

// The review guides, one per pull request head, and a person's quiz picks, which stay on this
// machine. A guide's run reads `input` and clears it when it ends.
pub(super) const SCHEMA_244: &str = "CREATE TABLE IF NOT EXISTS guides (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  repo        TEXT NOT NULL,
  pr          INTEGER NOT NULL,
  head        TEXT NOT NULL,
  task        INTEGER,
  source      TEXT NOT NULL CHECK (source IN ('run', 'description')),
  state       TEXT NOT NULL CHECK (state IN ('queued', 'running', 'ready', 'failed', 'stopped')),
  reason      TEXT,
  input       TEXT,
  guide       TEXT,
  model       TEXT,
  pid         INTEGER,
  pid_started INTEGER,
  asked       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  started     TEXT,
  ended       TEXT,
  UNIQUE (repo, pr, head)
);
CREATE INDEX IF NOT EXISTS guides_waiting ON guides (id) WHERE state IN ('queued', 'running');
CREATE TABLE IF NOT EXISTS guide_answers (
  guide    INTEGER NOT NULL,
  question TEXT NOT NULL,
  option   INTEGER NOT NULL,
  right    INTEGER NOT NULL,
  answered TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  PRIMARY KEY (guide, question)
);
PRAGMA user_version = 244;
";

// What the dialog that holds a run's prompts back shows: its question, its lines, when they last
// changed, and the answer Priory gave the offer to resume from a summary. Its row goes with the
// run's `run_dialogs` row.
pub(super) const SCHEMA_245: &str = concat!(
    "CREATE TABLE IF NOT EXISTS run_dialog_screens (
  run      INTEGER PRIMARY KEY,
  question TEXT NOT NULL,
  shown    TEXT NOT NULL,
  moved    TEXT NOT NULL,
  answered TEXT CHECK (answered IN ('summary', 'full'))
);
CREATE TRIGGER IF NOT EXISTS a_gone_dialog_takes_its_screen AFTER DELETE ON run_dialogs BEGIN
  DELETE FROM run_dialog_screens WHERE run = OLD.run;
END;
",
    bumps!("run_dialog_screens"),
    "PRAGMA user_version = 245;
"
);

// The plan documents an asker attached to an ask of the `ask` tool or `priory ask`: the folder
// each lies beneath, each path, what the ask shows of it and each one's hash.
pub(super) const SCHEMA_246: &str = "CREATE TABLE IF NOT EXISTS ask_attachments (
  ask      INTEGER PRIMARY KEY,
  folder   TEXT NOT NULL,
  paths    TEXT NOT NULL,
  files    TEXT NOT NULL,
  contents TEXT NOT NULL
);
PRAGMA user_version = 246;
";

// A person's review comments on a pull request, inside Priory: each draft on a range of lines of a
// file at a head, or on a point of a screenshot, and each review that sends some of them. They are
// keyed by repository, pull request and head, with the task an optional link, so a teammate's pull
// request can take them later. A review with an answer holds it in `pending_answers` under its call.
pub(super) const SCHEMA_247: &str = concat!(
    "CREATE TABLE IF NOT EXISTS review_drafts (
  id       INTEGER PRIMARY KEY,
  call     TEXT,
  repo     TEXT NOT NULL,
  pull     INTEGER NOT NULL,
  head     TEXT NOT NULL,
  task     INTEGER,
  by       TEXT NOT NULL,
  kind     TEXT NOT NULL CHECK (kind IN ('line', 'shot')),
  path     TEXT,
  side     TEXT CHECK (side IN ('LEFT', 'RIGHT')),
  first    INTEGER,
  last     INTEGER,
  quote    TEXT,
  evidence INTEGER,
  x        REAL CHECK (x BETWEEN 0 AND 1),
  y        REAL CHECK (y BETWEEN 0 AND 1),
  body     TEXT NOT NULL,
  review   TEXT,
  at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  CHECK ((kind = 'line') = (path IS NOT NULL AND side IS NOT NULL AND first IS NOT NULL
    AND last IS NOT NULL AND quote IS NOT NULL)),
  CHECK ((kind = 'shot') = (evidence IS NOT NULL AND x IS NOT NULL AND y IS NOT NULL))
);
CREATE INDEX IF NOT EXISTS review_drafts_of_pull ON review_drafts (repo, pull, by);
CREATE INDEX IF NOT EXISTS review_drafts_of_review ON review_drafts (review) WHERE review IS NOT NULL;
CREATE TABLE IF NOT EXISTS reviews (
  call       TEXT PRIMARY KEY,
  repo       TEXT NOT NULL,
  pull       INTEGER NOT NULL,
  head       TEXT NOT NULL,
  task       INTEGER,
  by         TEXT NOT NULL,
  summary    TEXT NOT NULL DEFAULT '',
  ask        INTEGER,
  due        TEXT NOT NULL,
  created    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  outcome    TEXT CHECK (outcome IN ('applied', 'withdrawn', 'refused')),
  ended      TEXT,
  why        TEXT,
  prompt     INTEGER,
  unheard    TEXT,
  github     TEXT NOT NULL DEFAULT 'none'
    CHECK (github IN ('none', 'due', 'posting', 'unsure', 'posted', 'failed')),
  login      TEXT,
  flat       INTEGER NOT NULL DEFAULT 0,
  tries      INTEGER NOT NULL DEFAULT 0,
  first_try  TEXT,
  next_try   TEXT,
  url        TEXT,
  github_why TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS reviews_held ON reviews (repo, pull, by) WHERE outcome IS NULL;
CREATE INDEX IF NOT EXISTS reviews_due ON reviews (due) WHERE outcome IS NULL;
CREATE INDEX IF NOT EXISTS reviews_posts ON reviews (next_try)
  WHERE github IN ('due', 'posting', 'unsure');
CREATE INDEX IF NOT EXISTS reviews_of_pull ON reviews (repo, pull, by, created);
",
    bumps!("review_drafts", "reviews"),
    "PRAGMA user_version = 247;
"
);

// The says each runner last published for a key's task, at the generation its held named, read
// from the log, and the ones this runner sent for its own, so the runner that takes the task over
// keeps them. `say_origins` names a say that came from another runner as `<runner>:<prompt>` where
// it was first kept. `say_speakers` says who spoke a kept prompt: a person when `task` is null,
// else the task whose agent sent it, or 0 for a task of another runner. Tables of their own for the
// same reason as `cloud_heads`. The index lets each tick read a task's held prompts without a scan.
pub(super) const SCHEMA_248: &str = "CREATE TABLE IF NOT EXISTS claim_says (
  key        TEXT PRIMARY KEY,
  runner     TEXT,
  says       TEXT,
  generation INTEGER,
  published  TEXT
);
CREATE TABLE IF NOT EXISTS say_origins (
  outbox INTEGER PRIMARY KEY,
  origin TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS say_speakers (
  outbox INTEGER PRIMARY KEY,
  task   INTEGER
);
CREATE INDEX IF NOT EXISTS outbox_held ON outbox (task) WHERE state = 'held';
PRAGMA user_version = 248;
";

// The head's key and title of another runner's jam, which this machine's tasks table lacks. A side
// table, unlike ADD COLUMN, runs again on a file the upgrade tests set back.
pub(super) const SCHEMA_249: &str = "CREATE TABLE IF NOT EXISTS jam_heads (
  jam   INTEGER PRIMARY KEY,
  key   TEXT,
  title TEXT
);
PRAGMA user_version = 249;
";

/// The commit of each branch of a task's stack, read from its worktree when a result arrives, or
/// null when the read failed.
pub(super) const SCHEMA_250: &str = "CREATE TABLE IF NOT EXISTS result_heads (
  run        INTEGER NOT NULL,
  branch     TEXT NOT NULL,
  commit_sha TEXT,
  PRIMARY KEY (run, branch)
);
PRAGMA user_version = 250;
";

// The pictures and videos an ask shows: each one its question, text or plan names beneath
// `.priory/`, with what Priory measured of it or why it shows none, and the bytes stored once
// per content. A row whose bytes the sweep dropped keeps its hash, with the reason "no longer kept".
pub(super) const SCHEMA_251: &str = concat!(
    "CREATE TABLE IF NOT EXISTS ask_pictures (
  ask         INTEGER NOT NULL,
  n           INTEGER NOT NULL,
  folder      TEXT,
  path        TEXT NOT NULL,
  alt         TEXT NOT NULL,
  sha256      TEXT,
  kind        TEXT CHECK (kind IN ('image', 'video')),
  media       TEXT,
  bytes       INTEGER,
  width       INTEGER,
  height      INTEGER,
  duration_ms INTEGER,
  reason      TEXT,
  PRIMARY KEY (ask, n),
  CHECK (sha256 IS NOT NULL OR reason IS NOT NULL)
);
CREATE TABLE IF NOT EXISTS picture_bytes (
  sha256 TEXT PRIMARY KEY,
  bytes  BLOB NOT NULL
);
",
    bumps!("ask_pictures"),
    "PRAGMA user_version = 251;
"
);

// What each task's agent is doing, in one sentence, from its newest source, and the sentence its
// runner last posted on the log apart from a task post, with when.
pub(super) const SCHEMA_252: &str = concat!(
    "CREATE TABLE IF NOT EXISTS doings (
  task   INTEGER PRIMARY KEY,
  source TEXT NOT NULL CHECK (source IN ('tool', 'message', 'progress')),
  text   TEXT NOT NULL,
  time   TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS doing_posts (
  task   INTEGER PRIMARY KEY,
  said   TEXT NOT NULL,
  posted TEXT NOT NULL
);
",
    bumps!("doings"),
    "PRAGMA user_version = 252;
"
);
