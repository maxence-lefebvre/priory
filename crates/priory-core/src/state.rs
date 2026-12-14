use crate::room::{self, Share};
use crate::route::{self, Decision};
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::explain;
use priory_factory::factory::{Decider, Effect, Factory, Fair, Loaded, Session, Workflow};
use priory_factory::lanes::{Lanes, Subject};
use priory_intake::intake::{CHECKED, CLOSED_FEEDBACK_DAYS, ISSUE_CLOSED, PR_CLOSED as CLOSED};
use priory_runtime::room::Room;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::BTreeMap;
use std::io::Write;
use std::time::Duration;

pub(crate) const VERSION: i64 = 189;

const SCHEMA: &str = "
CREATE TABLE tasks (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  key      TEXT NOT NULL,
  workflow TEXT NOT NULL,
  step     TEXT NOT NULL,
  state    TEXT NOT NULL,
  band     TEXT,
  lane     TEXT,
  trigger  TEXT NOT NULL,
  source   TEXT NOT NULL
);
CREATE UNIQUE INDEX one_active_task_per_key ON tasks (key)
  WHERE state NOT IN ('done', 'failed', 'dropped');
CREATE TABLE inbox (
  seq     INTEGER PRIMARY KEY AUTOINCREMENT,
  id      TEXT NOT NULL UNIQUE,
  type    TEXT NOT NULL,
  subject TEXT,
  time    TEXT NOT NULL,
  data    TEXT NOT NULL,
  links   TEXT NOT NULL,
  task    INTEGER REFERENCES tasks (id),
  outcome TEXT NOT NULL
);
PRAGMA user_version = 1;
";

const SCHEMA_2: &str = "
CREATE TABLE runs (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  task     INTEGER NOT NULL REFERENCES tasks (id),
  step     TEXT NOT NULL,
  tmux     TEXT NOT NULL,
  session  TEXT NOT NULL,
  idle     INTEGER NOT NULL DEFAULT 0,
  ready    INTEGER NOT NULL DEFAULT 0,
  started  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  ended    TEXT,
  ended_as TEXT
);
CREATE UNIQUE INDEX one_live_run_per_task ON runs (task) WHERE ended IS NULL;
CREATE TABLE outbox (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  task      INTEGER NOT NULL REFERENCES tasks (id),
  run       INTEGER REFERENCES runs (id),
  text      TEXT NOT NULL,
  state     TEXT NOT NULL DEFAULT 'queued',
  created   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  attempted TEXT,
  confirmed TEXT
);
ALTER TABLE tasks ADD COLUMN branch TEXT;
ALTER TABLE tasks ADD COLUMN worktree TEXT;
ALTER TABLE tasks ADD COLUMN reason TEXT;
ALTER TABLE inbox ADD COLUMN outbox INTEGER REFERENCES outbox (id);
PRAGMA user_version = 2;
";

const SCHEMA_3: &str = "
CREATE TABLE results (
  run        INTEGER PRIMARY KEY REFERENCES runs (id),
  task       INTEGER NOT NULL REFERENCES tasks (id),
  step       TEXT NOT NULL,
  outcome    TEXT NOT NULL,
  summary    TEXT NOT NULL,
  evidence   TEXT,
  commit_sha TEXT,
  created    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE TRIGGER results_are_immutable BEFORE UPDATE ON results
  BEGIN SELECT RAISE(ABORT, 'results are immutable'); END;
CREATE TRIGGER results_stay BEFORE DELETE ON results
  BEGIN SELECT RAISE(ABORT, 'results are immutable'); END;
CREATE TABLE asks (
  id             INTEGER PRIMARY KEY AUTOINCREMENT,
  task           INTEGER NOT NULL REFERENCES tasks (id),
  run            INTEGER REFERENCES runs (id),
  step           TEXT NOT NULL,
  kind           TEXT NOT NULL CHECK (kind IN ('step', 'agent')),
  revision       INTEGER NOT NULL DEFAULT 1,
  question       TEXT NOT NULL,
  options        TEXT NOT NULL,
  recommendation TEXT,
  tradeoff       TEXT,
  answer         TEXT,
  answered       TEXT,
  created        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 3;
";

const SCHEMA_4: &str = "
CREATE TABLE owns (
  task     INTEGER NOT NULL REFERENCES tasks (id),
  resource TEXT NOT NULL,
  PRIMARY KEY (task, resource)
);
CREATE INDEX owns_by_resource ON owns (resource);
INSERT INTO owns (task, resource) SELECT id, key FROM tasks;
CREATE TABLE waits (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  task     INTEGER NOT NULL REFERENCES tasks (id),
  run      INTEGER NOT NULL REFERENCES runs (id),
  kind     TEXT NOT NULL CHECK (kind IN ('pull_request', 'checks', 'review', 'time', 'task')),
  resource TEXT,
  until    TEXT,
  target   INTEGER REFERENCES tasks (id),
  head_sha TEXT,
  created  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  fired    TEXT,
  inbox    INTEGER REFERENCES inbox (seq)
);
PRAGMA user_version = 4;
";

const SCHEMA_5: &str = "
ALTER TABLE runs ADD COLUMN agent TEXT;
PRAGMA user_version = 5;
";

const SCHEMA_6: &str = "
ALTER TABLE waits ADD COLUMN daemon INTEGER NOT NULL DEFAULT 0;
ALTER TABLE results ADD COLUMN inbox INTEGER REFERENCES inbox (seq);
PRAGMA user_version = 6;
";

const SCHEMA_7: &str = "
ALTER TABLE runs ADD COLUMN turn TEXT;
ALTER TABLE runs ADD COLUMN prompted TEXT;
ALTER TABLE tasks ADD COLUMN changed TEXT;
UPDATE tasks SET changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now');
CREATE TRIGGER task_changed AFTER UPDATE OF state ON tasks WHEN NEW.state IS NOT OLD.state
  BEGIN UPDATE tasks SET changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = NEW.id; END;
PRAGMA user_version = 7;
";

const SCHEMA_8: &str = "
CREATE TABLE approvals (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  task       INTEGER NOT NULL REFERENCES tasks (id),
  step       TEXT NOT NULL,
  ask        INTEGER NOT NULL REFERENCES asks (id),
  revision   INTEGER NOT NULL,
  commit_sha TEXT,
  created    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE TABLE actions (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  task         INTEGER NOT NULL REFERENCES tasks (id),
  step         TEXT NOT NULL,
  action       TEXT NOT NULL,
  status       TEXT NOT NULL,
  pull_request TEXT,
  commit_sha   TEXT,
  error        TEXT,
  result       INTEGER REFERENCES results (run),
  inbox        INTEGER REFERENCES inbox (seq),
  created      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 8;
";

const SCHEMA_9: &str = "
CREATE TABLE shared_sessions (
  agent   TEXT PRIMARY KEY,
  session TEXT NOT NULL
);
CREATE UNIQUE INDEX one_live_run_per_session ON runs (session) WHERE ended IS NULL;
PRAGMA user_version = 9;
";

const SCHEMA_10: &str = "
ALTER TABLE tasks ADD COLUMN ending TEXT;
PRAGMA user_version = 10;
";

const SCHEMA_11: &str = "
CREATE TABLE trace (
  seq   INTEGER PRIMARY KEY AUTOINCREMENT,
  id    TEXT NOT NULL UNIQUE,
  type  TEXT NOT NULL,
  time  TEXT NOT NULL,
  event TEXT NOT NULL
);
ALTER TABLE tasks ADD COLUMN entered TEXT;
UPDATE tasks SET entered = changed;
ALTER TABLE tasks ADD COLUMN tokens TEXT;
ALTER TABLE tasks ADD COLUMN model TEXT;
ALTER TABLE runs ADD COLUMN transcript TEXT;
ALTER TABLE runs ADD COLUMN read INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 11;
";

const SCHEMA_12: &str = "
ALTER TABLE tasks ADD COLUMN position INTEGER;
CREATE TABLE bands (
  name TEXT PRIMARY KEY,
  rank INTEGER NOT NULL
);
PRAGMA user_version = 12;
";

const SCHEMA_13: &str = "
ALTER TABLE tasks ADD COLUMN team TEXT;
ALTER TABLE tasks ADD COLUMN project TEXT;
ALTER TABLE tasks ADD COLUMN lane_derived INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 13;
";

const SCHEMA_14: &str = "
ALTER TABLE runs ADD COLUMN thread TEXT;
PRAGMA user_version = 14;
";

const SCHEMA_15: &str = "
ALTER TABLE outbox ADD COLUMN nudge INTEGER NOT NULL DEFAULT 0;
ALTER TABLE runs ADD COLUMN nudgeable INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 15;
";

const SCHEMA_16: &str = "
ALTER TABLE tasks ADD COLUMN generation INTEGER NOT NULL DEFAULT 1;
ALTER TABLE asks ADD COLUMN withdrawn INTEGER;
ALTER TABLE waits ADD COLUMN withdrawn INTEGER;
PRAGMA user_version = 16;
";

const SCHEMA_17: &str = "
CREATE TABLE holds (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  task        INTEGER NOT NULL REFERENCES tasks (id),
  reason      TEXT NOT NULL,
  kind        TEXT NOT NULL CHECK (kind IN ('person', 'time', 'task', 'merge', 'blockers')),
  until       TEXT,
  target      INTEGER REFERENCES tasks (id),
  resource    TEXT,
  if_closed   TEXT CHECK (if_closed IN ('release', 'drop', 'ask')),
  resume      TEXT NOT NULL CHECK (resume IN ('queued', 'ready')),
  ask         INTEGER REFERENCES asks (id),
  created     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  released    TEXT,
  released_as TEXT
);
CREATE UNIQUE INDEX one_open_hold_per_task ON holds (task) WHERE released IS NULL;
PRAGMA user_version = 17;
";

const SCHEMA_18: &str = "
CREATE TABLE grants (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  bytes   INTEGER NOT NULL,
  pid     INTEGER NOT NULL,
  started INTEGER NOT NULL,
  task    INTEGER REFERENCES tasks (id),
  command TEXT NOT NULL,
  state   TEXT NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting', 'held')),
  created TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  granted TEXT
);
PRAGMA user_version = 18;
";

const SCHEMA_19: &str = "
CREATE TABLE stalls (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  resource TEXT NOT NULL,
  missing  TEXT NOT NULL,
  task     INTEGER NOT NULL REFERENCES tasks (id),
  since    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  scripts  TEXT,
  swept    TEXT,
  sweeper  INTEGER REFERENCES tasks (id),
  ended    TEXT
);
CREATE UNIQUE INDEX one_open_stall ON stalls ((ended IS NULL)) WHERE ended IS NULL;
CREATE TABLE sweeps (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  stall   INTEGER NOT NULL REFERENCES stalls (id),
  script  TEXT NOT NULL,
  started TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  ended   TEXT,
  status  TEXT,
  output  TEXT,
  pid     INTEGER,
  pid_started INTEGER
);
PRAGMA user_version = 19;
";

const SCHEMA_20: &str = "
CREATE TABLE waits_20 (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  task      INTEGER NOT NULL REFERENCES tasks (id),
  run       INTEGER NOT NULL REFERENCES runs (id),
  kind      TEXT NOT NULL CHECK (kind IN ('pull_request', 'checks', 'review', 'time', 'task',
              'linear_comment', 'linear_state', 'slack_reply')),
  resource  TEXT,
  until     TEXT,
  target    INTEGER REFERENCES tasks (id),
  head_sha  TEXT,
  created   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  fired     TEXT,
  inbox     INTEGER REFERENCES inbox (seq),
  daemon    INTEGER NOT NULL DEFAULT 0,
  withdrawn INTEGER,
  state     TEXT,
  since     TEXT
);
INSERT INTO waits_20 (id, task, run, kind, resource, until, target, head_sha, created, fired, inbox,
  daemon, withdrawn)
  SELECT id, task, run, kind, resource, until, target, head_sha, created, fired, inbox, daemon,
  withdrawn FROM waits;
DROP TABLE waits;
ALTER TABLE waits_20 RENAME TO waits;
PRAGMA user_version = 20;
";

const SCHEMA_21: &str = "
ALTER TABLE tasks ADD COLUMN retired TEXT;
CREATE TABLE waits_21 (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  task      INTEGER NOT NULL REFERENCES tasks (id),
  run       INTEGER NOT NULL REFERENCES runs (id),
  kind      TEXT NOT NULL CHECK (kind IN ('pull_request', 'checks', 'review', 'time', 'task',
              'linear_comment', 'linear_state', 'slack_reply', 'disk')),
  resource  TEXT,
  until     TEXT,
  target    INTEGER REFERENCES tasks (id),
  head_sha  TEXT,
  created   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  fired     TEXT,
  inbox     INTEGER REFERENCES inbox (seq),
  daemon    INTEGER NOT NULL DEFAULT 0,
  withdrawn INTEGER,
  state     TEXT,
  since     TEXT,
  bytes     INTEGER
);
INSERT INTO waits_21 (id, task, run, kind, resource, until, target, head_sha, created, fired, inbox,
  daemon, withdrawn, state, since)
  SELECT id, task, run, kind, resource, until, target, head_sha, created, fired, inbox, daemon,
  withdrawn, state, since FROM waits;
DROP TABLE waits;
ALTER TABLE waits_21 RENAME TO waits;
PRAGMA user_version = 21;
";

const SCHEMA_22: &str = "
ALTER TABLE runs ADD COLUMN signaled TEXT;
CREATE TABLE handlers (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  run         INTEGER NOT NULL REFERENCES runs (id),
  called      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  screen      TEXT NOT NULL,
  pid         INTEGER,
  pid_started INTEGER,
  answered    TEXT,
  action      TEXT CHECK (action IN ('nudge', 'restart', 'leave')),
  text        TEXT
);
PRAGMA user_version = 22;
";

// A run carried into the next step now takes over its predecessor's unconfirmed prompt.
const SCHEMA_23: &str = "
UPDATE outbox SET run = (
  SELECT heir.id FROM runs AS heir JOIN runs AS typed ON typed.id = outbox.run
  WHERE heir.task = typed.task AND heir.ended IS NULL AND heir.tmux = typed.tmux
  AND heir.session = typed.session AND NOT EXISTS (
    SELECT 1 FROM runs AS mid WHERE mid.task = typed.task
    AND mid.id > typed.id AND mid.id < heir.id AND mid.ended_as IS NOT 'moved'))
WHERE state IN ('attempted', 'uncertain')
AND (SELECT ended_as FROM runs WHERE id = outbox.run) = 'moved'
AND EXISTS (
  SELECT 1 FROM runs AS heir JOIN runs AS typed ON typed.id = outbox.run
  WHERE heir.task = typed.task AND heir.ended IS NULL AND heir.tmux = typed.tmux
  AND heir.session = typed.session AND NOT EXISTS (
    SELECT 1 FROM runs AS mid WHERE mid.task = typed.task
    AND mid.id > typed.id AND mid.id < heir.id AND mid.ended_as IS NOT 'moved'));
PRAGMA user_version = 23;
";

const SCHEMA_24: &str = "
ALTER TABLE tasks ADD COLUMN repo TEXT;
UPDATE tasks SET repo = (SELECT json_extract(inbox.data, '$.repo') FROM inbox
  WHERE inbox.id = tasks.source AND inbox.type = 'priory.task.requested.cli')
  WHERE trigger = 'cli';
PRAGMA user_version = 24;
";

// A task queued on schema 10 had no `changed`, so migration 11 left its `entered` NULL.
const SCHEMA_25: &str = "
UPDATE tasks SET entered = coalesce(changed, strftime('%Y-%m-%dT%H:%M:%SZ', 'now')) WHERE entered IS NULL;
PRAGMA user_version = 25;
";

// A `/compact` the compact tool queued, which the next compaction confirms.
const SCHEMA_26: &str = "
ALTER TABLE outbox ADD COLUMN compact INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 26;
";

// How far each OTLP endpoint has received the trace, by the last `trace.seq` it accepted.
const SCHEMA_27: &str = "
CREATE TABLE IF NOT EXISTS exports (
  endpoint TEXT PRIMARY KEY,
  seq      INTEGER NOT NULL
);
PRAGMA user_version = 27;
";

// Search: the TL;DR, its keyword index, summarizer calls and embeddings.
const SCHEMA_28: &str = "
ALTER TABLE tasks ADD COLUMN tldr TEXT;
CREATE VIEW task_text AS SELECT tasks.id AS task,
  coalesce(json_extract(inbox.data, '$.title'), '') AS title,
  coalesce(json_extract(inbox.data, '$.text'), json_extract(inbox.data, '$.body'),
    json_extract(inbox.data, '$.description'), json_extract(inbox.data, '$.prompt'), '') AS request,
  coalesce(tasks.tldr, '') AS tldr,
  coalesce((SELECT group_concat(summary || ' ' || coalesce(evidence, ''), ' ') FROM results
    WHERE results.task = tasks.id), '') AS results
  FROM tasks LEFT JOIN inbox ON inbox.id = tasks.source;
CREATE VIRTUAL TABLE search USING fts5 (title, request, tldr, results, tokenize = 'porter unicode61');
INSERT INTO search (rowid, title, request, tldr, results) SELECT * FROM task_text;
CREATE TRIGGER search_task_created AFTER INSERT ON tasks BEGIN
  INSERT INTO search (rowid, title, request, tldr, results) SELECT * FROM task_text WHERE task = NEW.id;
END;
CREATE TRIGGER search_tldr_changed AFTER UPDATE OF tldr ON tasks BEGIN
  DELETE FROM search WHERE rowid = NEW.id;
  INSERT INTO search (rowid, title, request, tldr, results) SELECT * FROM task_text WHERE task = NEW.id;
END;
CREATE TRIGGER search_result_stored AFTER INSERT ON results BEGIN
  DELETE FROM search WHERE rowid = NEW.task;
  INSERT INTO search (rowid, title, request, tldr, results) SELECT * FROM task_text WHERE task = NEW.task;
END;
CREATE TABLE summaries (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  task        INTEGER NOT NULL REFERENCES tasks (id),
  called      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  pid         INTEGER,
  pid_started INTEGER,
  answered    TEXT,
  status      TEXT
);
INSERT INTO summaries (task, answered, status)
  SELECT id, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), 'created before search' FROM tasks;
CREATE TABLE embedder (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  name  TEXT NOT NULL,
  error TEXT
);
CREATE TABLE vectors (
  task     INTEGER PRIMARY KEY REFERENCES tasks (id),
  embedder TEXT NOT NULL,
  text     TEXT NOT NULL,
  vector   BLOB NOT NULL
);
PRAGMA user_version = 28;
";

// A task's grooming grade, set by the latest model step that ended red, yellow or green.
const SCHEMA_29: &str = "
ALTER TABLE results ADD COLUMN reason TEXT;
ALTER TABLE tasks ADD COLUMN grade TEXT;
ALTER TABLE tasks ADD COLUMN grade_reason TEXT;
PRAGMA user_version = 29;
";

const SCHEMA_30: &str = "
CREATE TABLE snoozes (
  kind        TEXT NOT NULL CHECK (kind IN ('ask', 'task', 'prompt')),
  item        INTEGER NOT NULL,
  task        INTEGER NOT NULL REFERENCES tasks (id),
  snoozed     TEXT NOT NULL,
  until       TEXT NOT NULL,
  back        TEXT,
  back_reason TEXT,
  PRIMARY KEY (kind, item)
);
CREATE TRIGGER snooze_ends_on_a_new_revision AFTER UPDATE OF revision ON asks
  WHEN NEW.revision IS NOT OLD.revision BEGIN
  UPDATE snoozes SET back = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), back_reason = 'new revision'
  WHERE kind = 'ask' AND item = NEW.id AND until > strftime('%Y-%m-%dT%H:%M:%SZ', 'now');
END;
CREATE TRIGGER snooze_ends_on_a_task_state_change AFTER UPDATE OF state ON tasks
  WHEN NEW.state IS NOT OLD.state BEGIN
  UPDATE snoozes SET back = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
    back_reason = CASE WHEN NEW.state IN ('blocked', 'failed') THEN 'new failure'
      ELSE 'task state changed' END
  WHERE task = NEW.id AND until > strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
    AND (kind != 'ask' OR back IS NULL AND item IN (SELECT id FROM asks WHERE task = NEW.id
      AND answer IS NULL AND withdrawn IS NULL));
END;
PRAGMA user_version = 30;
";

// When a person read a posted report; a read report leaves the desk.
const SCHEMA_31: &str = "
ALTER TABLE inbox ADD COLUMN read TEXT;
PRAGMA user_version = 31;
";

// A person's pause: while its one row exists, no queued task starts a run. A prompt that `say`
// queued keeps its run from sleeping, so it is never stranded behind an ask or a wait.
const SCHEMA_32: &str = "
CREATE TABLE pause (
  id     INTEGER PRIMARY KEY CHECK (id = 1),
  reason TEXT,
  since  TEXT NOT NULL
);
ALTER TABLE outbox ADD COLUMN wakes INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 32;
";

// An outside ask belongs to no task: the rebuild lets `task` and `step` be NULL. `open` runs it
// with foreign keys off, so the approvals and holds that name an ask keep pointing at `asks`. The
// legacy rename skips checking the snooze trigger on `tasks`, which names `asks` while it is gone.
const SCHEMA_33: &str = "
CREATE TABLE asks_33 (
  id             INTEGER PRIMARY KEY AUTOINCREMENT,
  task           INTEGER REFERENCES tasks (id),
  run            INTEGER REFERENCES runs (id),
  step           TEXT,
  kind           TEXT NOT NULL CHECK (kind IN ('step', 'agent', 'outside')),
  revision       INTEGER NOT NULL DEFAULT 1,
  question       TEXT NOT NULL,
  options        TEXT NOT NULL,
  recommendation TEXT,
  tradeoff       TEXT,
  answer         TEXT,
  answered       TEXT,
  created        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  withdrawn      INTEGER,
  name           TEXT UNIQUE,
  title          TEXT,
  text           TEXT,
  what_waits     TEXT,
  next_action    TEXT,
  command        TEXT,
  coordinator    TEXT,
  key            TEXT,
  run_id         TEXT,
  session        TEXT,
  CHECK ((kind = 'outside') = (task IS NULL))
);
INSERT INTO asks_33 (id, task, run, step, kind, revision, question, options, recommendation,
  tradeoff, answer, answered, created, withdrawn)
  SELECT id, task, run, step, kind, revision, question, options, recommendation, tradeoff, answer,
  answered, created, withdrawn FROM asks;
DROP TABLE asks;
PRAGMA legacy_alter_table = ON;
ALTER TABLE asks_33 RENAME TO asks;
PRAGMA legacy_alter_table = OFF;
CREATE TRIGGER snooze_ends_on_a_new_revision AFTER UPDATE OF revision ON asks
  WHEN NEW.revision IS NOT OLD.revision BEGIN
  UPDATE snoozes SET back = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), back_reason = 'new revision'
  WHERE kind = 'ask' AND item = NEW.id AND until > strftime('%Y-%m-%dT%H:%M:%SZ', 'now');
END;
PRAGMA user_version = 33;
";

const SCHEMA_34: &str = "
CREATE TABLE reports (
  task     INTEGER PRIMARY KEY REFERENCES tasks (id),
  revision INTEGER NOT NULL,
  report   TEXT NOT NULL,
  put      TEXT NOT NULL
);
PRAGMA user_version = 34;
";

/// Three triggers per table that bump the revision in the same transaction as each row change.
macro_rules! bumps {
    ($($table:literal),*) => {
        concat!($(
            "CREATE TRIGGER IF NOT EXISTS revision_", $table, "_insert AFTER INSERT ON ", $table,
            " BEGIN UPDATE revision SET value = value + 1; END;\n",
            "CREATE TRIGGER IF NOT EXISTS revision_", $table, "_update AFTER UPDATE ON ", $table,
            " BEGIN UPDATE revision SET value = value + 1; END;\n",
            "CREATE TRIGGER IF NOT EXISTS revision_", $table, "_delete AFTER DELETE ON ", $table,
            " BEGIN UPDATE revision SET value = value + 1; END;\n",
        )*)
    };
}

// The state's revision: every committed change to a table a listing reads bumps it, so a reader
// can wait for a change. A migration that rebuilds one of these tables recreates its triggers.
// It is idempotent, so a file set back to an older version, as the upgrade tests do, migrates again.
const SCHEMA_35: &str = concat!(
    "CREATE TABLE IF NOT EXISTS revision (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  value INTEGER NOT NULL
);
INSERT OR IGNORE INTO revision VALUES (1, 0);
",
    bumps!(
        "tasks", "asks", "runs", "waits", "holds", "inbox", "outbox", "results", "actions",
        "snoozes", "sweeps", "stalls", "grants", "pause", "bands", "reports"
    ),
    "PRAGMA user_version = 35;
"
);

const SCHEMA_36: &str = concat!(
    "CREATE TABLE IF NOT EXISTS deliveries (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  ask         INTEGER NOT NULL REFERENCES asks (id),
  revision    INTEGER NOT NULL,
  session     TEXT NOT NULL,
  answer      TEXT,
  state       TEXT NOT NULL DEFAULT 'queued'
                CHECK (state IN ('queued', 'running', 'delivered', 'failed')),
  tries       INTEGER NOT NULL DEFAULT 0,
  due         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  error       TEXT,
  attempted   TEXT,
  pid         INTEGER,
  pid_started INTEGER,
  created     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  ended       TEXT
);
",
    bumps!("deliveries"),
    "PRAGMA user_version = 36;
"
);

// A task's progress as its agent last published it: a JSON object, merged field by field.
const SCHEMA_37: &str = "
ALTER TABLE tasks ADD COLUMN progress TEXT;
PRAGMA user_version = 37;
";

// Each person's last visit to the desk, which its Since you looked counts from.
const SCHEMA_38: &str = concat!(
    "CREATE TABLE IF NOT EXISTS visits (
  person TEXT PRIMARY KEY,
  seen   TEXT NOT NULL
);
",
    bumps!("visits", "trace"),
    "PRAGMA user_version = 38;
"
);

// A `run` action is stored before its command starts, with its process group, and `ended` once it
// ends, so a restarted daemon finds the unended ones; it keeps the tail of the command's output.
const SCHEMA_39: &str = "ALTER TABLE actions ADD COLUMN stdout TEXT;
ALTER TABLE actions ADD COLUMN stderr TEXT;
ALTER TABLE actions ADD COLUMN pid INTEGER;
ALTER TABLE actions ADD COLUMN pid_started INTEGER;
ALTER TABLE actions ADD COLUMN ended TEXT;
PRAGMA user_version = 39;
";

// A hold takes several conditions, one row each, and an issue condition. Each row is met on its
// own; the hold's rows are released together once all of them are met.
const SCHEMA_40: &str = concat!(
    "CREATE TABLE holds_40 (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  task        INTEGER NOT NULL REFERENCES tasks (id),
  reason      TEXT NOT NULL,
  kind        TEXT NOT NULL CHECK (kind IN ('person', 'time', 'task', 'merge', 'blockers', 'issue')),
  until       TEXT,
  target      INTEGER REFERENCES tasks (id),
  resource    TEXT,
  if_closed   TEXT CHECK (if_closed IN ('release', 'drop', 'ask')),
  resume      TEXT NOT NULL CHECK (resume IN ('queued', 'ready')),
  ask         INTEGER REFERENCES asks (id),
  created     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  met         TEXT,
  met_as      TEXT,
  released    TEXT,
  released_as TEXT
);
INSERT INTO holds_40 (id, task, reason, kind, until, target, resource, if_closed, resume, ask,
  created, met, met_as, released, released_as)
  SELECT id, task, reason, kind, until, target, resource, if_closed, resume, ask, created,
  released, released_as, released, released_as FROM holds;
DROP TABLE holds;
ALTER TABLE holds_40 RENAME TO holds;
CREATE INDEX open_holds ON holds (task) WHERE released IS NULL;
",
    bumps!("holds"),
    "PRAGMA user_version = 40;
"
);

// An answer that runs its ask's command stores it as an `answer` action, with the ask, the revision
// it answered, the command it ran and the task's generation, before the command starts.
const SCHEMA_41: &str = "ALTER TABLE actions ADD COLUMN ask INTEGER REFERENCES asks (id);
ALTER TABLE actions ADD COLUMN revision INTEGER;
ALTER TABLE actions ADD COLUMN command TEXT;
ALTER TABLE actions ADD COLUMN generation INTEGER;
PRAGMA user_version = 41;
";

// A report pick's request, stored with the choice and deleted once it is published.
const SCHEMA_42: &str = "CREATE TABLE dispatches (
  pick TEXT PRIMARY KEY,
  request TEXT NOT NULL
);
PRAGMA user_version = 42;
";

// Every revision of an ask as it was asked and answered, and every answer the daemon refused.
// Triggers record each revision and its answer, so no writer of `asks` can skip one. An ask stored
// before keeps only its current revision, dated when the ask was first asked.
const SCHEMA_43: &str = concat!(
    "CREATE TABLE IF NOT EXISTS ask_revisions (
  ask            INTEGER NOT NULL REFERENCES asks (id),
  revision       INTEGER NOT NULL,
  question       TEXT NOT NULL,
  options        TEXT NOT NULL,
  recommendation TEXT,
  text           TEXT,
  created        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  answer         TEXT,
  answered       TEXT,
  PRIMARY KEY (ask, revision)
);
INSERT OR IGNORE INTO ask_revisions (ask, revision, question, options, recommendation, text, created,
  answer, answered)
  SELECT id, revision, question, options, recommendation, text, created, answer, answered FROM asks;
CREATE TRIGGER IF NOT EXISTS ask_revision_asked AFTER INSERT ON asks BEGIN
  INSERT INTO ask_revisions (ask, revision, question, options, recommendation, text)
  VALUES (NEW.id, NEW.revision, NEW.question, NEW.options, NEW.recommendation, NEW.text);
END;
CREATE TRIGGER IF NOT EXISTS ask_revision_revised AFTER UPDATE OF revision ON asks
  WHEN NEW.revision IS NOT OLD.revision BEGIN
  INSERT OR REPLACE INTO ask_revisions (ask, revision, question, options, recommendation, text)
  VALUES (NEW.id, NEW.revision, NEW.question, NEW.options, NEW.recommendation, NEW.text);
END;
CREATE TRIGGER IF NOT EXISTS ask_revision_answered AFTER UPDATE OF answer ON asks
  WHEN NEW.answer IS NOT NULL AND NEW.answer IS NOT OLD.answer BEGIN
  UPDATE ask_revisions SET answer = NEW.answer, answered = NEW.answered
  WHERE ask = NEW.id AND revision = NEW.revision;
END;
CREATE TABLE IF NOT EXISTS ask_refusals (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  ask      INTEGER NOT NULL REFERENCES asks (id),
  revision INTEGER NOT NULL,
  answer   TEXT NOT NULL,
  by       TEXT NOT NULL,
  why      TEXT NOT NULL,
  created  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
",
    bumps!("ask_refusals"),
    "PRAGMA user_version = 43;
"
);

// The human steps whose answer lets an irreversible step run, as the daemon last recorded them.
const SCHEMA_44: &str = concat!(
    "CREATE TABLE IF NOT EXISTS irreversible_asks (
  workflow TEXT NOT NULL,
  step     TEXT NOT NULL,
  PRIMARY KEY (workflow, step)
);
",
    bumps!("irreversible_asks"),
    "PRAGMA user_version = 44;
"
);

// Each intake source's last poll and, while it fails, its error and the report that tells it. A
// poll writes `polled` every minute, so only a new source or a changed error bumps the revision.
const SCHEMA_45: &str = "CREATE TABLE IF NOT EXISTS intake_sources (
  source        TEXT PRIMARY KEY,
  polled        TEXT NOT NULL,
  error         TEXT,
  failing_since TEXT,
  report        INTEGER
);
CREATE TRIGGER IF NOT EXISTS revision_intake_sources_insert AFTER INSERT ON intake_sources
  BEGIN UPDATE revision SET value = value + 1; END;
CREATE TRIGGER IF NOT EXISTS revision_intake_sources_error AFTER UPDATE OF error ON intake_sources
  WHEN NEW.error IS NOT OLD.error BEGIN UPDATE revision SET value = value + 1; END;
CREATE TRIGGER IF NOT EXISTS revision_intake_sources_delete AFTER DELETE ON intake_sources
  BEGIN UPDATE revision SET value = value + 1; END;
PRAGMA user_version = 45;
";

// Comments on a report's rows, by the row's id, each a thread or a reply in one.
const SCHEMA_46: &str = "CREATE TABLE IF NOT EXISTS row_comments (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  task     INTEGER NOT NULL REFERENCES tasks (id),
  row      TEXT NOT NULL,
  reply_to INTEGER REFERENCES row_comments (id),
  author   TEXT NOT NULL,
  text     TEXT NOT NULL,
  created  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  resolved INTEGER NOT NULL DEFAULT 0
);
PRAGMA user_version = 46;
";

// The resources a task subscribes to, beside its ownership in `owns`: polled and woken on until
// the resource closes, the task retires or unsubscribes. `owned` is what a task owns either way.
const SCHEMA_47: &str = concat!(
    "CREATE TABLE IF NOT EXISTS subscriptions (
  task     INTEGER NOT NULL REFERENCES tasks (id),
  resource TEXT NOT NULL,
  created  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  PRIMARY KEY (task, resource)
);
CREATE INDEX IF NOT EXISTS subscriptions_by_resource ON subscriptions (resource);
CREATE VIEW IF NOT EXISTS owned AS
  SELECT task, resource FROM owns UNION SELECT task, resource FROM subscriptions;
",
    bumps!("subscriptions"),
    "PRAGMA user_version = 47;
"
);

// The browsers that get Web Push notifications, and the notifications the daemon has yet to send.
// Triggers queue a new ask, an ask asked again, and a task that turns blocked or failed, only while
// a browser subscribes.
const SCHEMA_48: &str = "CREATE TABLE IF NOT EXISTS push_subscriptions (
  endpoint TEXT PRIMARY KEY,
  p256dh   TEXT NOT NULL,
  auth     TEXT NOT NULL,
  created  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE TABLE IF NOT EXISTS push_queue (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  kind    TEXT NOT NULL CHECK (kind IN ('ask', 'alarm')),
  item    INTEGER NOT NULL,
  revision INTEGER,
  state   TEXT,
  created TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE TRIGGER IF NOT EXISTS push_a_new_ask AFTER INSERT ON asks
  WHEN NEW.answer IS NULL AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, revision) VALUES ('ask', NEW.id, NEW.revision);
END;
CREATE TRIGGER IF NOT EXISTS push_an_ask_asked_again AFTER UPDATE OF revision ON asks
  WHEN NEW.revision IS NOT OLD.revision AND NEW.answer IS NULL AND NEW.withdrawn IS NULL
  AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, revision) VALUES ('ask', NEW.id, NEW.revision);
END;
CREATE TRIGGER IF NOT EXISTS push_an_alarm AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('blocked', 'failed') AND NEW.state IS NOT OLD.state
  AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, state) VALUES ('alarm', NEW.id, NEW.state);
END;
PRAGMA user_version = 48;
";

// When a task began and each time it ended, for the OTLP export's root span per task. `created`
// starts again when a revive or reopen starts the next generation. Its seconds match `runs.started`,
// so no run starts before its task. `task_ends` is a log, so its
// `seq` is a cursor the export keeps in `exports.ended`.
const SCHEMA_49: &str = "
ALTER TABLE tasks ADD COLUMN created TEXT;
UPDATE tasks SET created = coalesce((SELECT time FROM inbox WHERE inbox.id = tasks.source), entered, changed);
CREATE TABLE task_ends (
  seq        INTEGER PRIMARY KEY AUTOINCREMENT,
  task       INTEGER NOT NULL REFERENCES tasks (id),
  generation INTEGER NOT NULL,
  state      TEXT NOT NULL,
  created    TEXT NOT NULL,
  ended      TEXT NOT NULL,
  run        INTEGER NOT NULL
);
ALTER TABLE exports ADD COLUMN ended INTEGER NOT NULL DEFAULT 0;
CREATE TRIGGER task_created AFTER INSERT ON tasks BEGIN
  UPDATE tasks SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = NEW.id;
END;
CREATE TRIGGER task_ended AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('done', 'failed', 'dropped') AND OLD.state NOT IN ('done', 'failed', 'dropped') BEGIN
  INSERT INTO task_ends (task, generation, state, created, ended, run)
    VALUES (NEW.id, NEW.generation, NEW.state, coalesce(NEW.created, strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
      strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), (SELECT coalesce(max(id), 0) FROM runs WHERE task = NEW.id));
END;
CREATE TRIGGER task_restarted AFTER UPDATE OF state ON tasks
  WHEN OLD.state IN ('done', 'failed', 'dropped') AND NEW.state NOT IN ('done', 'failed', 'dropped') BEGIN
  UPDATE tasks SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = NEW.id;
END;
PRAGMA user_version = 49;
";

// A task's stack: every pull request it opened or claimed, each based on the one below, and the
// branches a result asks `open-pr` to open, bottom first.
const SCHEMA_50: &str = concat!(
    "CREATE TABLE IF NOT EXISTS pull_requests (
  task     INTEGER NOT NULL REFERENCES tasks (id),
  resource TEXT NOT NULL,
  branch   TEXT NOT NULL,
  base     TEXT NOT NULL,
  state    TEXT NOT NULL DEFAULT 'open',
  created  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  PRIMARY KEY (task, resource)
);
CREATE INDEX IF NOT EXISTS pull_requests_by_resource ON pull_requests (resource);
CREATE TABLE IF NOT EXISTS result_branches (
  run      INTEGER PRIMARY KEY REFERENCES results (run),
  branches TEXT NOT NULL
);
",
    bumps!("pull_requests"),
    "PRAGMA user_version = 50;
"
);

// The outbox id of the compact the daemon queued since the session's context last read below
// `compactAt`, or 0.
const SCHEMA_51: &str = "ALTER TABLE runs ADD COLUMN crossed INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 51;
";

// Every withdrawal of an ask's revision, such as a person's dismissal, with its time, for the
// attention report. A log, so an ask reopened later keeps it. Earlier withdrawals have none.
const SCHEMA_52: &str = "CREATE TABLE IF NOT EXISTS ask_withdrawals (
  ask       INTEGER NOT NULL REFERENCES asks (id),
  revision  INTEGER NOT NULL,
  withdrawn INTEGER NOT NULL,
  created   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE TRIGGER IF NOT EXISTS ask_withdrawn AFTER UPDATE OF withdrawn ON asks
  WHEN NEW.withdrawn IS NOT NULL AND NEW.withdrawn IS NOT OLD.withdrawn BEGIN
  INSERT INTO ask_withdrawals (ask, revision, withdrawn) VALUES (NEW.id, NEW.revision, NEW.withdrawn);
END;
PRAGMA user_version = 52;
";

// A task's intervention level and lead, the lead an ask is routed to, and who answered an ask. An
// ask routed to a lead pushes no notification.
const SCHEMA_53: &str = "ALTER TABLE tasks ADD COLUMN intervention TEXT;
ALTER TABLE tasks ADD COLUMN lead TEXT;
ALTER TABLE asks ADD COLUMN routed TEXT;
ALTER TABLE asks ADD COLUMN answered_by TEXT;
DROP TRIGGER IF EXISTS push_a_new_ask;
CREATE TRIGGER push_a_new_ask AFTER INSERT ON asks
  WHEN NEW.answer IS NULL AND NEW.routed IS NULL AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, revision) VALUES ('ask', NEW.id, NEW.revision);
END;
PRAGMA user_version = 53;
";

// How two tasks relate: `task` builds on, fixes, takes up or relates to `other`, as `by` recorded.
const SCHEMA_54: &str = concat!(
    "CREATE TABLE IF NOT EXISTS relations (
  task    INTEGER NOT NULL REFERENCES tasks (id),
  kind    TEXT NOT NULL CHECK (kind IN ('builds-on', 'fixes', 'takes-up', 'relates')),
  other   INTEGER NOT NULL REFERENCES tasks (id),
  by      TEXT NOT NULL,
  created TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  PRIMARY KEY (task, kind, other),
  CHECK (task != other)
);
CREATE INDEX IF NOT EXISTS relations_by_other ON relations (other);
",
    bumps!("relations"),
    "PRAGMA user_version = 54;
"
);

// A person's to-dos: desk items with no task or agent attached.
const SCHEMA_55: &str = concat!(
    "CREATE TABLE IF NOT EXISTS todos (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  text    TEXT NOT NULL,
  band    TEXT,
  due     TEXT,
  created TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  done    TEXT
);
",
    bumps!("todos"),
    "PRAGMA user_version = 55;
"
);

// The irreversible step each of those answers lets run, for the desk's why.
const SCHEMA_56: &str = concat!(
    "ALTER TABLE irreversible_asks ADD COLUMN lets TEXT NOT NULL DEFAULT '';
",
    bumps!("irreversible_asks"),
    "PRAGMA user_version = 56;
"
);

// The desk finds an ask by `coalesce(name, id)` and lists the newest trace and inbox entries by
// `julianday(time)`; the attention report looks up snooze records by trace type, withdrawals by ask and
// asks by task. Without these each read scans every ask, trace record and inbox entry.
const SCHEMA_57: &str = "
CREATE INDEX IF NOT EXISTS asks_by_ref ON asks (coalesce(name, id));
CREATE INDEX IF NOT EXISTS trace_by_day ON trace (julianday(time));
CREATE INDEX IF NOT EXISTS inbox_by_day ON inbox (julianday(time));
CREATE INDEX IF NOT EXISTS trace_by_type ON trace (type);
CREATE INDEX IF NOT EXISTS ask_withdrawals_by_ask ON ask_withdrawals (ask);
CREATE INDEX IF NOT EXISTS asks_by_task ON asks (task);
PRAGMA user_version = 57;
";

// Why an ask or wait was withdrawn, named from the sentinel `withdrawn` held, now a plain 1.
// A wait's -2 also meant an answer, dismiss or stack ask, which the old value cannot tell apart.
const SCHEMA_58: &str = "
DROP TRIGGER IF EXISTS ask_withdrawn;
ALTER TABLE asks ADD COLUMN withdrawn_reason TEXT CHECK (withdrawn_reason IN
  ('revived', 'moved-on', 'sibling-fired', 'answered-elsewhere', 'dismissed', 'asked'));
ALTER TABLE waits ADD COLUMN withdrawn_reason TEXT CHECK (withdrawn_reason IN
  ('revived', 'moved-on', 'sibling-fired', 'answered-elsewhere', 'dismissed', 'asked'));
ALTER TABLE ask_withdrawals ADD COLUMN reason TEXT;
UPDATE asks SET withdrawn_reason = CASE withdrawn WHEN -1 THEN 'dismissed' WHEN -2 THEN 'sibling-fired'
  WHEN 0 THEN 'moved-on' ELSE 'revived' END, withdrawn = 1 WHERE withdrawn IS NOT NULL;
UPDATE waits SET withdrawn_reason = CASE withdrawn WHEN -1 THEN 'dismissed' WHEN -2 THEN 'sibling-fired'
  WHEN 0 THEN 'moved-on' ELSE 'revived' END, withdrawn = 1 WHERE withdrawn IS NOT NULL;
UPDATE ask_withdrawals SET reason = CASE withdrawn WHEN -1 THEN 'dismissed' WHEN -2 THEN 'sibling-fired'
  WHEN 0 THEN 'moved-on' ELSE 'revived' END, withdrawn = 1;
CREATE TRIGGER ask_withdrawn AFTER UPDATE OF withdrawn ON asks
  WHEN NEW.withdrawn IS NOT NULL AND NEW.withdrawn IS NOT OLD.withdrawn BEGIN
  INSERT INTO ask_withdrawals (ask, revision, withdrawn, reason)
    VALUES (NEW.id, NEW.revision, NEW.withdrawn, NEW.withdrawn_reason);
END;
PRAGMA user_version = 58;
";

// A routed ask whose lead task ends or blocks without answering returns to the person: it loses
// its lead and is asked again as its next revision, which pushes it. Every alarm the desk ranks
// pushes too: an intake failure, an uncertain prompt and an uncertain command, with the desk kind
// in `push_queue.state`. A stack's gate records whether its checks are green, so the daemon tells
// once when the whole stack is.
const SCHEMA_59: &str = "
ALTER TABLE waits ADD COLUMN green INTEGER;
CREATE TRIGGER IF NOT EXISTS ask_returns_from_its_lead AFTER UPDATE OF state ON tasks
  WHEN NEW.trigger = 'priory/lead' AND NEW.state IN ('done', 'failed', 'dropped', 'blocked')
  AND NEW.state IS NOT OLD.state BEGIN
  UPDATE asks SET routed = NULL, revision = revision + 1,
    question = question || ' (' || routed || ' did not answer: its task is ' || NEW.state || ')'
  WHERE routed IS NOT NULL AND answer IS NULL AND withdrawn IS NULL
  AND (id, revision) = (SELECT json_extract(data, '$.ask'), json_extract(data, '$.revision')
    FROM inbox WHERE inbox.id = NEW.source);
END;
CREATE TRIGGER IF NOT EXISTS push_an_intake_failure AFTER INSERT ON inbox
  WHEN NEW.type = 'priory.report' AND NEW.subject = 'intake'
  AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, state) VALUES ('alarm', NEW.seq, 'report');
END;
CREATE TRIGGER IF NOT EXISTS push_an_uncertain_prompt AFTER UPDATE OF state ON outbox
  WHEN NEW.state = 'uncertain' AND OLD.state IS NOT 'uncertain'
  AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, state) VALUES ('alarm', NEW.id, 'prompt');
END;
CREATE TRIGGER IF NOT EXISTS push_an_uncertain_command AFTER UPDATE OF status ON actions
  WHEN NEW.status = 'uncertain' AND OLD.status IS NOT 'uncertain' AND NEW.action = 'answer'
  AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, state) VALUES ('alarm', NEW.id, 'command');
END;
PRAGMA user_version = 59;
";

// The files a task's branch changed at the end of its latest run, a JSON array, and that run.
const SCHEMA_60: &str = "
ALTER TABLE tasks ADD COLUMN files TEXT;
ALTER TABLE tasks ADD COLUMN files_run INTEGER;
PRAGMA user_version = 60;
";

// Findings: the problems a scheduled run handed to fix tasks, kept as the run memory of its next run.
const SCHEMA_61: &str = "
CREATE TABLE IF NOT EXISTS findings (
  task       INTEGER NOT NULL REFERENCES tasks (id),
  key        TEXT NOT NULL,
  title      TEXT NOT NULL,
  generation INTEGER NOT NULL,
  streak     INTEGER NOT NULL,
  run        INTEGER NOT NULL,
  escalated  INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (task, key)
);
PRAGMA user_version = 61;
";

// A risk step's verdict on the finished change: the result keeps it, and the task its latest.
const SCHEMA_62: &str = "
ALTER TABLE results ADD COLUMN merge_risk TEXT;
ALTER TABLE tasks ADD COLUMN merge_risk TEXT;
PRAGMA user_version = 62;
";

// What a plan result proposed: its goal, how it is tested, the change to make and why, and how it will be proved.
const SCHEMA_63: &str = "
ALTER TABLE tasks ADD COLUMN plan_goal TEXT;
ALTER TABLE tasks ADD COLUMN plan_testing TEXT;
ALTER TABLE tasks ADD COLUMN plan_brief TEXT;
ALTER TABLE tasks ADD COLUMN verification TEXT;
PRAGMA user_version = 63;
";

// Migration 58 named every old wait withdrawn as -2 `sibling-fired`, which also meant an answer, a
// dismiss or a stack ask. A wait whose run had no fired wait was withdrawn by its run's dismissed or
// answered ask; a gate of a task none of whose gates fired, by a stack ask. Since 58 every
// `sibling-fired` wait has a fired sibling, so these rows are old ones only.
// A lead task that blocks sent its ask back to the person, so it is dropped: no resume can answer.
// Already blocked lead tasks drop too.
const SCHEMA_64: &str = "
CREATE TRIGGER IF NOT EXISTS a_blocked_lead_drops AFTER UPDATE OF state ON tasks
  WHEN NEW.trigger = 'priory/lead' AND NEW.state = 'blocked' BEGIN
  UPDATE tasks SET state = 'dropped' WHERE id = NEW.id;
END;
UPDATE tasks SET state = 'dropped' WHERE trigger = 'priory/lead' AND state = 'blocked';
UPDATE waits SET withdrawn_reason = CASE
    WHEN EXISTS (SELECT 1 FROM asks WHERE asks.run = waits.run AND asks.withdrawn_reason = 'dismissed')
      THEN 'dismissed'
    WHEN EXISTS (SELECT 1 FROM asks WHERE asks.run = waits.run AND asks.answer IS NOT NULL)
      THEN 'answered-elsewhere'
    ELSE withdrawn_reason END
  WHERE withdrawn_reason = 'sibling-fired' AND NOT daemon AND NOT EXISTS (SELECT 1 FROM waits AS
    sibling WHERE sibling.run = waits.run AND NOT sibling.daemon AND sibling.fired IS NOT NULL);
UPDATE waits SET withdrawn_reason = 'asked'
  WHERE withdrawn_reason = 'sibling-fired' AND daemon AND NOT EXISTS (SELECT 1 FROM waits AS
    sibling WHERE sibling.task = waits.task AND sibling.daemon AND sibling.fired IS NOT NULL);
PRAGMA user_version = 64;
";

// `chosen`: a `subscribe` the task asked for, which carries every event even on its own key. An
// approval's `generation`, so a revive or reopen does not inherit it. An older approval keeps none,
// since which generation it was given in is unknown, so it is asked again.
const SCHEMA_65: &str = "
ALTER TABLE subscriptions ADD COLUMN chosen INTEGER NOT NULL DEFAULT 0;
ALTER TABLE approvals ADD COLUMN generation INTEGER;
PRAGMA user_version = 65;
";

// The step a daemon's checks gate enters once every pull request of its task merged.
const SCHEMA_66: &str = "
ALTER TABLE waits ADD COLUMN after TEXT;
PRAGMA user_version = 66;
";

const SCHEMA_67: &str = "
CREATE TABLE IF NOT EXISTS claims (
  key       TEXT PRIMARY KEY,
  runner    TEXT NOT NULL,
  request   TEXT NOT NULL,
  hold      TEXT NOT NULL DEFAULT 'waiting',
  published TEXT,
  won       INTEGER
);
CREATE TABLE IF NOT EXISTS leases (
  runner TEXT PRIMARY KEY,
  alive  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sends (
  id      INTEGER PRIMARY KEY,
  message TEXT NOT NULL
);
PRAGMA user_version = 67;
";

// The connector a to-do asks a person to sign in to: one open to-do per connector.
const SCHEMA_68: &str = "
ALTER TABLE todos ADD COLUMN connector TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS todos_open_connector ON todos (connector)
  WHERE connector IS NOT NULL AND done IS NULL;
PRAGMA user_version = 68;
";

// The class a result gave each review feedback item of a task, named by its URL.
const SCHEMA_69: &str = concat!(
    "CREATE TABLE IF NOT EXISTS feedback_triage (
  task    INTEGER NOT NULL REFERENCES tasks (id),
  item    TEXT NOT NULL,
  class   TEXT NOT NULL CHECK (class IN ('trivial', 'nothing-to-do', 'persons-call')),
  run     INTEGER NOT NULL REFERENCES runs (id),
  created TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  PRIMARY KEY (task, item)
);
",
    bumps!("feedback_triage"),
    "PRAGMA user_version = 69;
"
);

const SCHEMA_70: &str = "
CREATE TABLE idle_compactions (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  agent    TEXT NOT NULL,
  session  TEXT NOT NULL,
  tmux     TEXT NOT NULL,
  started  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  ready    INTEGER NOT NULL DEFAULT 0,
  typed    TEXT,
  ended    TEXT,
  ended_as TEXT
);
CREATE UNIQUE INDEX one_live_idle_compaction ON idle_compactions (session) WHERE ended IS NULL;
ALTER TABLE shared_sessions ADD COLUMN definition TEXT;
PRAGMA user_version = 70;
";

// When a person cleared a failed delivery from the desk with `priory deliver --clear`, and when
// the daemon saw a snooze end, so it traces each end once. Snoozes already over count as seen.
// When an ask or wait was withdrawn, stamped by trigger at every write that withdraws one, and
// backfilled from the withdrawal log. `withdrawn` stays: about 60 queries still test it for null.
const SCHEMA_71: &str = "
ALTER TABLE deliveries ADD COLUMN cleared TEXT;
ALTER TABLE snoozes ADD COLUMN ended TEXT;
UPDATE snoozes SET ended = coalesce(back, until)
  WHERE back IS NOT NULL OR until <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now');
ALTER TABLE asks ADD COLUMN withdrawn_at TEXT;
ALTER TABLE waits ADD COLUMN withdrawn_at TEXT;
UPDATE asks SET withdrawn_at = (SELECT max(created) FROM ask_withdrawals WHERE ask = asks.id)
  WHERE withdrawn IS NOT NULL;
CREATE TRIGGER ask_withdrawn_at AFTER UPDATE OF withdrawn ON asks
  WHEN NEW.withdrawn IS NOT OLD.withdrawn BEGIN
  UPDATE asks SET withdrawn_at = CASE WHEN NEW.withdrawn IS NOT NULL
    THEN strftime('%Y-%m-%dT%H:%M:%SZ', 'now') END WHERE id = NEW.id;
END;
CREATE TRIGGER wait_withdrawn_at AFTER UPDATE OF withdrawn ON waits
  WHEN NEW.withdrawn IS NOT OLD.withdrawn BEGIN
  UPDATE waits SET withdrawn_at = CASE WHEN NEW.withdrawn IS NOT NULL
    THEN strftime('%Y-%m-%dT%H:%M:%SZ', 'now') END WHERE id = NEW.id;
END;
PRAGMA user_version = 71;
";

// The desk items a desktop notification already told a person, so a restarted daemon tells none twice.
const SCHEMA_72: &str = "
CREATE TABLE IF NOT EXISTS notified (
  kind TEXT NOT NULL,
  item TEXT NOT NULL,
  PRIMARY KEY (kind, item)
);
PRAGMA user_version = 72;
";

// A batch: its planning task, the issues a person handed over and the plan its result sent. Each
// entry's task names its batch and entry, and a `merged` hold condition waits on another task's
// stack to merge.
const SCHEMA_73: &str = concat!(
    "CREATE TABLE IF NOT EXISTS batches (
  id               INTEGER PRIMARY KEY AUTOINCREMENT,
  key              TEXT NOT NULL,
  task             INTEGER NOT NULL UNIQUE REFERENCES tasks (id),
  title            TEXT,
  repo             TEXT,
  band             TEXT,
  lane             TEXT,
  issues           TEXT NOT NULL,
  entries_workflow TEXT NOT NULL,
  state            TEXT NOT NULL DEFAULT 'planning' CHECK (state IN ('planning', 'asked', 'going')),
  plan             TEXT,
  plan_revision    INTEGER NOT NULL DEFAULT 0,
  asked_revision   INTEGER,
  went             TEXT,
  went_by          TEXT,
  created          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
ALTER TABLE tasks ADD COLUMN batch INTEGER;
ALTER TABLE tasks ADD COLUMN batch_entry TEXT;
CREATE TABLE holds_73 (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  task        INTEGER NOT NULL REFERENCES tasks (id),
  reason      TEXT NOT NULL,
  kind        TEXT NOT NULL
                CHECK (kind IN ('person', 'time', 'task', 'merge', 'blockers', 'issue', 'merged')),
  until       TEXT,
  target      INTEGER REFERENCES tasks (id),
  resource    TEXT,
  if_closed   TEXT CHECK (if_closed IN ('release', 'drop', 'ask')),
  resume      TEXT NOT NULL CHECK (resume IN ('queued', 'ready')),
  ask         INTEGER REFERENCES asks (id),
  created     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  met         TEXT,
  met_as      TEXT,
  released    TEXT,
  released_as TEXT
);
INSERT INTO holds_73 SELECT id, task, reason, kind, until, target, resource, if_closed, resume, ask,
  created, met, met_as, released, released_as FROM holds;
DROP TABLE holds;
ALTER TABLE holds_73 RENAME TO holds;
CREATE INDEX open_holds ON holds (task) WHERE released IS NULL;
",
    bumps!("holds", "batches"),
    "PRAGMA user_version = 73;
"
);

// An event a subscription delivered to a task other than the one routing gave it, with how it
// reached that task. The prompt can be merged or deleted later, so it is not a foreign key.
const SCHEMA_74: &str = concat!(
    "CREATE TABLE IF NOT EXISTS subscription_deliveries (
  seq     INTEGER NOT NULL REFERENCES inbox (seq),
  task    INTEGER NOT NULL REFERENCES tasks (id),
  outcome TEXT NOT NULL,
  outbox  INTEGER,
  PRIMARY KEY (seq, task)
);
",
    bumps!("subscription_deliveries"),
    "PRAGMA user_version = 74;
"
);

// While the daemon cannot reach the log: since when, and the last error. No row while it can.
const SCHEMA_75: &str = concat!(
    "CREATE TABLE IF NOT EXISTS log_link (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  since TEXT NOT NULL,
  error TEXT NOT NULL
);
",
    bumps!("log_link"),
    "PRAGMA user_version = 75;
"
);

// A batch entry's ask on a predecessor that failed is withdrawn when that predecessor is revived.
// SQLite cannot widen a CHECK, so the column is swapped for one that takes the new reason.
const SCHEMA_76: &str = "
ALTER TABLE asks ADD COLUMN withdrawn_reason_76 TEXT CHECK (withdrawn_reason_76 IN
  ('revived', 'moved-on', 'sibling-fired', 'answered-elsewhere', 'dismissed', 'asked',
   'predecessor-revived'));
UPDATE asks SET withdrawn_reason_76 = withdrawn_reason;
DROP TRIGGER ask_withdrawn;
ALTER TABLE asks DROP COLUMN withdrawn_reason;
ALTER TABLE asks RENAME COLUMN withdrawn_reason_76 TO withdrawn_reason;
CREATE TRIGGER ask_withdrawn AFTER UPDATE OF withdrawn ON asks
  WHEN NEW.withdrawn IS NOT NULL AND NEW.withdrawn IS NOT OLD.withdrawn BEGIN
  INSERT INTO ask_withdrawals (ask, revision, withdrawn, reason)
    VALUES (NEW.id, NEW.revision, NEW.withdrawn, NEW.withdrawn_reason);
END;
PRAGMA user_version = 76;
";

// Stacked batch entries: a hold condition met once another task waits on its open pull request,
// and the task whose branch an entry starts from and bases its pull request on.
const SCHEMA_77: &str = concat!(
    "ALTER TABLE tasks ADD COLUMN base_task INTEGER;
CREATE TABLE holds_77 (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  task        INTEGER NOT NULL REFERENCES tasks (id),
  reason      TEXT NOT NULL,
  kind        TEXT NOT NULL CHECK (kind IN
                ('person', 'time', 'task', 'merge', 'blockers', 'issue', 'merged', 'waiting')),
  until       TEXT,
  target      INTEGER REFERENCES tasks (id),
  resource    TEXT,
  if_closed   TEXT CHECK (if_closed IN ('release', 'drop', 'ask')),
  resume      TEXT NOT NULL CHECK (resume IN ('queued', 'ready')),
  ask         INTEGER REFERENCES asks (id),
  created     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  met         TEXT,
  met_as      TEXT,
  released    TEXT,
  released_as TEXT
);
INSERT INTO holds_77 SELECT id, task, reason, kind, until, target, resource, if_closed, resume, ask,
  created, met, met_as, released, released_as FROM holds;
DROP TABLE holds;
ALTER TABLE holds_77 RENAME TO holds;
CREATE INDEX open_holds ON holds (task) WHERE released IS NULL;
",
    bumps!("holds"),
    "PRAGMA user_version = 77;
"
);

// A hash of the factory's skills and instructions that a run got, so two runners whose factory
// checkouts differ show it (R11.1).
const SCHEMA_78: &str = "ALTER TABLE runs ADD COLUMN kit_hash TEXT;
PRAGMA user_version = 78;
";

// Every runner's asks on every desk: each ask's `version`, raised by every change its post shows,
// and the version it last posted; the asks other runners posted; the answers and dismisses sent
// to another runner's ask, with what became of each; and the runner this file belongs to, which
// the listings name on its own rows. Asks closed before count as posted.
const SCHEMA_79: &str = concat!(
    "CREATE TABLE IF NOT EXISTS ask_versions (
  ask     INTEGER PRIMARY KEY,
  version INTEGER NOT NULL,
  posted  INTEGER
);
INSERT OR IGNORE INTO ask_versions (ask, version, posted)
  SELECT id, 1, CASE WHEN answer IS NOT NULL OR withdrawn IS NOT NULL THEN 1 END FROM asks;
CREATE TRIGGER IF NOT EXISTS ask_version_asked AFTER INSERT ON asks BEGIN
  INSERT OR IGNORE INTO ask_versions (ask, version) VALUES (NEW.id, 1);
END;
CREATE TRIGGER IF NOT EXISTS ask_version_revised AFTER UPDATE OF revision ON asks
  WHEN NEW.revision IS NOT OLD.revision BEGIN
  INSERT INTO ask_versions (ask, version) VALUES (NEW.id, 2)
    ON CONFLICT (ask) DO UPDATE SET version = version + 1;
END;
CREATE TRIGGER IF NOT EXISTS ask_version_answered AFTER UPDATE OF answer ON asks
  WHEN NEW.answer IS NOT OLD.answer BEGIN
  INSERT INTO ask_versions (ask, version) VALUES (NEW.id, 2)
    ON CONFLICT (ask) DO UPDATE SET version = version + 1;
END;
CREATE TRIGGER IF NOT EXISTS ask_version_withdrawn AFTER UPDATE OF withdrawn ON asks
  WHEN NEW.withdrawn IS NOT OLD.withdrawn BEGIN
  INSERT INTO ask_versions (ask, version) VALUES (NEW.id, 2)
    ON CONFLICT (ask) DO UPDATE SET version = version + 1;
END;
CREATE TRIGGER IF NOT EXISTS ask_version_refused AFTER INSERT ON ask_refusals BEGIN
  INSERT INTO ask_versions (ask, version) VALUES (NEW.ask, 2)
    ON CONFLICT (ask) DO UPDATE SET version = version + 1;
END;
CREATE TABLE IF NOT EXISTS remote_asks (
  runner  TEXT NOT NULL,
  ask     INTEGER NOT NULL,
  version INTEGER NOT NULL,
  data    TEXT NOT NULL,
  PRIMARY KEY (runner, ask)
);
CREATE TABLE IF NOT EXISTS remote_submissions (
  submission TEXT PRIMARY KEY,
  runner     TEXT NOT NULL,
  ask        INTEGER NOT NULL,
  revision   INTEGER,
  verb       TEXT NOT NULL CHECK (verb IN ('answer', 'dismiss')),
  text       TEXT,
  sent       TEXT NOT NULL,
  outcome    TEXT CHECK (outcome IN ('answered', 'dismissed', 'refused')),
  why        TEXT,
  applied    TEXT
);
CREATE INDEX IF NOT EXISTS remote_submissions_by_ask ON remote_submissions (runner, ask);
CREATE TABLE IF NOT EXISTS runner (
  id   INTEGER PRIMARY KEY CHECK (id = 1),
  name TEXT NOT NULL
);
",
    bumps!("remote_asks", "remote_submissions"),
    "PRAGMA user_version = 79;
"
);

// The commit a task's worktree was first created from, so a later reader knows where it started.
const SCHEMA_80: &str = "
ALTER TABLE tasks ADD COLUMN base_sha TEXT;
PRAGMA user_version = 80;
";

// A stacked entry's parent as the `waiting` moment met it: its top pull request, branch and head,
// which the entry's start revalidates and the parent's later pushes move.
const SCHEMA_81: &str = "
ALTER TABLE tasks ADD COLUMN parent_pull_request TEXT;
ALTER TABLE tasks ADD COLUMN parent_branch TEXT;
ALTER TABLE tasks ADD COLUMN parent_head TEXT;
PRAGMA user_version = 81;
";

// A person's hold on a run's keyboard, by the hash of its secret, and each input sent under one: a
// row with no outcome is one whose send a crash may have cut, so it is never sent again.
const SCHEMA_82: &str = concat!(
    "CREATE TABLE IF NOT EXISTS keyboard_grants (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  run     INTEGER NOT NULL REFERENCES runs (id),
  hash    TEXT NOT NULL UNIQUE,
  label   TEXT NOT NULL,
  started TEXT NOT NULL,
  ends    TEXT NOT NULL,
  ended   TEXT,
  why     TEXT
);
CREATE INDEX IF NOT EXISTS keyboard_grants_open ON keyboard_grants (run) WHERE ended IS NULL;
CREATE TABLE IF NOT EXISTS keyboard_keys (
  grant_id INTEGER NOT NULL REFERENCES keyboard_grants (id),
  request  TEXT NOT NULL,
  input    TEXT NOT NULL,
  length   INTEGER,
  outcome  TEXT,
  error    TEXT,
  PRIMARY KEY (grant_id, request)
);
",
    bumps!("keyboard_grants"),
    "PRAGMA user_version = 82;
"
);

// The kit commit this runner gives its runs, why its last fetch failed, and the commit each run got.
const SCHEMA_83: &str = "
CREATE TABLE kit (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  kit_commit TEXT,
  failing_since TEXT,
  error TEXT
);
ALTER TABLE runs ADD COLUMN kit_commit TEXT;
PRAGMA user_version = 83;
";

// The subscriptions a close of their resource ended, which a later event of it open again restores.
const SCHEMA_84: &str = "
CREATE TABLE IF NOT EXISTS closed_subscriptions (
  task     INTEGER NOT NULL REFERENCES tasks (id),
  resource TEXT NOT NULL,
  created  TEXT NOT NULL,
  chosen   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (task, resource)
);
PRAGMA user_version = 84;
";

// Writes to another runner's task: each key's generation as its owner last published it, and the
// one this runner last published for a key of its own; and the resumes, revives, cancels, releases
// and says sent to a task of any runner, with what became of each.
const SCHEMA_85: &str = concat!(
    "ALTER TABLE claims ADD COLUMN generation INTEGER;
ALTER TABLE claims ADD COLUMN published_generation INTEGER;
CREATE TABLE IF NOT EXISTS remote_task_submissions (
  submission TEXT PRIMARY KEY,
  runner     TEXT NOT NULL,
  key        TEXT NOT NULL,
  generation INTEGER NOT NULL,
  act        TEXT NOT NULL CHECK (act IN ('resume', 'revive', 'cancel', 'release', 'say')),
  text       TEXT,
  step       TEXT,
  sent       TEXT NOT NULL,
  outcome    TEXT CHECK (outcome IN ('applied', 'refused')),
  why        TEXT,
  applied    TEXT
);
CREATE INDEX IF NOT EXISTS remote_task_submissions_by_key ON remote_task_submissions (runner, key);
",
    bumps!("remote_task_submissions"),
    "PRAGMA user_version = 85;
"
);

// Memory candidates that agents write and people accept, in log order (R11.1).
const SCHEMA_86: &str = concat!(
    "
CREATE TABLE IF NOT EXISTS memory_candidates (
  id          TEXT PRIMARY KEY,
  name        TEXT NOT NULL,
  description TEXT,
  text        TEXT,
  key         TEXT NOT NULL,
  runner      TEXT,
  task        INTEGER REFERENCES tasks (id),
  written     TEXT NOT NULL,
  logged      INTEGER,
  accepted    INTEGER,
  dropped     INTEGER,
  decided     TEXT
);
",
    bumps!("memory_candidates"),
    "PRAGMA user_version = 86;
"
);

// A replay's scratch state: its daemon ends a task before an irreversible step, never running it.
const SCHEMA_87: &str = "
CREATE TABLE IF NOT EXISTS replay (
  id      INTEGER PRIMARY KEY CHECK (id = 1),
  started TEXT NOT NULL
);
PRAGMA user_version = 87;
";

// Each subscription a queued notification was handed to, recorded before its `curl` starts, so a
// daemon stopped mid-send does not send it there again, as the outbox does for a prompt.
const SCHEMA_88: &str = "
CREATE TABLE IF NOT EXISTS push_sent (
  row      INTEGER NOT NULL,
  endpoint TEXT NOT NULL,
  PRIMARY KEY (row, endpoint)
);
CREATE TRIGGER IF NOT EXISTS push_sent_leaves_with_its_row AFTER DELETE ON push_queue BEGIN
  DELETE FROM push_sent WHERE row = OLD.id;
END;
PRAGMA user_version = 88;
";

// A task held at a spend cap, the cap it reached and, once a person raises it, the limit it may
// spend to; and each window cap reached now, which the daemon writes for the desk.
const SCHEMA_89: &str = "
CREATE TABLE IF NOT EXISTS spend_holds (
  hold      INTEGER PRIMARY KEY REFERENCES holds (id),
  task      INTEGER NOT NULL REFERENCES tasks (id),
  cap       TEXT NOT NULL,
  cap_usd   REAL NOT NULL,
  spent_usd REAL NOT NULL,
  raised_to REAL
);
CREATE TABLE IF NOT EXISTS spend_reached (
  cap       TEXT PRIMARY KEY,
  line      TEXT NOT NULL
);
PRAGMA user_version = 89;
";

// Each repository recipe the daemon owes or ran in a task's worktree: `setup`, `resume` or
// `teardown`, with its command, its process group while it runs, and its status and output after.
const SCHEMA_90: &str = concat!(
    "
CREATE TABLE IF NOT EXISTS recipes (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  task        INTEGER NOT NULL REFERENCES tasks (id),
  moment      TEXT NOT NULL CHECK (moment IN ('setup', 'resume', 'teardown')),
  worktree    TEXT NOT NULL,
  argv        TEXT NOT NULL,
  timeout     INTEGER NOT NULL,
  created     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  started     TEXT,
  pid         INTEGER,
  pid_started INTEGER,
  ended       TEXT,
  status      TEXT,
  output      TEXT,
  shown       TEXT
);
CREATE INDEX IF NOT EXISTS recipes_by_task ON recipes (task, id);
",
    bumps!("recipes"),
    "PRAGMA user_version = 90;
"
);

// Each skill or memory file a run's `PreToolUse` hook added to its context for a path under its
// `paths`, so the run gets each file once.
const SCHEMA_91: &str = "
CREATE TABLE IF NOT EXISTS scoped_sent (
  run  INTEGER NOT NULL REFERENCES runs (id),
  file TEXT NOT NULL,
  PRIMARY KEY (run, file)
);
PRAGMA user_version = 91;
";

// The memories repository's commit this runner gives its runs, why its last fetch failed, and the
// commit each run got.
const SCHEMA_92: &str = "
CREATE TABLE memories_repo (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  memories_commit TEXT,
  failing_since TEXT,
  error TEXT
);
ALTER TABLE runs ADD COLUMN memories_commit TEXT;
PRAGMA user_version = 92;
";

// A `pre` script's title, text and context for a task, and the requests a server stores until it
// runs their `pre` script.
const SCHEMA_93: &str = "
ALTER TABLE tasks ADD COLUMN pre_title TEXT;
ALTER TABLE tasks ADD COLUMN pre_text TEXT;
ALTER TABLE tasks ADD COLUMN pre_context TEXT;
ALTER TABLE tasks ADD COLUMN pre_script TEXT;
DROP VIEW task_text;
CREATE VIEW task_text AS SELECT tasks.id AS task,
  coalesce(tasks.pre_title, json_extract(inbox.data, '$.title'), '') AS title,
  coalesce(tasks.pre_text, json_extract(inbox.data, '$.text'), json_extract(inbox.data, '$.body'),
    json_extract(inbox.data, '$.description'), json_extract(inbox.data, '$.prompt'), '')
    || coalesce(char(10) || tasks.pre_context, '') AS request,
  coalesce(tasks.tldr, '') AS tldr,
  coalesce((SELECT group_concat(summary || ' ' || coalesce(evidence, ''), ' ') FROM results
    WHERE results.task = tasks.id), '') AS results
  FROM tasks LEFT JOIN inbox ON inbox.id = tasks.source;
CREATE TABLE IF NOT EXISTS pending_requests (
  seq     INTEGER PRIMARY KEY AUTOINCREMENT,
  id      TEXT NOT NULL UNIQUE,
  pending TEXT NOT NULL,
  stored  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 93;
";

// Urgent wakes: the head task a live run stops for at its turn end and since when, the head a task
// was stopped for until its next result, ask or wait, and the runs that protect a head's room.
const SCHEMA_94: &str = "
ALTER TABLE runs ADD COLUMN preempted_for INTEGER;
ALTER TABLE runs ADD COLUMN marked TEXT;
ALTER TABLE tasks ADD COLUMN preempted INTEGER;
ALTER TABLE tasks ADD COLUMN protected TEXT;
PRAGMA user_version = 94;
";

// A debate at a step: the commit its agents read and how it ended; each position a debater took,
// in order; and the debate each run took a turn of.
const SCHEMA_95: &str = "
CREATE TABLE IF NOT EXISTS debates (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  task       INTEGER NOT NULL REFERENCES tasks (id),
  step       TEXT NOT NULL,
  commit_sha TEXT,
  started    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  ended      TEXT,
  ended_as   TEXT,
  reason     TEXT
);
CREATE INDEX IF NOT EXISTS debates_of_task ON debates (task);
CREATE TABLE IF NOT EXISTS positions (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  debate   INTEGER NOT NULL REFERENCES debates (id),
  run      INTEGER NOT NULL UNIQUE REFERENCES runs (id),
  round    INTEGER NOT NULL,
  agent    TEXT NOT NULL,
  harness  TEXT NOT NULL,
  model    TEXT,
  verdict  TEXT NOT NULL,
  argument TEXT NOT NULL,
  concedes TEXT,
  created  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE TRIGGER IF NOT EXISTS positions_are_immutable BEFORE UPDATE ON positions
  BEGIN SELECT RAISE(ABORT, 'positions are immutable'); END;
ALTER TABLE runs ADD COLUMN debate INTEGER REFERENCES debates (id);
PRAGMA user_version = 95;
";

// A result a step's gate holds until its scorers grade it: the result call's arguments, the scorers,
// and whether the run's turn ended while they graded. A refused result is never stored.
const SCHEMA_96: &str = "
CREATE TABLE IF NOT EXISTS gates (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  run       INTEGER NOT NULL REFERENCES runs (id),
  task      INTEGER NOT NULL REFERENCES tasks (id),
  step      TEXT NOT NULL,
  outcome   TEXT NOT NULL,
  arguments TEXT NOT NULL,
  result    TEXT NOT NULL,
  scorers   TEXT NOT NULL,
  state     TEXT NOT NULL DEFAULT 'grading'
            CHECK (state IN ('grading', 'passed', 'refused', 'dropped')),
  reason    TEXT,
  stopped   INTEGER NOT NULL DEFAULT 0,
  created   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  ended     TEXT
);
CREATE INDEX IF NOT EXISTS gates_grading ON gates (run) WHERE state = 'grading';
PRAGMA user_version = 96;
";

// The outside session that added a task through `priory mcp --outside`.
const SCHEMA_97: &str = "ALTER TABLE tasks ADD COLUMN added_by TEXT;
PRAGMA user_version = 97;
";

// The confidence and rationale an agent states on its ask, and the lowest confidence at which the
// daemon answers a task's asks with their recommendation.
const SCHEMA_98: &str = "
ALTER TABLE asks ADD COLUMN confidence TEXT CHECK (confidence IN ('high', 'medium', 'low'));
ALTER TABLE asks ADD COLUMN rationale TEXT;
ALTER TABLE tasks ADD COLUMN auto_answer TEXT CHECK (auto_answer IN ('high', 'medium'));
PRAGMA user_version = 98;
";

// Evidence: each file a run's result carries, never changed; each step's `record` command the
// daemon owes or ran after a result; and the last item each approval covers.
const SCHEMA_99: &str = concat!(
    "CREATE TABLE IF NOT EXISTS evidence (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  task       INTEGER NOT NULL REFERENCES tasks (id),
  run        INTEGER NOT NULL REFERENCES runs (id),
  kind       TEXT NOT NULL CHECK (kind IN ('image', 'cast', 'video')),
  media      TEXT NOT NULL,
  caption    TEXT NOT NULL,
  commit_sha TEXT NOT NULL,
  bytes      INTEGER NOT NULL,
  sha256     TEXT NOT NULL,
  created    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE TRIGGER IF NOT EXISTS evidence_is_never_changed BEFORE UPDATE ON evidence
  BEGIN SELECT RAISE(ABORT, 'evidence is never changed'); END;
CREATE TABLE IF NOT EXISTS evidence_records (
  run        INTEGER PRIMARY KEY REFERENCES runs (id),
  task       INTEGER NOT NULL REFERENCES tasks (id),
  command    TEXT NOT NULL,
  commit_sha TEXT,
  state      TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'recorded', 'refused', 'failed')),
  reason     TEXT,
  created    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  ended      TEXT
);
CREATE TABLE IF NOT EXISTS approval_evidence (
  approval INTEGER PRIMARY KEY REFERENCES approvals (id),
  evidence INTEGER NOT NULL
);
",
    bumps!("evidence", "evidence_records"),
    "PRAGMA user_version = 99;
"
);

// Consults: one question a run asked an investigator, the investigator's task that answers it, and
// the report or why none came. A task holds one open consult at a time. A done, failed or dropped
// asking task, or one revived as its next generation, withdraws its open consult and drops the
// investigator's task; the daemon ends a run that task still has.
const SCHEMA_100: &str = "
CREATE TABLE IF NOT EXISTS consults (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  task          INTEGER NOT NULL REFERENCES tasks (id),
  run           INTEGER NOT NULL REFERENCES runs (id),
  generation    INTEGER NOT NULL,
  step          TEXT NOT NULL,
  agent         TEXT NOT NULL,
  investigator  TEXT NOT NULL,
  question      TEXT NOT NULL,
  asked         TEXT NOT NULL,
  deadline      TEXT NOT NULL,
  cap           REAL NOT NULL,
  investigation INTEGER REFERENCES tasks (id),
  sign_in       TEXT,
  outcome       TEXT,
  report        TEXT,
  reported      TEXT,
  cost          REAL
);
CREATE UNIQUE INDEX IF NOT EXISTS one_open_consult_per_task ON consults (task)
  WHERE outcome IS NULL;
CREATE INDEX IF NOT EXISTS consults_by_investigation ON consults (investigation);
CREATE TRIGGER IF NOT EXISTS a_consult_ends_with_its_asker AFTER UPDATE OF state, generation ON tasks
  WHEN NEW.state IN ('done', 'failed', 'dropped') OR NEW.generation IS NOT OLD.generation BEGIN
  UPDATE tasks SET state = 'dropped', reason = 'its consult was withdrawn: task ' || NEW.id || ' is '
      || iif(NEW.generation IS NOT OLD.generation, 'generation ' || NEW.generation, NEW.state)
    WHERE id IN (SELECT investigation FROM consults WHERE task = NEW.id AND outcome IS NULL)
    AND state NOT IN ('done', 'failed', 'dropped');
  UPDATE consults SET outcome = 'withdrawn', reported = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    WHERE task = NEW.id AND outcome IS NULL;
END;
PRAGMA user_version = 100;
";

/// What the queue takes turns between inside a band, from `[queue] fair`: a row only when set.
const SCHEMA_101: &str = "
CREATE TABLE IF NOT EXISTS fairness (
  id  INTEGER PRIMARY KEY CHECK (id = 1),
  key TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS tasks_by_lane ON tasks (band, lane);
CREATE INDEX IF NOT EXISTS runs_of_task ON runs (task);
PRAGMA user_version = 101;
";

// A trigger's intent and no-op cases, as the task's trigger had them when it created the task.
const SCHEMA_102: &str = "
ALTER TABLE tasks ADD COLUMN intent TEXT;
ALTER TABLE tasks ADD COLUMN noop TEXT;
PRAGMA user_version = 102;
";

// A lesson: a memory candidate scoped to the approval step a person rejected, and the lessons a
// gate's pre-review reads, as JSON.
const SCHEMA_103: &str = "
ALTER TABLE memory_candidates ADD COLUMN step TEXT;
ALTER TABLE gates ADD COLUMN lessons TEXT;
PRAGMA user_version = 103;
";

// `[queue] age`: how many seconds a task waits in the queue for each band it moves up in start
// order, and the rank of the highest band it can reach. No row when the factory sets no age.
const SCHEMA_104: &str = "
CREATE TABLE IF NOT EXISTS aging (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  every INTEGER NOT NULL CHECK (every > 0),
  top   INTEGER NOT NULL
);
PRAGMA user_version = 104;
";

// The ask a gate's held result waits on while a judge it names is not calibrated, shared by every
// gate whose uncalibrated judges are the same, and those judges' names as JSON.
const SCHEMA_105: &str = "
ALTER TABLE gates ADD COLUMN ask INTEGER REFERENCES asks (id);
ALTER TABLE gates ADD COLUMN judges TEXT;
UPDATE gates SET ask = (SELECT id FROM asks WHERE asks.name LIKE 'gate-' || gates.id || '-%'
  ORDER BY id DESC LIMIT 1) WHERE state = 'grading';
PRAGMA user_version = 105;
";

// When a run's `SessionStart` arrived, to the millisecond, its harness, and whether it resumed a
// session, for the `runs` metrics group.
const SCHEMA_106: &str = "
ALTER TABLE runs ADD COLUMN session_started TEXT;
ALTER TABLE runs ADD COLUMN harness TEXT;
ALTER TABLE runs ADD COLUMN resumes INTEGER;
PRAGMA user_version = 106;
";

// The sandbox a run's agent started in, for `priory runs` and its step's trace record.
const SCHEMA_107: &str = "
ALTER TABLE runs ADD COLUMN sandbox TEXT;
PRAGMA user_version = 107;
";

// An outside ask has no task, and a person snoozes it too.
const SCHEMA_108: &str = concat!(
    "
CREATE TABLE snoozes_108 (
  kind        TEXT NOT NULL CHECK (kind IN ('ask', 'task', 'prompt')),
  item        INTEGER NOT NULL,
  task        INTEGER REFERENCES tasks (id),
  snoozed     TEXT NOT NULL,
  until       TEXT NOT NULL,
  back        TEXT,
  back_reason TEXT,
  ended       TEXT,
  PRIMARY KEY (kind, item)
);
INSERT INTO snoozes_108 SELECT kind, item, task, snoozed, until, back, back_reason, ended FROM snoozes;
DROP TABLE snoozes;
PRAGMA legacy_alter_table = ON;
ALTER TABLE snoozes_108 RENAME TO snoozes;
PRAGMA legacy_alter_table = OFF;
",
    bumps!("snoozes"),
    "PRAGMA user_version = 108;
"
);

// A parked hold: a task adopted onto a pull request, which a trigger's request releases.
const SCHEMA_109: &str = concat!(
    "CREATE TABLE holds_109 (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  task        INTEGER NOT NULL REFERENCES tasks (id),
  reason      TEXT NOT NULL,
  kind        TEXT NOT NULL CHECK (kind IN
                ('person', 'time', 'task', 'merge', 'blockers', 'issue', 'merged', 'waiting', 'parked')),
  until       TEXT,
  target      INTEGER REFERENCES tasks (id),
  resource    TEXT,
  if_closed   TEXT CHECK (if_closed IN ('release', 'drop', 'ask')),
  resume      TEXT NOT NULL CHECK (resume IN ('queued', 'ready')),
  ask         INTEGER REFERENCES asks (id),
  created     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  met         TEXT,
  met_as      TEXT,
  released    TEXT,
  released_as TEXT
);
INSERT INTO holds_109 SELECT id, task, reason, kind, until, target, resource, if_closed, resume, ask,
  created, met, met_as, released, released_as FROM holds;
DROP TABLE holds;
ALTER TABLE holds_109 RENAME TO holds;
CREATE INDEX open_holds ON holds (task) WHERE released IS NULL;
",
    bumps!("holds"),
    "PRAGMA user_version = 109;
"
);

// Whether a run started under `direnv exec`: 1, then 2 once the daemon saw direnv fail and the
// harness start without the `.envrc`.
const SCHEMA_110: &str = "
ALTER TABLE runs ADD COLUMN direnv INTEGER;
PRAGMA user_version = 110;
";

// A memory grant that timed out, whose request time a retry of its task's command keeps.
const SCHEMA_111: &str = "
CREATE TABLE lapses (
  task    INTEGER NOT NULL REFERENCES tasks (id),
  command TEXT NOT NULL,
  bytes   INTEGER NOT NULL,
  created TEXT NOT NULL,
  lapsed  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 111;
";

// A scheduled sweep script runs outside any stall.
const SCHEMA_112: &str = concat!(
    "CREATE TABLE sweeps_112 (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  stall   INTEGER REFERENCES stalls (id),
  script  TEXT NOT NULL,
  started TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  ended   TEXT,
  status  TEXT,
  output  TEXT,
  pid     INTEGER,
  pid_started INTEGER
);
INSERT INTO sweeps_112 SELECT id, stall, script, started, ended, status, output, pid, pid_started
  FROM sweeps;
DROP TABLE sweeps;
ALTER TABLE sweeps_112 RENAME TO sweeps;
CREATE INDEX sweeps_by_script ON sweeps (script, started);
",
    bumps!("sweeps"),
    "PRAGMA user_version = 112;
"
);

// The notification kinds a person turned on or off for a subscription, a JSON object of booleans;
// a kind it lacks takes its default. A merge that landed wrong and a stalled queue queue an alarm
// too, for the subscriptions that turned it on.
const SCHEMA_113: &str = "
ALTER TABLE push_subscriptions ADD COLUMN kinds TEXT;
CREATE TRIGGER push_a_landed_wrong AFTER INSERT ON inbox
  WHEN NEW.type = 'priory.report' AND NEW.subject = 'priory'
  AND json_extract(NEW.data, '$.line') LIKE 'landed wrong: %'
  AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, state) VALUES ('alarm', NEW.seq, 'landed');
END;
CREATE TRIGGER push_a_stall AFTER INSERT ON stalls
  WHEN EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, state) VALUES ('alarm', NEW.id, 'stall');
END;
PRAGMA user_version = 113;
";

// Where a task's Linear issue stands in its project, as JSON, and the place in the queue's age order
// that gives it among its project's tasks.
const SCHEMA_114: &str = "
ALTER TABLE tasks ADD COLUMN issue_order TEXT;
ALTER TABLE tasks ADD COLUMN slot INTEGER;
PRAGMA user_version = 114;
";

// The plan an approval ask shows, as it was when the ask's revision was raised, and the latest run
// each task had when a later generation of it began.
const SCHEMA_115: &str = concat!(
    "CREATE TABLE IF NOT EXISTS ask_plans (
  ask       INTEGER PRIMARY KEY,
  step      TEXT NOT NULL,
  run       INTEGER NOT NULL,
  files     TEXT NOT NULL,
  contents  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS generations (
  task  INTEGER NOT NULL,
  after INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS generations_of_task ON generations (task);
",
    bumps!("ask_plans"),
    "PRAGMA user_version = 115;
"
);

// Marks read each report of a red merge whose checks all completed and whose every failing one was
// only cancelled.
const SCHEMA_116: &str = "
UPDATE inbox SET read = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
WHERE type = 'priory.report' AND subject = 'priory' AND read IS NULL
AND instr(json_extract(data, '$.line'), ' is red on ') > 0
AND (SELECT min(json_extract(run.data, '$.conclusion') IS 'cancelled')
  FROM inbox AS closed JOIN inbox AS run ON run.type = 'github.check_run.completed'
    AND json_extract(run.data, '$.repo') = json_extract(closed.data, '$.repo')
    AND json_extract(run.data, '$.head_sha') = json_extract(closed.data, '$.merge_commit')
    AND coalesce(json_extract(run.data, '$.conclusion'), '') NOT IN ('success', 'neutral', 'skipped')
  WHERE closed.type = 'github.pull_request.closed' AND json_extract(closed.data, '$.merged') = 1
  AND instr(json_extract(inbox.data, '$.line'), 'landed wrong: ' || json_extract(closed.data, '$.repo')
    || '#' || json_extract(closed.data, '$.pull_request') || ' of task') = 1
  AND EXISTS (SELECT 1 FROM inbox AS last WHERE last.type = 'github.check_run.completed'
    AND json_extract(last.data, '$.repo') = json_extract(closed.data, '$.repo')
    AND json_extract(last.data, '$.head_sha') = json_extract(closed.data, '$.merge_commit')
    AND json_extract(last.data, '$.pending') = 0)) = 1;
PRAGMA user_version = 116;
";

// A task's labels, as a JSON object, which runner filters match, and why a request no runner's
// filters accept waits.
const SCHEMA_117: &str = "
ALTER TABLE tasks ADD COLUMN labels TEXT;
ALTER TABLE inbox ADD COLUMN reason TEXT;
CREATE INDEX inbox_unaccepted ON inbox (subject, seq) WHERE outcome = 'unaccepted';
PRAGMA user_version = 117;
";

// The commit a task's `.envrc` is checked against, when the daemon read it outside the clone.
const SCHEMA_118: &str = "
CREATE TABLE IF NOT EXISTS envrc_bases (
  task  INTEGER PRIMARY KEY,
  sha   TEXT NOT NULL
);
PRAGMA user_version = 118;
";

// What a person let the daemon answer, for how long, and what became of each open ask meanwhile.
const SCHEMA_119: &str = concat!(
    "CREATE TABLE IF NOT EXISTS autopilot_windows (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  setting  TEXT NOT NULL UNIQUE,
  started  TEXT NOT NULL,
  until    TEXT NOT NULL,
  level    TEXT NOT NULL CHECK (level IN ('high', 'medium')),
  lanes    TEXT NOT NULL,
  ended    TEXT,
  why      TEXT CHECK (why IN ('off', 'time', 'replaced', 'clock')),
  reported TEXT
);
CREATE TABLE IF NOT EXISTS autopilot_asks (
  window   INTEGER NOT NULL REFERENCES autopilot_windows (id),
  ask      INTEGER NOT NULL REFERENCES asks (id),
  revision INTEGER NOT NULL,
  verdict  TEXT NOT NULL CHECK (verdict IN ('answered', 'left')),
  option   TEXT,
  why      TEXT NOT NULL,
  noted    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  PRIMARY KEY (window, ask)
);
CREATE TABLE IF NOT EXISTS autopilot_state (
  id      INTEGER PRIMARY KEY CHECK (id = 1),
  unread  TEXT,
  clock   TEXT NOT NULL DEFAULT ''
);
INSERT OR IGNORE INTO autopilot_state (id) VALUES (1);
CREATE TABLE IF NOT EXISTS ask_answerers (
  ask      INTEGER NOT NULL REFERENCES asks (id),
  revision INTEGER NOT NULL,
  by       TEXT NOT NULL,
  PRIMARY KEY (ask, revision)
);
INSERT OR IGNORE INTO ask_answerers (ask, revision, by)
  SELECT id, revision, answered_by FROM asks WHERE answer IS NOT NULL AND answered_by IS NOT NULL;
CREATE TRIGGER IF NOT EXISTS ask_answered_by AFTER UPDATE OF answered_by ON asks
  WHEN NEW.answer IS NOT NULL AND NEW.answered_by IS NOT NULL BEGIN
  INSERT OR REPLACE INTO ask_answerers (ask, revision, by)
  VALUES (NEW.id, NEW.revision, NEW.answered_by);
  UPDATE ask_revisions SET answered = NEW.answered WHERE ask = NEW.id AND revision = NEW.revision;
END;
CREATE INDEX IF NOT EXISTS autopilot_by_ask ON autopilot_asks (ask);
CREATE TRIGGER IF NOT EXISTS ask_version_autopilot AFTER INSERT ON autopilot_asks BEGIN
  INSERT INTO ask_versions (ask, version) VALUES (NEW.ask, 2)
    ON CONFLICT (ask) DO UPDATE SET version = version + 1;
END;
CREATE TRIGGER IF NOT EXISTS ask_version_autopilot_again AFTER UPDATE ON autopilot_asks BEGIN
  INSERT INTO ask_versions (ask, version) VALUES (NEW.ask, 2)
    ON CONFLICT (ask) DO UPDATE SET version = version + 1;
END;
",
    bumps!("autopilot_windows", "autopilot_asks"),
    "PRAGMA user_version = 119;
"
);

// News that may end a task's work, kept for its live run: shown to its next call, and read once a
// held call takes it.
const SCHEMA_120: &str = "
CREATE TABLE news (
  id   INTEGER PRIMARY KEY,
  run  INTEGER NOT NULL REFERENCES runs (id),
  seq  INTEGER,
  text TEXT NOT NULL,
  shown TEXT,
  read TEXT,
  UNIQUE (run, seq)
);
PRAGMA user_version = 120;
";

// The prompt that carries a message after the turn, withdrawn once the message is read, the other
// task of the pair a held prompt is about, the
// pairs a duplicate lets talk and since when, and each message a pair sent. Not `relations`, which agents write.
const SCHEMA_121: &str = "
ALTER TABLE news ADD COLUMN outbox INTEGER;
ALTER TABLE outbox ADD COLUMN pair INTEGER;
CREATE TABLE pairs (
  task  INTEGER NOT NULL REFERENCES tasks (id),
  other INTEGER NOT NULL REFERENCES tasks (id),
  created TEXT NOT NULL,
  PRIMARY KEY (task, other)
);
CREATE TABLE messages (
  task  INTEGER NOT NULL REFERENCES tasks (id),
  other INTEGER NOT NULL REFERENCES tasks (id),
  at    TEXT NOT NULL
);
PRAGMA user_version = 121;
";

// The listings look up the task an event created by its source, and a pull request's close by its
// resource. Without these each lookup scans every task or inbox entry. `risk::PULLS` repeats the
// second one's expression.
const SCHEMA_122: &str = "
CREATE INDEX IF NOT EXISTS tasks_by_source ON tasks (source);
CREATE INDEX IF NOT EXISTS inbox_closed_pulls ON inbox ('github:' || json_extract(data, '$.repo')
  || '#' || json_extract(data, '$.pull_request')) WHERE type = 'github.pull_request.closed';
PRAGMA user_version = 122;
";

// Routing a message looks up the inbox by pull request or issue, by task and by merge commit.
// Without these each lookup scans every entry. The queries repeat their expressions.
const SCHEMA_123: &str = "
CREATE INDEX IF NOT EXISTS inbox_by_pull ON inbox ('github:' || json_extract(data, '$.repo') || '#'
  || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue')))
  WHERE 'github:' || json_extract(data, '$.repo') || '#'
  || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue')) IS NOT NULL;
CREATE INDEX IF NOT EXISTS inbox_by_issue ON inbox ('linear:' || json_extract(data, '$.issue'))
  WHERE 'linear:' || json_extract(data, '$.issue') IS NOT NULL;
CREATE INDEX IF NOT EXISTS inbox_by_task ON inbox (task) WHERE task IS NOT NULL;
CREATE INDEX IF NOT EXISTS inbox_merges ON inbox (json_extract(data, '$.repo'),
  json_extract(data, '$.merge_commit')) WHERE type = 'github.pull_request.closed';
PRAGMA user_version = 123;
";

// When the last autopilot `off` was made, and when the setting this runner has not read back was, so
// an older `on` read late is dropped. Text dates sort right without their `Z`; one ahead counts as now.
const SCHEMA_124: &str = "
CREATE TABLE IF NOT EXISTS autopilot_times (
  id        INTEGER PRIMARY KEY CHECK (id = 1),
  off       TEXT,
  unread_at TEXT
);
INSERT OR IGNORE INTO autopilot_times (id) VALUES (1);
UPDATE autopilot_times SET off = (
  SELECT max(min(rtrim(time, 'Z'), strftime('%Y-%m-%dT%H:%M:%f', 'now'))) || 'Z' FROM inbox
  WHERE type = 'priory.autopilot.set' AND data = '{}' AND outcome = 'noted');
PRAGMA user_version = 124;
";

// The writes that applied, by the id of the press that sent them: a resend gets the same reply.
const SCHEMA_125: &str = "
CREATE TABLE IF NOT EXISTS calls (
  id      TEXT PRIMARY KEY,
  write   TEXT NOT NULL,
  reply   TEXT NOT NULL,
  created TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 125;
";

// A task that ends withdraws its open asks, whichever path ended it, and states where an ended task
// left one open heal. SQLite cannot widen a CHECK, so the column is swapped for one that takes the
// new reason.
const SCHEMA_126: &str = "
ALTER TABLE asks ADD COLUMN withdrawn_reason_126 TEXT CHECK (withdrawn_reason_126 IN
  ('revived', 'moved-on', 'sibling-fired', 'answered-elsewhere', 'dismissed', 'asked',
   'predecessor-revived', 'task-ended'));
UPDATE asks SET withdrawn_reason_126 = withdrawn_reason;
DROP TRIGGER ask_withdrawn;
ALTER TABLE asks DROP COLUMN withdrawn_reason;
ALTER TABLE asks RENAME COLUMN withdrawn_reason_126 TO withdrawn_reason;
CREATE TRIGGER ask_withdrawn AFTER UPDATE OF withdrawn ON asks
  WHEN NEW.withdrawn IS NOT NULL AND NEW.withdrawn IS NOT OLD.withdrawn BEGIN
  INSERT INTO ask_withdrawals (ask, revision, withdrawn, reason)
    VALUES (NEW.id, NEW.revision, NEW.withdrawn, NEW.withdrawn_reason);
END;
DROP TRIGGER IF EXISTS an_ended_task_withdraws_its_asks;
CREATE TRIGGER an_ended_task_withdraws_its_asks AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('done', 'failed', 'dropped') AND OLD.state IS NOT NEW.state BEGIN
  UPDATE asks SET withdrawn = 1, withdrawn_reason = 'task-ended'
    WHERE task = NEW.id AND answer IS NULL AND withdrawn IS NULL;
END;
UPDATE asks SET withdrawn = 1, withdrawn_reason = 'task-ended'
  WHERE answer IS NULL AND withdrawn IS NULL
  AND task IN (SELECT id FROM tasks WHERE state IN ('done', 'failed', 'dropped'));
PRAGMA user_version = 126;
";

// `say` reads a pull request's state by its resource in any case, as GitHub's owner and name match.
const SCHEMA_127: &str = "
CREATE INDEX IF NOT EXISTS inbox_by_pull_nocase ON inbox (('github:' || json_extract(data, '$.repo')
  || '#' || json_extract(data, '$.pull_request')) COLLATE NOCASE)
  WHERE json_extract(data, '$.pull_request') IS NOT NULL;
PRAGMA user_version = 127;
";

// The commit a cloud run's session started from, which its push must descend from. A table of its
// own, since SQLite has no ADD COLUMN IF NOT EXISTS and a file set back a version migrates again.
const SCHEMA_128: &str = "
CREATE TABLE IF NOT EXISTS cloud_heads (
  run  INTEGER PRIMARY KEY,
  head TEXT NOT NULL
);
PRAGMA user_version = 128;
";

// What each run used, measured from its scope while it lived and its worktree when it ended. A
// table of its own for the same reason as `cloud_heads`. A NULL value was not measured.
const SCHEMA_129: &str = "
CREATE TABLE IF NOT EXISTS run_usage (
  run         INTEGER PRIMARY KEY,
  cpu_usec    INTEGER,
  user_usec   INTEGER,
  system_usec INTEGER,
  memory_peak INTEGER,
  io_read     INTEGER,
  io_write    INTEGER,
  disk        INTEGER,
  measured    TEXT
);
PRAGMA user_version = 129;
";

// The diocese's heartbeats as read from the log: the last one, and the first after the latest gap.
const SCHEMA_130: &str = "
CREATE TABLE IF NOT EXISTS diocese (
  id   INTEGER PRIMARY KEY CHECK (id = 1),
  last INTEGER NOT NULL,
  back INTEGER NOT NULL,
  silent INTEGER
);
PRAGMA user_version = 130;
";

// Each cloud run's grant at the diocese's gateway, by the token's hash only, and the calls it carried.
const SCHEMA_131: &str = "
CREATE TABLE IF NOT EXISTS run_grants (
  run      INTEGER PRIMARY KEY,
  grant_id TEXT NOT NULL UNIQUE,
  hash     TEXT NOT NULL,
  revoked  INTEGER NOT NULL DEFAULT 0,
  reported TEXT,
  wake     INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS run_calls (
  call      TEXT PRIMARY KEY,
  grant_id  TEXT NOT NULL,
  tool      TEXT NOT NULL,
  arguments TEXT NOT NULL,
  reply     TEXT,
  failed    INTEGER
);
PRAGMA user_version = 131;
";

// Each trigger's journal as read from the log: its entries in log order, and the latest put of each
// document. An entry this runner wrote has no `seq` until it reads its own message back; a put it
// wrote waits in `journal_pending`, apart from the version every runner holds. `at` is `written` in
// milliseconds, which `since` compares.
const SCHEMA_132: &str = "
CREATE TABLE IF NOT EXISTS journal_entries (
  id      TEXT PRIMARY KEY,
  trigger TEXT NOT NULL,
  kind    TEXT NOT NULL,
  body    TEXT NOT NULL,
  task    TEXT NOT NULL,
  runner  TEXT,
  written TEXT NOT NULL,
  at      INTEGER NOT NULL,
  seq     INTEGER
);
CREATE INDEX IF NOT EXISTS journal_entries_by_trigger ON journal_entries (trigger, seq);
CREATE TABLE IF NOT EXISTS journal_documents (
  trigger TEXT NOT NULL,
  name    TEXT NOT NULL,
  id      TEXT NOT NULL,
  body    TEXT NOT NULL,
  task    TEXT NOT NULL,
  runner  TEXT,
  written TEXT NOT NULL,
  seq     INTEGER NOT NULL,
  PRIMARY KEY (trigger, name)
);
CREATE TABLE IF NOT EXISTS journal_pending (
  id      TEXT PRIMARY KEY,
  trigger TEXT NOT NULL,
  name    TEXT NOT NULL,
  body    TEXT NOT NULL,
  task    TEXT NOT NULL,
  runner  TEXT,
  written TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS inbox_requests_by_key ON inbox (json_extract(data, '$.key'))
  WHERE type = 'factory.task.requested';
CREATE INDEX IF NOT EXISTS inbox_journal_writes ON inbox (seq)
  WHERE type IN ('priory.journal.appended', 'priory.journal.put');
PRAGMA user_version = 132;
";

// The journal clock, in milliseconds, which pruning by age compares, and the keep each trigger's
// last journal message carried. Both follow from the log alone, so every runner prunes alike.
const SCHEMA_133: &str = "
CREATE TABLE IF NOT EXISTS journal_clock (
  one INTEGER PRIMARY KEY CHECK (one = 1),
  at  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS journal_keeps (
  trigger TEXT PRIMARY KEY,
  keep    TEXT NOT NULL
);
PRAGMA user_version = 133;
";

// The newest watch posting of each other runner: a pull request one of them watches is its own.
const SCHEMA_134: &str = "
CREATE TABLE IF NOT EXISTS postings (
  runner   TEXT NOT NULL,
  resource TEXT NOT NULL,
  time     TEXT NOT NULL,
  PRIMARY KEY (runner, resource)
);
PRAGMA user_version = 134;
";

// A view-only machine notifies for another runner's ask once per revision, and a runner learns
// that the diocese sends ask notifications, so it sends none of its own. A runner mirrors other
// runners' asks too, and notifies for none of them. Tables of their own, for the reason
// `cloud_heads` gives: `view_only` holds a row on a view-only machine, and `diocese_pushes` the
// time of the newest diocese heartbeat that said it sends ask notifications.
const SCHEMA_135: &str = "
CREATE TABLE IF NOT EXISTS view_only (
  id INTEGER PRIMARY KEY CHECK (id = 1)
);
CREATE TABLE IF NOT EXISTS diocese_pushes (
  id   INTEGER PRIMARY KEY CHECK (id = 1),
  last INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS push_a_mirrored_ask AFTER INSERT ON remote_asks
  WHEN json_extract(NEW.data, '$.state') = 'open' AND EXISTS (SELECT 1 FROM view_only)
  AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, revision, state)
    VALUES ('ask', NEW.rowid, json_extract(NEW.data, '$.revision'), 'remote');
END;
CREATE TRIGGER IF NOT EXISTS push_a_mirrored_ask_asked_again AFTER UPDATE OF data ON remote_asks
  WHEN json_extract(NEW.data, '$.state') = 'open'
  AND json_extract(NEW.data, '$.revision') IS NOT json_extract(OLD.data, '$.revision')
  AND EXISTS (SELECT 1 FROM view_only) AND EXISTS (SELECT 1 FROM push_subscriptions) BEGIN
  INSERT INTO push_queue (kind, item, revision, state)
    VALUES ('ask', NEW.rowid, json_extract(NEW.data, '$.revision'), 'remote');
END;
PRAGMA user_version = 135;
";

// The detached checkout a run works in, which an agent's evidence comes from. A table of its own
// for the same reason as `cloud_heads`.
const SCHEMA_136: &str = "
CREATE TABLE IF NOT EXISTS run_checkouts (
  run  INTEGER PRIMARY KEY,
  path TEXT NOT NULL
);
PRAGMA user_version = 136;
";

// The revision of each report its agent wrote last, so a pick refuses only a report rewritten since
// the person read it, and when each task's last pick lands, so a burst of picks wakes its agent once.
const SCHEMA_137: &str = "
CREATE TABLE IF NOT EXISTS report_writes (
  task     INTEGER PRIMARY KEY,
  revision INTEGER NOT NULL
);
INSERT OR REPLACE INTO report_writes (task, revision) SELECT task, revision FROM reports;
CREATE TABLE IF NOT EXISTS pick_windows (
  task  INTEGER PRIMARY KEY,
  until TEXT NOT NULL
);
PRAGMA user_version = 137;
";

// The subject of the commit a cloud run's session pushed without saying it is done, which its
// `cloud_heads` head moved to. A table of its own for the same reason as `cloud_heads`.
// `cloud_firsts` holds the cloud runs live at this upgrade, whose prompt has no done trailer.
const SCHEMA_138: &str = "
CREATE TABLE IF NOT EXISTS cloud_wips (
  run     INTEGER PRIMARY KEY,
  subject TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS cloud_firsts (
  run INTEGER PRIMARY KEY
);
INSERT OR IGNORE INTO cloud_firsts (run)
  SELECT id FROM runs WHERE ended IS NULL AND harness = 'claude-cloud';
PRAGMA user_version = 138;
";

// The prompts `priory attach` woke a task with, and when a client that can type last watched a run
// it woke. Tables of their own for the same reason as `cloud_heads`.
const SCHEMA_139: &str = "
CREATE TABLE IF NOT EXISTS attach_prompts (
  outbox INTEGER PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS run_watches (
  run     INTEGER PRIMARY KEY,
  watched TEXT NOT NULL
);
PRAGMA user_version = 139;
";

// A cloud run's grant names its session, so no run grant holds a token's hash. A rebuild, unlike
// DROP COLUMN, runs again on a table that already lost the column.
const SCHEMA_140: &str = "
CREATE TABLE run_grants_140 (
  run      INTEGER PRIMARY KEY,
  grant_id TEXT NOT NULL UNIQUE,
  revoked  INTEGER NOT NULL DEFAULT 0,
  reported TEXT,
  wake     INTEGER NOT NULL DEFAULT 0
);
INSERT INTO run_grants_140 SELECT run, grant_id, revoked, reported, wake FROM run_grants;
DROP TABLE run_grants;
PRAGMA legacy_alter_table = ON;
ALTER TABLE run_grants_140 RENAME TO run_grants;
PRAGMA legacy_alter_table = OFF;
PRAGMA user_version = 140;
";

// The context gauge: per session, the step its runs last heard, when a compaction of it last
// ended, and the reading of a `Stop` whose result a gate holds; per `/compact` the daemon queued,
// the tokens before it, whether a turn started while it was typed, and whether its record is
// written. Tables of their own, for the reason `cloud_heads` gives.
const SCHEMA_141: &str = "
CREATE TABLE IF NOT EXISTS gauge_sessions (
  session   TEXT PRIMARY KEY,
  warned    INTEGER NOT NULL DEFAULT 0,
  compacted TEXT,
  context   INTEGER,
  model     TEXT
);
CREATE TABLE IF NOT EXISTS gauge_compactions (
  outbox   INTEGER PRIMARY KEY,
  before   INTEGER NOT NULL,
  recorded INTEGER NOT NULL DEFAULT 0,
  interrupted INTEGER NOT NULL DEFAULT 0
);
PRAGMA user_version = 141;
";

// A cloud run's last call through the gateway and its one nudge; the last cloud run whose branches
// a sweep looked at, per task; and the branches a sweep kept, with why.
const SCHEMA_142: &str = "
CREATE TABLE IF NOT EXISTS cloud_nudges (
  run    INTEGER PRIMARY KEY,
  active TEXT,
  nudged TEXT
);
CREATE TABLE IF NOT EXISTS cloud_sweeps (
  task INTEGER PRIMARY KEY,
  run  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS cloud_branches (
  task   INTEGER NOT NULL,
  branch TEXT NOT NULL,
  why    TEXT NOT NULL,
  PRIMARY KEY (task, branch)
);
PRAGMA user_version = 142;
";

// Approval asks open from before a post carried its plan. The owner posts each again at a higher
// version, since a mirror drops an equal one. A mirror takes the plan an older release dropped
// from a post it kept.
const SCHEMA_143: &str = "
UPDATE ask_versions SET version = version + 1
  WHERE posted IS NOT NULL AND ask IN (SELECT asks.id FROM asks JOIN ask_plans ON ask_plans.ask = asks.id
    WHERE asks.answer IS NULL AND asks.withdrawn IS NULL);
UPDATE remote_asks SET data = json_set(data, '$.plan_file', json((SELECT inbox.data -> '$.plan_file'
    FROM inbox WHERE inbox.type = 'priory.ask.posted'
      AND inbox.data ->> '$.runner' = remote_asks.runner AND inbox.data ->> '$.ask' = remote_asks.ask
      AND inbox.data ->> '$.version' = remote_asks.version
      AND json_type(inbox.data, '$.plan_file') = 'object'
    ORDER BY inbox.seq DESC LIMIT 1)))
  WHERE json_type(data, '$.plan_file') IS NULL AND EXISTS (SELECT 1 FROM inbox
    WHERE inbox.type = 'priory.ask.posted'
      AND inbox.data ->> '$.runner' = remote_asks.runner AND inbox.data ->> '$.ask' = remote_asks.ask
      AND inbox.data ->> '$.version' = remote_asks.version
      AND json_type(inbox.data, '$.plan_file') = 'object');
PRAGMA user_version = 143;
";

// A consult from a person, with `priory consult`, has no asking task, run, generation or step.
// `told` keeps the line its asker got: the report under its header, or why none came.
const SCHEMA_144: &str = "
DROP TRIGGER IF EXISTS a_consult_ends_with_its_asker;
CREATE TABLE consults_144 (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  task          INTEGER REFERENCES tasks (id),
  run           INTEGER REFERENCES runs (id),
  generation    INTEGER,
  step          TEXT,
  agent         TEXT NOT NULL,
  investigator  TEXT NOT NULL,
  question      TEXT NOT NULL,
  asked         TEXT NOT NULL,
  deadline      TEXT NOT NULL,
  cap           REAL NOT NULL,
  investigation INTEGER REFERENCES tasks (id),
  sign_in       TEXT,
  outcome       TEXT,
  report        TEXT,
  reported      TEXT,
  cost          REAL,
  told          TEXT
);
INSERT INTO consults_144 (id, task, run, generation, step, agent, investigator, question, asked,
  deadline, cap, investigation, sign_in, outcome, report, reported, cost)
SELECT id, task, run, generation, step, agent, investigator, question, asked, deadline, cap,
  investigation, sign_in, outcome, report, reported, cost FROM consults;
DROP TABLE consults;
ALTER TABLE consults_144 RENAME TO consults;
CREATE UNIQUE INDEX one_open_consult_per_task ON consults (task) WHERE outcome IS NULL;
CREATE INDEX consults_by_investigation ON consults (investigation);
CREATE TRIGGER a_consult_ends_with_its_asker AFTER UPDATE OF state, generation ON tasks
  WHEN NEW.state IN ('done', 'failed', 'dropped') OR NEW.generation IS NOT OLD.generation BEGIN
  UPDATE tasks SET state = 'dropped', reason = 'its consult was withdrawn: task ' || NEW.id || ' is '
      || iif(NEW.generation IS NOT OLD.generation, 'generation ' || NEW.generation, NEW.state)
    WHERE id IN (SELECT investigation FROM consults WHERE task = NEW.id AND outcome IS NULL)
    AND state NOT IN ('done', 'failed', 'dropped');
  UPDATE consults SET outcome = 'withdrawn', reported = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    WHERE task = NEW.id AND outcome IS NULL;
END;
PRAGMA user_version = 144;
";

// A person's comments on lines of the plan an approval ask shows, each on the revision it was
// written on. The quote keeps the lines, since `ask_plans` holds only the latest revision.
const SCHEMA_145: &str = concat!(
    "CREATE TABLE IF NOT EXISTS ask_comments (
  id       INTEGER PRIMARY KEY,
  ask      INTEGER NOT NULL,
  revision INTEGER NOT NULL,
  file     TEXT,
  first    INTEGER NOT NULL,
  last     INTEGER NOT NULL,
  quote    TEXT NOT NULL,
  body     TEXT NOT NULL,
  at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE INDEX IF NOT EXISTS ask_comments_of_ask ON ask_comments (ask, revision);
",
    bumps!("ask_comments"),
    "PRAGMA user_version = 145;
"
);

// The tasks `priory trigger try` requested, which stay staged whatever their trigger file says
// later. A table of its own for the same reason as `cloud_heads`.
const SCHEMA_146: &str = "
CREATE TABLE IF NOT EXISTS staged_tasks (task INTEGER PRIMARY KEY);
PRAGMA user_version = 146;
";

// The reply to each line that came with a call id, so a line sent again after a lost reply, or
// replayed from a spool, gets it instead of a second apply. A reply that is null marks a line taken
// but not answered.
const SCHEMA_147: &str = "
CREATE TABLE IF NOT EXISTS replies (
  call  TEXT PRIMARY KEY,
  reply TEXT,
  taken TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 147;
";

// A workflow's `wake_band`, recorded at each factory load, and the own band of a task a wake
// raised to it. Tables of their own for the same reason as `cloud_heads`. The task returns to its
// own band when it next sleeps or ends, and takes its place there by queue order.
const SCHEMA_148: &str = "
CREATE TABLE IF NOT EXISTS wake_bands (
  workflow TEXT PRIMARY KEY,
  band     TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS woken (
  task INTEGER PRIMARY KEY,
  band TEXT
);
CREATE TRIGGER IF NOT EXISTS woken_band_ends AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('asleep', 'done', 'failed', 'dropped')
  AND EXISTS (SELECT 1 FROM woken WHERE task = NEW.id)
BEGIN
  UPDATE tasks SET band = (SELECT band FROM woken WHERE task = NEW.id), position = NULL
    WHERE id = NEW.id;
  DELETE FROM woken WHERE task = NEW.id;
END;
PRAGMA user_version = 148;
";

// The tasks a lifted hold or a revive made ready again, with the last run each had then. A pause
// holds such a task until a run after `after` starts. A table of its own for the same reason as
// `cloud_heads`.
const SCHEMA_149: &str = "
CREATE TABLE IF NOT EXISTS restarted (
  task  INTEGER PRIMARY KEY,
  after INTEGER NOT NULL
);
PRAGMA user_version = 149;
";

// The text of each person's `say` a queued prompt carries, apart from what other prompts merged
// into it, so a new generation reads only the say. A table of its own for the same reason as
// `cloud_heads`.
const SCHEMA_150: &str = "
CREATE TABLE IF NOT EXISTS says (
  outbox INTEGER PRIMARY KEY,
  said   TEXT NOT NULL
);
PRAGMA user_version = 150;
";

// The hold each runner last published for a key's task, read from the log, and the one this runner
// sent for its own task, so a runner given a held task holds it as its old runner did. A table of its
// own for the same reason as `cloud_heads`. A null `spec` is no open hold.
const SCHEMA_151: &str = "
CREATE TABLE IF NOT EXISTS claim_holds (
  key       TEXT PRIMARY KEY,
  runner    TEXT,
  spec      TEXT,
  published TEXT
);
PRAGMA user_version = 151;
";

// When a task last changed for a person's eyes: a new task, step or state. A wake, a run or a
// preemption only moves it among asleep, ready and running, which leaves it. `task_visits` holds
// each person's visit to one task, which clears its changed mark until the next change. Tables of
// their own for the same reason as `cloud_heads`.
const SCHEMA_152: &str = concat!(
    "CREATE TABLE IF NOT EXISTS task_touches (
  task    INTEGER PRIMARY KEY,
  touched TEXT NOT NULL
);
INSERT OR IGNORE INTO task_touches SELECT id, changed FROM tasks WHERE changed IS NOT NULL;
CREATE TRIGGER IF NOT EXISTS task_touched_insert AFTER INSERT ON tasks
BEGIN
  INSERT OR REPLACE INTO task_touches VALUES (NEW.id, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS task_touched AFTER UPDATE OF state, step ON tasks
  WHEN NEW.step IS NOT OLD.step OR (NEW.state IS NOT OLD.state
    AND NOT (OLD.state IN ('asleep', 'ready', 'running')
      AND NEW.state IN ('asleep', 'ready', 'running')))
BEGIN
  INSERT OR REPLACE INTO task_touches VALUES (NEW.id, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));
END;
CREATE TABLE IF NOT EXISTS task_visits (
  person TEXT NOT NULL,
  task   INTEGER NOT NULL,
  seen   TEXT NOT NULL,
  PRIMARY KEY (person, task)
);
",
    bumps!("task_visits"),
    "PRAGMA user_version = 152;
"
);

// Keys each intake source's health by the machine whose intake polled it, so two intakes on one
// log no longer overwrite each other's row. Rows from before it record under the host `?`.
const SCHEMA_153: &str = "CREATE TABLE intake_hosts (
  host          TEXT NOT NULL,
  source        TEXT NOT NULL,
  polled        TEXT NOT NULL,
  error         TEXT,
  failing_since TEXT,
  report        INTEGER,
  PRIMARY KEY (host, source)
);
INSERT INTO intake_hosts SELECT '?', source, polled, error, failing_since, report FROM intake_sources;
DROP TABLE intake_sources;
ALTER TABLE intake_hosts RENAME TO intake_sources;
CREATE TRIGGER revision_intake_sources_insert AFTER INSERT ON intake_sources
  BEGIN UPDATE revision SET value = value + 1; END;
CREATE TRIGGER revision_intake_sources_error AFTER UPDATE OF error ON intake_sources
  WHEN NEW.error IS NOT OLD.error BEGIN UPDATE revision SET value = value + 1; END;
CREATE TRIGGER revision_intake_sources_delete AFTER DELETE ON intake_sources
  BEGIN UPDATE revision SET value = value + 1; END;
PRAGMA user_version = 153;
";

// Keep busy: the items each pool holds, the picks not routed or started yet, and a person's
// unskips, each of which lifts the skip of the drops up to its task.
const SCHEMA_154: &str = "CREATE TABLE IF NOT EXISTS pool_items (
  pool         TEXT NOT NULL,
  key          TEXT NOT NULL,
  id           TEXT NOT NULL,
  request      TEXT NOT NULL,
  title        TEXT,
  url          TEXT,
  zone         TEXT NOT NULL,
  entered      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  pull_request TEXT,
  checked      TEXT,
  PRIMARY KEY (pool, key)
);
CREATE TABLE IF NOT EXISTS pool_picks (
  id     TEXT PRIMARY KEY,
  pool   TEXT NOT NULL,
  key    TEXT NOT NULL,
  picked TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  routed INTEGER NOT NULL DEFAULT 0,
  task   INTEGER
);
CREATE TABLE IF NOT EXISTS pool_unskips (
  key  TEXT NOT NULL,
  task INTEGER NOT NULL,
  at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 154;
";

// Keep busy: the zone a green item is picked in once the picker read who set its label, or when
// that read last failed, for the request that filled the item.
const SCHEMA_155: &str = "CREATE TABLE IF NOT EXISTS pool_reads (
  pool   TEXT NOT NULL,
  key    TEXT NOT NULL,
  id     TEXT NOT NULL,
  zone   TEXT,
  failed TEXT,
  PRIMARY KEY (pool, key)
);
PRAGMA user_version = 155;
";

// The `result` tool looks up the pull request whose head an inbox event carried a commit as. Without
// this it scans every entry inside the write transaction. `tools::other_pull_request_of_head` repeats
// the expression.
const SCHEMA_156: &str = "
CREATE INDEX IF NOT EXISTS inbox_by_head ON inbox (json_extract(data, '$.head_sha'))
  WHERE json_extract(data, '$.head_sha') IS NOT NULL;
PRAGMA user_version = 156;
";

// Keep busy: the zone each picked item had, so a drop holds only until its zone changes. A table of
// its own for the same reason as `cloud_heads`.
const SCHEMA_157: &str = "CREATE TABLE IF NOT EXISTS pool_pick_zones (
  pick TEXT PRIMARY KEY,
  zone TEXT NOT NULL
);
PRAGMA user_version = 157;
";

// Keep busy: the items a person skipped, the pools a person turned off, and the picker's last pass,
// which the desk's `keep_busy` line reads. `pool_status` holds one row.
const SCHEMA_158: &str = "CREATE TABLE IF NOT EXISTS pool_skips (
  key   TEXT PRIMARY KEY,
  until TEXT
);
CREATE TABLE IF NOT EXISTS pool_off (
  name TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS pool_status (
  id   INTEGER PRIMARY KEY CHECK (id = 1),
  data TEXT NOT NULL,
  at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
PRAGMA user_version = 158;
";

// Keep busy: each picked request read from the log, in log order. The picks of a shared pool are
// its claims: the first pick of an item wins, `landed` once its picker's claim of the key is read,
// and `released` once a release is read. The last 20 picks set the weighted pools' order. The index
// keeps the scan for unlanded picks short: the rows stay, since a re-pick's id counts the releases.
const SCHEMA_159: &str = "CREATE TABLE IF NOT EXISTS pool_claims (
  id       TEXT PRIMARY KEY,
  pool     TEXT NOT NULL,
  key      TEXT NOT NULL,
  item     TEXT,
  runner   TEXT,
  at       INTEGER NOT NULL,
  landed   INTEGER NOT NULL DEFAULT 0,
  released INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS pool_claims_unlanded ON pool_claims (runner)
  WHERE landed = 0 AND released = 0;
PRAGMA user_version = 159;
";

// Keep busy: the weights' window reads the latest picks of a few pools, which the index finds
// without a scan of every claim.
const SCHEMA_160: &str = "CREATE INDEX IF NOT EXISTS pool_claims_by_pool ON pool_claims (pool);
PRAGMA user_version = 160;
";

// The journal clock's first value is bounded by the latest task request: `apply` replays the clock
// under that rule, so a runner that upgrades holds the clock a runner reading the log anew would.
const SCHEMA_161: &str = "PRAGMA user_version = 161;
";

// A pause can end by itself at `until`, an RFC 3339 UTC time to the second. A side table, unlike
// ADD COLUMN, runs again on a file the upgrade tests set back to an older version. Its `since`
// names the pause it ends, so an end an older release left behind ends no later pause.
const SCHEMA_162: &str = concat!(
    "CREATE TABLE IF NOT EXISTS pause_ends (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  since TEXT NOT NULL,
  until TEXT NOT NULL
);
",
    bumps!("pause_ends"),
    "PRAGMA user_version = 162;
"
);

// The plan approvals a person answered with an instruction, which sent the task back to its
// grading step. A side table, so the upgrade tests can migrate it again.
const SCHEMA_163: &str = concat!(
    "CREATE TABLE IF NOT EXISTS redirects (
  ask INTEGER PRIMARY KEY
);
",
    bumps!("redirects"),
    "PRAGMA user_version = 163;
"
);

// The confidence and rationale a grading result states, the asks the daemon sent to a person as an
// audit sample instead of answering them, and each trigger and level's current block of samples. Side tables, so the upgrade tests can migrate them
// again.
const SCHEMA_164: &str = concat!(
    "CREATE TABLE IF NOT EXISTS result_confidence (
  run        INTEGER PRIMARY KEY,
  confidence TEXT NOT NULL CHECK (confidence IN ('high', 'medium', 'low')),
  rationale  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS audits (
  ask INTEGER PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS audit_blocks (
  trigger TEXT NOT NULL,
  level   TEXT NOT NULL,
  seen    INTEGER NOT NULL,
  pick    INTEGER NOT NULL,
  PRIMARY KEY (trigger, level)
);
",
    bumps!("audits"),
    "PRAGMA user_version = 164;
"
);

// The runs that heard their budget notice, so a daemon restart does not send it again. A side
// table, so the upgrade tests can migrate it again.
const SCHEMA_165: &str = "
CREATE TABLE IF NOT EXISTS notices (
  run INTEGER PRIMARY KEY
);
PRAGMA user_version = 165;
";

// The kept runs: a run of a step with `keep` that ended asleep while its agent process stays, at
// most one per task. A side table, so the upgrade tests can migrate it again.
const SCHEMA_166: &str = concat!(
    "CREATE TABLE IF NOT EXISTS kept_runs (
  run  INTEGER PRIMARY KEY,
  task INTEGER NOT NULL UNIQUE,
  kept TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
",
    bumps!("kept_runs"),
    "PRAGMA user_version = 166;
"
);

// Each time a task stops as `failed` or `blocked`, so `priory patterns find` sees a stop that a
// resume ended before it ran. A reason written after the stop fills an empty one, and a reason
// changed later, such as an appended note, keeps the stop's first reason, so a task counts once per
// stop. It fills itself once from the tasks stopped now, at their `changed`, so the first `find`
// after it sees what it saw before.
const SCHEMA_167: &str = "CREATE TABLE IF NOT EXISTS task_stops (
  seq        INTEGER PRIMARY KEY AUTOINCREMENT,
  task       INTEGER NOT NULL,
  generation INTEGER NOT NULL,
  workflow   TEXT NOT NULL,
  step       TEXT NOT NULL,
  state      TEXT NOT NULL,
  reason     TEXT,
  stopped    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS task_stops_by_time ON task_stops (stopped);
INSERT INTO task_stops (task, generation, workflow, step, state, reason, stopped)
  SELECT id, generation, workflow, step, state, reason,
    coalesce(changed, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
  FROM tasks WHERE state IN ('failed', 'blocked')
    AND NOT EXISTS (SELECT 1 FROM task_stops WHERE task_stops.task = tasks.id
      AND task_stops.generation = tasks.generation);
CREATE TRIGGER IF NOT EXISTS task_stopped AFTER UPDATE OF state ON tasks
  WHEN NEW.state IN ('failed', 'blocked') AND NEW.state IS NOT OLD.state
BEGIN
  INSERT INTO task_stops (task, generation, workflow, step, state, reason, stopped)
    VALUES (NEW.id, NEW.generation, NEW.workflow, NEW.step, NEW.state, NEW.reason,
      strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS task_stop_reason AFTER UPDATE OF reason ON tasks
  WHEN NEW.state IN ('failed', 'blocked') AND NEW.state IS OLD.state AND OLD.reason IS NULL
BEGIN
  UPDATE task_stops SET reason = NEW.reason
    WHERE seq = (SELECT max(seq) FROM task_stops WHERE task = NEW.id) AND reason IS NULL;
END;
PRAGMA user_version = 167;
";

// The factory's `[patterns] least`, so the desk and `priory patterns` read it without the factory.
const SCHEMA_168: &str = concat!(
    "CREATE TABLE IF NOT EXISTS pattern_least (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  least INTEGER NOT NULL
);
",
    bumps!("pattern_least"),
    "PRAGMA user_version = 168;
"
);

// The checks gates that wait for their base branch, which fails the same checks, to turn green.
// A side table, so the upgrade tests can migrate it again.
const SCHEMA_169: &str = concat!(
    "CREATE TABLE IF NOT EXISTS parked_gates (
  wait   INTEGER PRIMARY KEY,
  repo   TEXT NOT NULL,
  branch TEXT NOT NULL,
  checks TEXT NOT NULL,
  since  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
",
    bumps!("parked_gates"),
    "PRAGMA user_version = 169;
"
);

/// Each lane's `weight` from `lanes.toml`, a row only when set, the index trigger turns read, and
/// each hold row `priory hold --lane` wrote, which only `priory release --lane` releases.
/// `lane_holds.hold` has no foreign key, so a release before 170 meets no new constraint on `holds`.
const SCHEMA_170: &str = "
CREATE TABLE IF NOT EXISTS lane_weights (
  lane   TEXT PRIMARY KEY,
  weight INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS lane_holds (
  hold INTEGER PRIMARY KEY,
  lane TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS tasks_by_trigger ON tasks (band, trigger);
PRAGMA user_version = 170;
";

// An agent's reply under a comment on a plan, from its next result. Each comment or removal sent to
// another runner's ask is kept with what that runner made of it. A new or removed comment raises its
// ask's version in code, not in a trigger: a trigger on `ask_comments` would change an older
// release's writes.
const SCHEMA_171: &str = concat!(
    "CREATE TABLE IF NOT EXISTS ask_comment_replies (
  comment INTEGER PRIMARY KEY,
  run     INTEGER NOT NULL,
  reply   TEXT NOT NULL,
  at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);
CREATE TABLE IF NOT EXISTS remote_comment_submissions (
  submission TEXT PRIMARY KEY,
  runner     TEXT NOT NULL,
  ask        INTEGER NOT NULL,
  revision   INTEGER,
  verb       TEXT NOT NULL CHECK (verb IN ('comment', 'uncomment')),
  comment    INTEGER,
  file       TEXT,
  first      INTEGER,
  last       INTEGER,
  body       TEXT,
  sent       TEXT NOT NULL,
  outcome    TEXT CHECK (outcome IN ('commented', 'uncommented', 'refused')),
  why        TEXT,
  applied    TEXT
);
CREATE INDEX IF NOT EXISTS remote_comment_submissions_by_ask
  ON remote_comment_submissions (runner, ask);
",
    bumps!("ask_comment_replies", "remote_comment_submissions"),
    "PRAGMA user_version = 171;
"
);

// For each memory name, the last accept whose file the kit or the memories repository's history
// held: candidates of the name up to it no longer override that repository's file.
const SCHEMA_172: &str = concat!(
    "CREATE TABLE IF NOT EXISTS memory_takeovers (
  name     TEXT PRIMARY KEY,
  accepted INTEGER NOT NULL
);
",
    bumps!("memory_takeovers"),
    "PRAGMA user_version = 172;
"
);

// The OTLP batch in flight to each endpoint, up to its fixed cursors, and how many of its sends
// started with no end the daemon saw. A side table, so the upgrade tests can migrate it again.
const SCHEMA_173: &str = "
CREATE TABLE IF NOT EXISTS export_sends (
  endpoint TEXT PRIMARY KEY,
  seq      INTEGER NOT NULL,
  ended    INTEGER NOT NULL,
  attempts INTEGER NOT NULL
);
PRAGMA user_version = 173;
";

// Who acknowledged each desk item, and when: `mark` is the occurrence it was, so an item that
// ends and comes back is unacknowledged again.
const SCHEMA_174: &str = concat!(
    "CREATE TABLE IF NOT EXISTS acks (
  kind TEXT NOT NULL,
  item TEXT NOT NULL,
  mark TEXT NOT NULL,
  by   TEXT NOT NULL,
  at   TEXT NOT NULL,
  PRIMARY KEY (kind, item)
);
",
    bumps!("acks"),
    "PRAGMA user_version = 174;
"
);

// `tasks.changed` has one-second resolution, so a task that fails again inside the second of its
// acknowledgement would keep it. Each task's count of state changes joins its desk mark instead.
const SCHEMA_175: &str = "
CREATE TABLE IF NOT EXISTS task_state_changes (
  task    INTEGER PRIMARY KEY,
  changes INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS task_state_counted AFTER UPDATE OF state ON tasks
  WHEN NEW.state IS NOT OLD.state BEGIN
  INSERT INTO task_state_changes (task, changes) VALUES (NEW.id, 1)
    ON CONFLICT (task) DO UPDATE SET changes = changes + 1;
END;
PRAGMA user_version = 175;
";

// The runbooks read each pull request's events by `subject`. Without an index each read builds a
// throwaway one from a scan of the whole inbox.
const SCHEMA_176: &str = "
CREATE INDEX IF NOT EXISTS inbox_by_subject ON inbox (subject, seq);
PRAGMA user_version = 176;
";

// When the open stall's desk row turned an alarm, and the push row it queued: only that row
// sends, so the row `push_a_stall` still queues at the stall's start sends nothing. An open stall
// already 5 minutes old counts as alarmed, with its push still queued if any, so an upgrade
// neither sends its push again nor loses it.
const SCHEMA_177: &str = concat!(
    "CREATE TABLE IF NOT EXISTS stall_alarms (
  stall INTEGER PRIMARY KEY,
  at    TEXT NOT NULL,
  row   INTEGER
);
INSERT INTO stall_alarms (stall, at, row)
  SELECT id, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), (SELECT max(push_queue.id) FROM push_queue
    WHERE push_queue.state = 'stall' AND push_queue.item = stalls.id) FROM stalls
  WHERE ended IS NULL AND since <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-5 minutes')
    AND NOT EXISTS (SELECT 1 FROM stall_alarms WHERE stall_alarms.stall = stalls.id);
",
    bumps!("stall_alarms"),
    "PRAGMA user_version = 177;
"
);

// Each desk item the daemon would tell again: the occurrence it saw, how often it repeated and
// when it last told or first saw it. And the end of the person's quiet, kept after it passes so
// each unacknowledged alarm repeats once when it ends.
const SCHEMA_178: &str = concat!(
    "CREATE TABLE IF NOT EXISTS repeats (
  kind  TEXT NOT NULL,
  item  TEXT NOT NULL,
  mark  TEXT NOT NULL,
  count INTEGER NOT NULL,
  at    TEXT NOT NULL,
  PRIMARY KEY (kind, item)
);
CREATE TABLE IF NOT EXISTS quiet (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  since TEXT NOT NULL,
  until TEXT NOT NULL
);
",
    bumps!("quiet"),
    "PRAGMA user_version = 178;
"
);

// The hold conditions the overlap check placed, with the earlier task each one waits on, so its
// sweep never touches a hold a person or an agent placed. A side table, so the upgrade tests can
// migrate it again. Open holds from before it are taken only in the exact shape the check writes.
const SCHEMA_179: &str = "
CREATE TABLE IF NOT EXISTS overlap_holds (
  hold  INTEGER PRIMARY KEY,
  other INTEGER NOT NULL
);
INSERT INTO overlap_holds (hold, other)
SELECT holds.id, tasks.id FROM holds JOIN tasks
  ON tasks.id = CAST(substr(holds.reason, 15, instr(substr(holds.reason, 15), ' ') - 1) AS INTEGER)
WHERE holds.released IS NULL AND holds.reason LIKE 'overlaps task % on %'
  AND holds.until IS NULL AND holds.ask IS NULL
  AND ((holds.kind = 'task' AND holds.target = tasks.id)
    OR (holds.kind = 'merge' AND holds.if_closed = 'release'))
  AND holds.id NOT IN (SELECT hold FROM overlap_holds);
PRAGMA user_version = 179;
";

// The OTLP export looks up a step's consults by task, generation and step.
const SCHEMA_180: &str = "
CREATE INDEX IF NOT EXISTS consults_by_step ON consults (task, generation, step);
PRAGMA user_version = 180;
";

// The fresh consult whose report a consult reused, asked again within the hour about the same
// subject (docs/daemon/tools.md#a-report-asked-again). A side table, so the upgrade tests can
// migrate it again.
const SCHEMA_181: &str = concat!(
    "CREATE TABLE IF NOT EXISTS consult_reuses (
  consult INTEGER PRIMARY KEY,
  source  INTEGER NOT NULL
);
",
    bumps!("consult_reuses"),
    "PRAGMA user_version = 181;
"
);

// The tasks keep-busy picked, which alone it re-reads before each step: a person's own request
// may carry a `pool` label. Tasks picked before it come from `pool_picks`.
const SCHEMA_182: &str = "
CREATE TABLE IF NOT EXISTS picked_tasks (task INTEGER PRIMARY KEY);
INSERT INTO picked_tasks (task) SELECT DISTINCT task FROM pool_picks
WHERE task IS NOT NULL AND task NOT IN (SELECT task FROM picked_tasks);
PRAGMA user_version = 182;
";

// Each time a lane or a batch reached its review limit, until its count dropped below it, and when
// the desk first showed it as held too long (docs/daemon/runs.md#review-limit). A side table, so
// the upgrade tests can migrate it again.
const SCHEMA_183: &str = concat!(
    "CREATE TABLE IF NOT EXISTS review_limits (
  id       INTEGER PRIMARY KEY,
  scope    TEXT NOT NULL,
  lane     TEXT,
  batch    INTEGER,
  reached  TEXT NOT NULL,
  noticed  TEXT,
  dropped  TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS review_limits_open ON review_limits (scope)
WHERE dropped IS NULL;
CREATE INDEX IF NOT EXISTS pull_requests_open ON pull_requests (task) WHERE state = 'open';
",
    bumps!("review_limits"),
    "PRAGMA user_version = 183;
"
);

// Each repository an intake's GitHub poll fetched, by host, and while its fetch fails, its error
// and since when. A poll writes `polled` every minute, so only a new row or a changed error bumps
// the revision.
const SCHEMA_184: &str = "CREATE TABLE IF NOT EXISTS intake_repos (
  host          TEXT NOT NULL,
  repo          TEXT NOT NULL,
  polled        TEXT NOT NULL,
  error         TEXT,
  failing_since TEXT,
  PRIMARY KEY (host, repo)
);
CREATE TRIGGER IF NOT EXISTS revision_intake_repos_insert AFTER INSERT ON intake_repos
  BEGIN UPDATE revision SET value = value + 1; END;
CREATE TRIGGER IF NOT EXISTS revision_intake_repos_error AFTER UPDATE OF error ON intake_repos
  WHEN NEW.error IS NOT OLD.error BEGIN UPDATE revision SET value = value + 1; END;
CREATE TRIGGER IF NOT EXISTS revision_intake_repos_delete AFTER DELETE ON intake_repos
  BEGIN UPDATE revision SET value = value + 1; END;
PRAGMA user_version = 184;
";

// The human steps whose asks only a person answers, as `explain::undelegable` says and the daemon
// last recorded them, so the desk keeps those asks out of an aggregate without the factory.
const SCHEMA_185: &str = concat!(
    "CREATE TABLE IF NOT EXISTS undelegable_asks (
  workflow TEXT NOT NULL,
  step     TEXT NOT NULL,
  why      TEXT NOT NULL,
  PRIMARY KEY (workflow, step)
);
",
    bumps!("undelegable_asks"),
    "PRAGMA user_version = 185;
"
);

// The asks the daemon would answer by `auto_answer` while the asks decision model weighs them.
// The desk and the push leave each out until the model's outcome is stored.
const SCHEMA_186: &str = concat!(
    "CREATE TABLE IF NOT EXISTS ask_weighs (
  ask      INTEGER PRIMARY KEY,
  revision INTEGER NOT NULL
);
",
    bumps!("ask_weighs"),
    "PRAGMA user_version = 186;
"
);

// The keys a person holds by `priory claim`, from the log: who and until when. A row whose time
// passed holds nothing, so a claim lapses with no write.
const SCHEMA_187: &str = concat!(
    "CREATE TABLE IF NOT EXISTS person_claims (
  key     TEXT PRIMARY KEY,
  by      TEXT NOT NULL,
  until   TEXT NOT NULL,
  session TEXT
);
",
    bumps!("person_claims"),
    "PRAGMA user_version = 187;
"
);

// The steps a person's written answer involves, as the daemon last recorded them from the factory,
// so a listing says whether an ask takes one without the factory. `asks` is `redirect` for a plan
// gate, `back` for a human step; `reads` marks a model step that reads a written answer. The index
// lets the listing find a task's last end without a scan of `task_ends` per ask.
const SCHEMA_188: &str = concat!(
    "CREATE TABLE IF NOT EXISTS written_steps (
  workflow TEXT NOT NULL,
  step     TEXT NOT NULL,
  asks     TEXT CHECK (asks IN ('redirect', 'back')),
  reads    INTEGER NOT NULL,
  PRIMARY KEY (workflow, step)
);
CREATE INDEX IF NOT EXISTS task_ends_of_task ON task_ends (task);
",
    bumps!("written_steps"),
    "PRAGMA user_version = 188;
"
);

// The run session that owns each memory grant, read from the process that acquired it. A grant
// with no row is a person's. A side table, unlike ADD COLUMN, runs again on a file the upgrade tests
// set back. A grant held across the upgrade takes the session of its task's newest run.
const SCHEMA_189: &str = "CREATE TABLE IF NOT EXISTS grant_owners (
  grant_id INTEGER PRIMARY KEY,
  session  TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS grant_owners_end AFTER DELETE ON grants
BEGIN DELETE FROM grant_owners WHERE grant_id = old.id; END;
INSERT OR IGNORE INTO grant_owners (grant_id, session)
SELECT id, (SELECT session FROM runs WHERE runs.task = grants.task ORDER BY runs.id DESC LIMIT 1)
FROM grants WHERE EXISTS (SELECT 1 FROM runs WHERE runs.task = grants.task);
PRAGMA user_version = 189;
";

/// Each schema change in order: a file at version `n` applies those from index `n` on.
const MIGRATIONS: [&str; VERSION as usize] = [
    SCHEMA, SCHEMA_2, SCHEMA_3, SCHEMA_4, SCHEMA_5, SCHEMA_6, SCHEMA_7, SCHEMA_8, SCHEMA_9,
    SCHEMA_10, SCHEMA_11, SCHEMA_12, SCHEMA_13, SCHEMA_14, SCHEMA_15, SCHEMA_16, SCHEMA_17,
    SCHEMA_18, SCHEMA_19, SCHEMA_20, SCHEMA_21, SCHEMA_22, SCHEMA_23, SCHEMA_24, SCHEMA_25,
    SCHEMA_26, SCHEMA_27, SCHEMA_28, SCHEMA_29, SCHEMA_30, SCHEMA_31, SCHEMA_32, SCHEMA_33,
    SCHEMA_34, SCHEMA_35, SCHEMA_36, SCHEMA_37, SCHEMA_38, SCHEMA_39, SCHEMA_40, SCHEMA_41,
    SCHEMA_42, SCHEMA_43, SCHEMA_44, SCHEMA_45, SCHEMA_46, SCHEMA_47, SCHEMA_48, SCHEMA_49,
    SCHEMA_50, SCHEMA_51, SCHEMA_52, SCHEMA_53, SCHEMA_54, SCHEMA_55, SCHEMA_56, SCHEMA_57,
    SCHEMA_58, SCHEMA_59, SCHEMA_60, SCHEMA_61, SCHEMA_62, SCHEMA_63, SCHEMA_64, SCHEMA_65,
    SCHEMA_66, SCHEMA_67, SCHEMA_68, SCHEMA_69, SCHEMA_70, SCHEMA_71, SCHEMA_72, SCHEMA_73,
    SCHEMA_74, SCHEMA_75, SCHEMA_76, SCHEMA_77, SCHEMA_78, SCHEMA_79, SCHEMA_80, SCHEMA_81,
    SCHEMA_82, SCHEMA_83, SCHEMA_84, SCHEMA_85, SCHEMA_86, SCHEMA_87, SCHEMA_88, SCHEMA_89,
    SCHEMA_90, SCHEMA_91, SCHEMA_92, SCHEMA_93, SCHEMA_94, SCHEMA_95, SCHEMA_96, SCHEMA_97,
    SCHEMA_98, SCHEMA_99, SCHEMA_100, SCHEMA_101, SCHEMA_102, SCHEMA_103, SCHEMA_104, SCHEMA_105,
    SCHEMA_106, SCHEMA_107, SCHEMA_108, SCHEMA_109, SCHEMA_110, SCHEMA_111, SCHEMA_112, SCHEMA_113,
    SCHEMA_114, SCHEMA_115, SCHEMA_116, SCHEMA_117, SCHEMA_118, SCHEMA_119, SCHEMA_120, SCHEMA_121,
    SCHEMA_122, SCHEMA_123, SCHEMA_124, SCHEMA_125, SCHEMA_126, SCHEMA_127, SCHEMA_128, SCHEMA_129,
    SCHEMA_130, SCHEMA_131, SCHEMA_132, SCHEMA_133, SCHEMA_134, SCHEMA_135, SCHEMA_136, SCHEMA_137,
    SCHEMA_138, SCHEMA_139, SCHEMA_140, SCHEMA_141, SCHEMA_142, SCHEMA_143, SCHEMA_144, SCHEMA_145,
    SCHEMA_146, SCHEMA_147, SCHEMA_148, SCHEMA_149, SCHEMA_150, SCHEMA_151, SCHEMA_152, SCHEMA_153,
    SCHEMA_154, SCHEMA_155, SCHEMA_156, SCHEMA_157, SCHEMA_158, SCHEMA_159, SCHEMA_160, SCHEMA_161,
    SCHEMA_162, SCHEMA_163, SCHEMA_164, SCHEMA_165, SCHEMA_166, SCHEMA_167, SCHEMA_168, SCHEMA_169,
    SCHEMA_170, SCHEMA_171, SCHEMA_172, SCHEMA_173, SCHEMA_174, SCHEMA_175, SCHEMA_176, SCHEMA_177,
    SCHEMA_178, SCHEMA_179, SCHEMA_180, SCHEMA_181, SCHEMA_182, SCHEMA_183, SCHEMA_184, SCHEMA_185,
    SCHEMA_186, SCHEMA_187, SCHEMA_188, SCHEMA_189,
];

/// What a migration does to the releases before it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
enum Kind {
    /// It adds tables, indexes, and columns that are null or have a default. The release before it
    /// also understands every value this one writes into the old columns.
    Additive,
    /// Anything else: no release before it may open the file.
    Rebuild,
}

/// The last migration of the releases that know no `Kind`.
const UNDECLARED: usize = 123;

/// The kind of each migration after `UNDECLARED`, in order. One without it does not compile.
const KINDS: [Kind; VERSION as usize - UNDECLARED] = [
    // 124 fills its table from the inbox once: a release before it would not keep it current.
    Kind::Rebuild,
    Kind::Additive,
    // 126 swaps a column of `asks`, and writes a reason no release before it knows.
    Kind::Rebuild,
    Kind::Additive,
    Kind::Additive,
    Kind::Additive,
    // 130, 132, 133 and 134 mirror the log: a release before them would leave them behind.
    Kind::Rebuild,
    Kind::Additive,
    Kind::Rebuild,
    Kind::Rebuild,
    Kind::Rebuild,
    // 135 adds triggers on `remote_asks`, which a release before it writes.
    Kind::Rebuild,
    Kind::Additive,
    // 137 fills `report_writes` from `reports` once: a release before it would not keep it current.
    Kind::Rebuild,
    // 138 fills `cloud_firsts` from `runs` once, so a cloud run a release before it starts is missing.
    Kind::Rebuild,
    // 139 keys `attach_prompts` by outbox id, which a release before it merges and deletes alone.
    Kind::Rebuild,
    // 140 rebuilds `run_grants`.
    Kind::Rebuild,
    Kind::Additive,
    // 142 records the branches a cloud sweep kept, which a release before it would not keep current.
    Kind::Rebuild,
    // 143 rewrites rows of `ask_versions` and `remote_asks`.
    Kind::Rebuild,
    // 144 rebuilds `consults`.
    Kind::Rebuild,
    Kind::Additive,
    // 146 marks a trial task in `staged_tasks`, which a release before it would run as a real one.
    Kind::Rebuild,
    // 147 only adds `replies`, which no release before it reads.
    Kind::Additive,
    // 148 adds a trigger on `tasks`, and a release before it would neither raise a woken task nor
    // end the raise on a move.
    Kind::Rebuild,
    // 149 only adds `restarted`, which no release before it reads.
    Kind::Additive,
    // 150 only adds `says`, which a release before it leaves empty.
    Kind::Additive,
    // 151 only adds `claim_holds`: a release before it gives a held task without its hold, as before.
    Kind::Additive,
    // 152 adds triggers on `tasks` that fill `task_touches`, and fills it once.
    Kind::Rebuild,
    // 153 keys `intake_sources` by host, which a release before it cannot write.
    Kind::Rebuild,
    // 154 only adds the pools' tables, which no release before it reads.
    Kind::Additive,
    // 155 only adds `pool_reads`, which no release before it reads.
    Kind::Additive,
    // 156 only adds an inbox index.
    Kind::Additive,
    // 157 only adds `pool_pick_zones`, which no release before it reads.
    Kind::Additive,
    // 158 only adds the skips, off pools and the picker's status, which no release before it reads.
    Kind::Additive,
    // 159 only adds `pool_claims` and its index, which no release before it reads.
    Kind::Additive,
    // 160 only adds an index on `pool_claims`.
    Kind::Additive,
    // 161 only replays the journal clock's value, which a release before it reads and moves alike,
    // except that it sets a still unset clock with no bound, as before.
    Kind::Additive,
    // 162 only adds `pause_ends`: a release before it keeps the pause until `unpause`.
    Kind::Additive,
    // 163 only adds `redirects`: a release before it shows a redirect as a plain answer.
    Kind::Additive,
    // 164 only adds `result_confidence`, `audits` and `audit_blocks`: a release before it shows an
    // audited ask's confidence.
    Kind::Additive,
    // 165 only adds `notices`: a release before it may send a budget notice again.
    Kind::Additive,
    // 166 only adds `kept_runs`: a release before it reads a kept run as ended, and its start
    // kills the kept process as an ended run's.
    Kind::Additive,
    // 167 only adds `task_stops` and fills it: its triggers live in the file, so a release before
    // it keeps the table current, and they write no table that release reads.
    Kind::Additive,
    // 168 only adds `pattern_least`: a release before it shows a pattern from 2 tasks, as before.
    Kind::Additive,
    // 169 only adds `parked_gates`: a release before it times a parked gate out and asks.
    Kind::Additive,
    // 170 only adds `lane_weights`, `lane_holds` and an index: a release before it orders lanes
    // unweighted, and releases a lane's holds one task at a time.
    Kind::Additive,
    // 171 only adds `ask_comment_replies` and `remote_comment_submissions`.
    Kind::Additive,
    // 172 only adds `memory_takeovers`: a release before it lets accepted candidates override the
    // kit, as before.
    Kind::Additive,
    // 173 only adds `export_sends`: a release before it rebuilds a batch in flight from the
    // cursor, as before.
    Kind::Additive,
    // 174 only adds `acks`: a release before it shows every desk item unacknowledged.
    Kind::Additive,
    // 175 only adds `task_state_changes` and the trigger that counts into it: a release before it
    // keeps an acknowledgement through a refailure inside one second, as before.
    Kind::Additive,
    // 176 only adds the index `inbox_by_subject`.
    Kind::Additive,
    // 177 only adds `stall_alarms`. This release drops the row queued at a stall's start unsent,
    // so a release before it sends a stall's push only from a start row still in the queue: a
    // stall this release already saw may push nothing after a downgrade.
    Kind::Additive,
    // 178 only adds `repeats` and `quiet`: a release before it repeats nothing and ignores quiet.
    Kind::Additive,
    // 179 only adds `overlap_holds`: a release before it places overlap holds without a row there,
    // and this release's sweep leaves such a later hold alone.
    Kind::Additive,
    // 180 only adds the index `consults_by_step`.
    Kind::Additive,
    // 181 only adds `consult_reuses`: a release before it counts a reuse as a fresh report.
    Kind::Additive,
    // 182 only adds `picked_tasks`: a release before it marks no pick, so this release does not
    // re-read the issue of a task that release picked.
    Kind::Additive,
    // 183 only adds `review_limits` and the index `pull_requests_open`: a release before it records
    // no reach and shows no notice.
    Kind::Additive,
    // 184 only adds `intake_repos`: a release before it records no repository's poll.
    Kind::Additive,
    // 185 only adds `undelegable_asks`: a release before it records no step there.
    Kind::Additive,
    // 186 only adds `ask_weighs`: a release before it shows a weighed ask to the person.
    Kind::Additive,
    // 187 only adds `person_claims`: a release before it ignores a person's claim.
    Kind::Additive,
    // 188 only adds `written_steps` and an index on `task_ends`: a release before it lists no
    // `takes_text`.
    Kind::Additive,
    // 189 only adds `grant_owners`: a grant a release before it acquires reads as a person's, and
    // ends with its holder.
    Kind::Additive,
];

/// The oldest schema that opens a file once the migrations `from` to `VERSION` ran on it, when
/// `floor` was the oldest before, or 0 for none.
fn floor_after(from: i64, floor: i64) -> i64 {
    let rebuilt = KINDS.iter().rposition(|kind| *kind == Kind::Rebuild);
    let rebuilt = rebuilt.map_or(UNDECLARED, |at| UNDECLARED + at + 1) as i64;
    match floor {
        _ if from < rebuilt => rebuilt,
        0 => from,
        floor => floor,
    }
}

/// A task's band rank, null for a band the factory no longer has.
macro_rules! rank {
    () => {
        "(SELECT rank FROM bands WHERE bands.name = tasks.band)"
    };
}

/// The rank a queued or ready task starts in under `[queue] age`: one band higher for each `every`
/// it has waited since it entered the queue, down to rank `top`. Null without an age.
macro_rules! aged {
    () => {
        "(SELECT CASE WHEN tasks.state IN ('queued', 'ready') AND bands.rank > aging.top
           THEN max(aging.top, bands.rank - max(0, CAST((julianday('now')
             - julianday(coalesce(tasks.changed, tasks.created))) * 86400 / aging.every AS INTEGER)))
           ELSE bands.rank END
         FROM bands JOIN aging WHERE bands.name = tasks.band)"
    };
}

/// Whether a task starts in a higher band than its own, by `[queue] age`.
macro_rules! moved_up {
    () => {
        concat!("coalesce(", aged!(), " < ", rank!(), ", 0)")
    };
}

/// Whether a task is a lead's or an investigator's that waits to start, which finishes the work of
/// a task that already ran. The triggers are `tools::LEAD_TRIGGER` and `consult::TRIGGER`.
macro_rules! helper {
    () => {
        "(tasks.trigger IN ('priory/lead', 'priory/consult') AND tasks.state IN ('queued', 'ready'))"
    };
}

/// A task's lane's `weight`, 1 when unset.
macro_rules! weight {
    () => {
        "coalesce((SELECT weight FROM lane_weights WHERE lane_weights.lane = tasks.lane), 1)"
    };
}

/// Whether `[queue] fair` orders a task: a queued or ready one that no person ordered.
macro_rules! fairly {
    () => {
        concat!(
            "CASE WHEN (tasks.position IS NULL OR ",
            moved_up!(),
            ") AND tasks.state IN ('queued', 'ready') THEN CASE (SELECT key FROM fairness)"
        )
    };
}

/// A task's place among the queued tasks no person ordered in its band and `$column`.
macro_rules! ahead {
    ($column:literal) => {
        concat!(
            "(SELECT count(*) FROM tasks AS ahead WHERE ahead.band IS tasks.band
    AND ahead.",
            $column,
            " IS tasks.",
            $column,
            " AND ahead.state IN ('queued', 'ready') AND ahead.position IS NULL
    AND coalesce(ahead.slot, ahead.id) < coalesce(tasks.slot, tasks.id))"
        )
    };
}

/// The order the queue starts tasks in: band, then a waiting lead's or investigator's task, then
/// a person's order, then age, where the waiting tasks of a Linear project trade places to follow
/// its milestones. A band the factory no longer has comes after the last one. A task that `[queue] age` moved up starts in the higher
/// band after the tasks a person ordered there. With `[queue] fair`, the tasks a person has not
/// ordered take turns between lanes or triggers before age: the oldest of each first, and among
/// those the one whose last run started longest ago, so one that never ran comes first. A lane of
/// `weight` W takes W turns: its W oldest tasks share a turn, and its run W runs back counts as
/// its last.
pub const START_ORDER: &str = concat!(
    "coalesce(",
    aged!(),
    ", ",
    rank!(),
    ", (SELECT count(*) FROM bands)), NOT ",
    helper!(),
    ", ",
    moved_up!(),
    " OR tasks.position IS NULL, iif(",
    moved_up!(),
    ", NULL, tasks.position),
  ",
    fairly!(),
    " WHEN 'lane' THEN ",
    ahead!("lane"),
    " / ",
    weight!(),
    " WHEN 'trigger' THEN ",
    ahead!("trigger"),
    " END END,
  ",
    fairly!(),
    " WHEN 'lane' THEN (SELECT id FROM (SELECT runs.id, row_number() OVER (ORDER BY runs.id DESC) AS n
      FROM tasks AS served JOIN runs ON runs.task = served.id
      WHERE served.band IS tasks.band AND served.lane IS tasks.lane) WHERE n = ",
    weight!(),
    ")
    WHEN 'trigger' THEN (SELECT max(runs.id) FROM tasks AS served JOIN runs ON runs.task = served.id
      WHERE served.band IS tasks.band AND served.trigger IS tasks.trigger) END END,
  coalesce(tasks.slot, tasks.id), tasks.id"
);

/// The band `[queue] age` moved a queued or ready task up to, null when it starts in its own.
pub const AGED_BAND: &str = concat!(
    "(SELECT name FROM bands WHERE rank = ",
    aged!(),
    " AND ",
    moved_up!(),
    ")"
);

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// To the millisecond, so a wait's catch-up never takes an event of the prompt's second as later.
pub(crate) const CONFIRMED: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

/// Marks the state as a replay's, whose daemon never runs an irreversible step.
pub fn mark_replay(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        &format!("INSERT OR IGNORE INTO replay (id, started) VALUES (1, {NOW})"),
        [],
    )
    .map(drop)
}

/// Whether the state is a replay's.
pub(crate) fn replaying(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM replay)", [], |row| row.get(0))
}

/// Stores `base` as the commit the task started from, unless it already has one. An `.envrc` is
/// checked against it only when `vouched`: read with `trust_worktrees` on, outside the clone.
pub(crate) fn set_base(
    db: &Connection,
    task: i64,
    base: Option<&str>,
    vouched: bool,
) -> rusqlite::Result<()> {
    if let Some(base) = base {
        if vouched {
            db.execute(
                "INSERT INTO envrc_bases (task, sha)
                 SELECT id, ?2 FROM tasks WHERE id = ?1 AND base_sha IS NULL",
                rusqlite::params![task, base],
            )?;
        }
        db.execute(
            "UPDATE tasks SET base_sha = ?2 WHERE id = ?1 AND base_sha IS NULL",
            rusqlite::params![task, base],
        )?;
    }
    Ok(())
}

/// The commit that the bottom of `task`'s stack started from, or `task` itself when it stacks on
/// none, if it vouches for an `.envrc`. A stacked task's own base is another agent's branch.
pub(crate) fn root_base(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "WITH RECURSIVE below (id) AS (
           SELECT ?1
           UNION SELECT tasks.base_task FROM tasks JOIN below ON tasks.id = below.id
             WHERE tasks.base_task IS NOT NULL)
         SELECT sha FROM tasks JOIN below ON tasks.id = below.id
           JOIN envrc_bases ON envrc_bases.task = tasks.id WHERE base_task IS NULL",
        [task],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

/// Bumps the revision when a task ended over a day ago left the queue's `ended` list since the
/// last call at `since`, which no write marks. The first call only notes the time.
pub(crate) fn age_queue(db: &Connection, since: &mut Option<String>) -> rusqlite::Result<()> {
    let now: String = db.query_row(&format!("SELECT {NOW}"), [], |row| row.get(0))?;
    if let Some(since) = since {
        db.execute(
            "UPDATE revision SET value = value + 1 WHERE EXISTS (SELECT 1 FROM tasks
               WHERE state IN ('done', 'failed', 'dropped')
                 AND changed < strftime('%Y-%m-%dT%H:%M:%SZ', ?2, '-1 day')
                 AND changed >= strftime('%Y-%m-%dT%H:%M:%SZ', ?1, '-1 day'))",
            params![*since, now],
        )?;
    }
    *since = Some(now);
    Ok(())
}

pub(crate) struct Task {
    pub id: i64,
}

/// Opens the state file `PRIORY_DB`, creating its schema in a new file. A file of an older schema
/// waits for the daemon to migrate it.
pub fn open() -> Result<Connection, String> {
    priory_runtime::upgrade::barrier()?;
    open_at(&path()?)
}

/// Opens the state file `PRIORY_DB` and migrates it: for the daemon, which holds its lock.
pub fn migrate() -> Result<Connection, String> {
    priory_runtime::upgrade::barrier()?;
    migrate_at(&path()?)
}

/// Whether `PRIORY_DB` names a file that is there.
pub fn exists() -> bool {
    path().is_ok_and(|path| path.exists())
}

/// The state file `PRIORY_DB` at once, unless it is missing, held by an upgrade or of another schema.
pub fn current() -> Option<Connection> {
    (exists() && older() == Ok(false))
        .then(open)
        .and_then(Result::ok)
}

/// Whether `PRIORY_DB` is a state file that waits for a migration.
pub fn older() -> Result<bool, String> {
    priory_runtime::upgrade::barrier()?;
    let path = path()?;
    if !path.exists() {
        return Ok(false);
    }
    let found = schema(&connect(&path)?).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(found.version != 0 && found.version < VERSION)
}

/// How long a process waits for the daemon to migrate a file, as after an install.
const MIGRATES_WITHIN: Duration = Duration::from_secs(30);

/// When this process stops waiting for a migration: set by its first wait, for every open after it.
static MIGRATED_BY: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// Opens the state file `path`, as `open` does.
pub fn open_at(path: &std::path::Path) -> Result<Connection, String> {
    let at = |error: rusqlite::Error| format!("{}: {error}", path.display());
    let mut db = connect(path)?;
    loop {
        let found = schema(&db).map_err(at)?;
        match found.version {
            0 => apply(&mut db, true).map_err(|error| format!("{}: {error}", path.display()))?,
            version if version < VERSION => {
                let older = format!(
                    "{}: the state is at schema {version} and this priory uses {VERSION}",
                    path.display()
                );
                let by = *MIGRATED_BY.get_or_init(|| {
                    eprintln!("priory: {older}: waiting up to 30 s for the daemon to migrate it");
                    std::time::Instant::now() + MIGRATES_WITHIN
                });
                if std::time::Instant::now() >= by {
                    return Err(format!(
                        "{older}: restart the daemon on this binary, or run `priory daemon --once` when no daemon runs"
                    ));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            _ if found.opens(VERSION) => break,
            _ => return Err(format!("{}: {}", path.display(), found.newer())),
        }
    }
    db.pragma_update(None, "foreign_keys", true).map_err(at)?;
    Ok(db)
}

/// Opens the state file `path` and migrates it.
fn migrate_at(path: &std::path::Path) -> Result<Connection, String> {
    let at = |error: rusqlite::Error| format!("{}: {error}", path.display());
    let mut db = connect(path)?;
    let found = schema(&db).map_err(at)?;
    if !found.opens(VERSION) {
        apply(&mut db, false).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    db.pragma_update(None, "foreign_keys", true).map_err(at)?;
    Ok(db)
}

/// A state file's schema, and the oldest one whose binaries may still open it; 0 for its own alone.
#[derive(Debug, Clone, Copy)]
struct Schema {
    version: i64,
    floor: i64,
}

impl Schema {
    /// Whether a binary of schema `own` reads and writes this file as it is.
    fn opens(self, own: i64) -> bool {
        self.version == own || (self.version > own && self.floor > 0 && self.floor <= own)
    }

    fn newer(self) -> String {
        format!(
            "state schema {} is newer than this priory knows ({VERSION})",
            self.version
        )
    }
}

fn schema(db: &Connection) -> rusqlite::Result<Schema> {
    // One statement, so a migration cannot commit between the two.
    db.query_row(
        "SELECT user_version, application_id FROM pragma_user_version, pragma_application_id",
        [],
        |row| {
            Ok(Schema {
                version: row.get(0)?,
                floor: row.get(1)?,
            })
        },
    )
}

/// Opens the file `path` in WAL mode, with foreign keys off, whatever its schema.
fn connect(path: &std::path::Path) -> Result<Connection, String> {
    let at = |error: rusqlite::Error| format!("{}: {error}", path.display());
    let db = Connection::open(path).map_err(at)?;
    db.busy_timeout(Duration::from_secs(5)).map_err(at)?;
    // Setting the mode takes a lock that a crashed daemon's WAL recovery can hold past the timeout.
    let mode: String = db
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(at)?;
    if mode != "wal" {
        db.pragma_update(None, "journal_mode", "WAL").map_err(at)?;
    }
    // A table rebuild needs foreign keys off, or its rename rewrites the references to it.
    db.pragma_update(None, "foreign_keys", false).map_err(at)?;
    Ok(db)
}

/// A state in memory with every migration applied, as a replay of the log folds into.
pub(crate) fn in_memory() -> Result<Connection, String> {
    let mut db = Connection::open_in_memory().map_err(|error| error.to_string())?;
    apply(&mut db, false)?;
    Ok(db)
}

/// A state in memory with every migration applied, for unit tests.
#[cfg(test)]
pub(crate) fn memory() -> Connection {
    in_memory().expect("an in-memory state opens and migrates")
}

/// The steps of SQLite's plan for `sql`, for unit tests.
#[cfg(test)]
pub(crate) fn query_plan(db: &Connection, sql: &str) -> String {
    let mut statement = db
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .expect("the query parses");
    let steps = statement
        .raw_query()
        .mapped(|row| row.get::<_, String>("detail"))
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("SQLite explains the query");
    steps.join("\n")
}

/// Applies the migrations the file lacks in one transaction, which a broken reference rolls back.
/// With `new`, only to a file that has no schema yet.
fn apply(db: &mut Connection, new: bool) -> Result<(), String> {
    let at = |error: rusqlite::Error| error.to_string();
    // Immediate, so two processes opening a new file do not both create its schema.
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(at)?;
    let found = schema(&tx).map_err(at)?;
    if new && found.version != 0 {
        return Ok(());
    }
    let Some(pending) = usize::try_from(found.version)
        .ok()
        .and_then(|done| MIGRATIONS.get(done..))
    else {
        return Err(found.newer());
    };
    tx.execute_batch(&pending.concat()).map_err(at)?;
    // An older daemon recorded journal messages it could not read: fold them now, in log order.
    if (1..132).contains(&found.version) {
        crate::journals::backfill(&tx).map_err(at)?;
    }
    // A file older than the journal clock, or than its bounded first value, sets it as a runner
    // reading the whole log would.
    if (1..161).contains(&found.version) {
        crate::journals::replay_clock(&tx).map_err(at)?;
    }
    let broken: i64 = tx
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .map_err(at)?;
    if broken > 0 {
        return Err(format!(
            "the migration to schema {VERSION} left {broken} broken references"
        ));
    }
    let floor = floor_after(found.version, found.floor);
    tx.pragma_update(None, "application_id", floor)
        .map_err(at)?;
    tx.commit().map_err(at)
}

/// The state file `PRIORY_DB` names.
pub fn path() -> Result<std::path::PathBuf, String> {
    std::env::var_os("PRIORY_DB")
        // SQLite keeps nothing on disk for "", ":memory:" or a URI such as "file::memory:".
        .filter(|path| {
            let name = path.to_string_lossy();
            !name.is_empty() && name != ":memory:" && !name.starts_with("file:")
        })
        .map(Into::into)
        .ok_or_else(|| "PRIORY_DB is not set to a file: name the state file".to_owned())
}

/// Opens `PRIORY_DB` for reading only. It refuses a file whose schema this priory cannot read,
/// such as one no `open` has created yet.
pub fn read_only() -> Result<Connection, String> {
    priory_runtime::upgrade::barrier()?;
    let path = path()?;
    let at = |error: rusqlite::Error| format!("{}: {error}", path.display());
    let db = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(at)?;
    db.busy_timeout(Duration::from_secs(5)).map_err(at)?;
    let found = schema(&db).map_err(at)?;
    if found.version > VERSION && !found.opens(VERSION) {
        return Err(format!(
            "{}: {}: run the newer priory",
            path.display(),
            found.newer()
        ));
    }
    if !found.opens(VERSION) {
        return Err(format!(
            "{}: state schema {}, but this priory reads {VERSION}: start or restart `priory daemon` on this binary to create or migrate it",
            path.display(),
            found.version
        ));
    }
    Ok(db)
}

/// The desk line of a Linear view whose filter changed.
fn refiltered(data: &serde_json::Value) -> String {
    let count = |field: &str| data[field].as_array().map_or(0, Vec::len);
    let pools: Vec<&str> = data["pools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pool| pool.as_str())
        .collect();
    let fed = match pools.as_slice() {
        [] => "with no task requested".to_string(),
        [pool] => format!("fed to pool {pool}"),
        pools => format!("fed to pools {}", pools.join(", ")),
    };
    format!(
        "view {} changed its filter: {} entered and {} left, {fed}",
        data["view"].as_str().unwrap_or_default(),
        priory_factory::plural(count("entered"), "issue", "issues"),
        count("left")
    )
}

/// Records `message` in the inbox and applies its route, in one transaction. A message
/// already in the inbox changes nothing. Returns the tmux sessions of the runs it ended, to kill.
pub(crate) fn handle(
    db: &mut Connection,
    message: &Message,
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let kill = match skipped_late(&tx, message, trace)? {
        true => Vec::new(),
        false => handle_in(&tx, message, trace, counter)?,
    };
    tx.commit()?;
    Ok(kill)
}

/// Records `message` in `tx` and routes it, returning the tmux sessions to kill once it commits.
pub(crate) fn handle_in(
    tx: &Transaction,
    message: &Message,
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    // A runner's watches would only fill the inbox: keep the other runners' newest instead.
    if message.kind == priory_intake::intake::WATCH_POSTED {
        crate::runners::posted(tx, message, trace)?;
        return Ok(Vec::new());
    }
    let seen = tx
        .query_row(
            "SELECT 1 FROM inbox WHERE id = ?1",
            [message.id.to_string()],
            |_| Ok(()),
        )
        .optional()?;
    if seen.is_some() {
        return Ok(Vec::new());
    }
    route_in(tx, message, trace, counter)
}

/// Records a schedule's request first read later than its trigger's `late` as `late`, on the task
/// its key names if any, and returns whether it did. Only the live read judges it: a replay of the
/// log, or a request routed again, keeps the route it had on time.
fn skipped_late(tx: &Transaction, message: &Message, trace: &Trace) -> rusqlite::Result<bool> {
    let now = priory_intake::intake::now().unwrap_or_else(|_| jiff::Timestamp::now());
    if !route::late(message, trace.factory, now) {
        return Ok(false);
    }
    let seen = tx
        .query_row(
            "SELECT 1 FROM inbox WHERE id = ?1",
            [message.id.to_string()],
            |_| Ok(()),
        )
        .optional()?;
    if seen.is_some() {
        return Ok(false);
    }
    let owner = keyed(tx, route::resources(message).first())?;
    record(tx, message, owner.map(|task| task.id), "late", None)?;
    eprintln!(
        "schedule {}: skipped the {} firing, later than `late` at {now}",
        message.data["trigger"].as_str().unwrap_or("?"),
        message.data["scheduled"].as_str().unwrap_or("?"),
    );
    Ok(true)
}

/// Moves what names a Linear issue moved to another team onto its new identifier `to`: the keys
/// of its tasks and their batch entries, its requests that wait for a runner, what they own and
/// subscribe to, and open waits and holds.
pub(crate) fn renamed(
    tx: &Transaction,
    message: &Message,
    to: Option<&String>,
) -> rusqlite::Result<()> {
    let (Some(to), Some(previous)) = (to, message.data["previous_issue"].as_str()) else {
        return Ok(());
    };
    let moved = message.kind == "linear.issue.updated"
        && message.data["changed"]
            .as_array()
            .is_some_and(|changed| changed.iter().any(|field| field == "identifier"));
    let from = format!("linear:{previous}");
    if !moved || from == *to {
        return Ok(());
    }
    // Every runner and view reads the move, so each renames its own copy of who owns the key.
    for table in ["tasks", "claims", "remote_task_submissions"] {
        tx.execute(
            &format!(
                "UPDATE OR IGNORE {table} SET key = ?2 || substr(key, length(?1) + 1)
                 WHERE key = ?1 OR substr(key, 1, length(?1) + 1) = ?1 || '.'"
            ),
            params![from, to],
        )?;
    }
    // A hold published under the old key and not read yet names no claim now, so it is said again.
    tx.execute(
        "UPDATE claims SET published = NULL, published_generation = NULL
         WHERE key = ?1 OR substr(key, 1, length(?1) + 1) = ?1 || '.'",
        [to],
    )?;
    crate::runners::unclaim(tx, &from, true)?;
    tx.execute(
        "UPDATE inbox SET subject = ?2 || substr(subject, length(?1) + 1),
           data = json_replace(data, '$.key', ?2 || substr(subject, length(?1) + 1))
         WHERE outcome = 'unaccepted'
           AND (subject = ?1 OR substr(subject, 1, length(?1) + 1) = ?1 || '.')",
        params![from, to],
    )?;
    for table in ["owns", "subscriptions", "closed_subscriptions"] {
        tx.execute(
            &format!("UPDATE OR IGNORE {table} SET resource = ?2 WHERE resource = ?1"),
            params![from, to],
        )?;
        // What is left already names the new identifier too.
        tx.execute(&format!("DELETE FROM {table} WHERE resource = ?1"), [&from])?;
    }
    tx.execute(
        "UPDATE waits SET resource = ?2 WHERE resource = ?1 AND fired IS NULL",
        params![from, to],
    )?;
    tx.execute(
        "UPDATE holds SET resource = ?2 WHERE resource = ?1 AND released IS NULL",
        params![from, to],
    )
    .map(drop)
}

/// Routes `message` in `tx` and records it, or records its new route when the inbox holds it.
/// Returns the tmux session of each run it ended, to kill once it commits.
pub(crate) fn route_in(
    tx: &Transaction,
    message: &Message,
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let factory = trace.factory;
    if route::outsider(message) {
        record(tx, message, None, "outsider", None)?;
        return Ok(Vec::new());
    }
    // A trial copy only gives its staged request a source: the event itself reaches tasks as the
    // intake publishes it.
    if message.data["trial"] == true {
        record(tx, message, None, "ignored", None)?;
        return Ok(Vec::new());
    }
    if let Some(kill) = crate::decision::intake::fold(tx, message, trace, counter)? {
        return Ok(kill);
    }
    if crate::memories::handle(tx, message)?.is_some()
        || crate::journals::handle(tx, message)?.is_some()
        || crate::autopilot::handle(tx, message, trace.runner.is_some())?.is_some()
        || crate::person_claims::handle(tx, message)?.is_some()
    {
        return Ok(Vec::new());
    }
    if crate::grant::called(tx, message)? || crate::post::heard(tx, message, factory)? {
        return Ok(Vec::new());
    }
    // Before the runners' claims: a pool keeps its trigger's request on the runner it names.
    if crate::keep_busy::fill(tx, factory, trace.runner.as_deref(), message)? {
        return Ok(Vec::new());
    }
    crate::keep_busy::read_pick(tx, factory, trace.runner.as_deref(), message)?;
    crate::keep_busy::updated(tx, factory, message)?;
    if let Some(me) = trace.runner.as_deref()
        && let Some(kill) = crate::runners::handle(tx, message, me, trace, counter)?
    {
        return Ok(kill);
    }
    // After the claims: only the runner that creates the task asks the intake model.
    if crate::decision::intake::holds(tx, message, factory)? {
        record(tx, message, None, crate::decision::intake::DECIDING, None)?;
        return Ok(Vec::new());
    }
    let resources = route::resources(message);
    renamed(tx, message, resources.first())?;
    let settled = match trace.runner.as_deref() {
        Some(me) if message.kind == "linear.issue.updated" => {
            crate::runners::settle(tx, me, trace, counter)?
        }
        _ => Vec::new(),
    };
    claim_pull_request(tx, message)?;
    // The intake publishes no reopen, so a later event of an open pull request or issue tells it,
    // and gives back the subscriptions its close ended.
    if ![CLOSED, ISSUE_CLOSED].contains(&message.kind.as_str()) && message.data["open"] == true {
        tx.execute(
            "UPDATE pull_requests SET state = 'open' WHERE resource = ?1 AND state = 'closed'",
            [resources.first()],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO subscriptions (task, resource, created, chosen)
             SELECT task, resource, created, chosen FROM closed_subscriptions WHERE resource = ?1",
            [resources.first()],
        )?;
        tx.execute(
            "DELETE FROM closed_subscriptions WHERE resource = ?1",
            [resources.first()],
        )?;
    }
    if message.kind == CLOSED {
        let state = if message.data["merged"] == true {
            "merged"
        } else {
            "closed"
        };
        tx.execute(
            "UPDATE pull_requests SET state = ?2 WHERE resource = ?1",
            params![resources.first(), state],
        )?;
    }
    // A review event goes to its review task first, even when an older task is keyed by its PR.
    // A comment's task request joins the task its comment reached, or one that owns its pull request.
    let feedback = route::feedback(message, factory);
    let (keyed, owners) = match (route::requests(message), route::review(message)) {
        (true, _) if feedback => (
            keyed(tx, resources.first())?,
            joined(tx, message, &resources)?,
        ),
        (true, _) => (keyed(tx, resources.first())?, Vec::new()),
        (false, Some(review)) => (keyed(tx, Some(&review))?, owners(tx, &resources)?),
        (false, None) => (None, owners(tx, &resources)?),
    };
    let closed = crate::tools::closed_pull(&message.kind, &message.data).is_some();
    let owners = match closed {
        true => with_closed(tx, owners, &resources)?,
        false => owners,
    };
    let owner = keyed.as_ref().or(owners.first());
    // A failed or dropped task keeps its pull request: `priory revive` brings it back.
    let ended = feedback && owner.is_none() && key_ended(tx, resources.first())?;
    // A comment whose trigger runs a `pre` script reopens nothing itself: its request does, with
    // the comment's inbox entry, once the script decided.
    let reopening = match owner {
        Some(_) => None,
        None if feedback => crate::screened::reopenable(tx, message, factory)?
            .map(|(task, source)| (task, Some(source))),
        None if crate::screened::screened(message, factory) => None,
        None => crate::tools::reopenable(tx, message)?.map(|task| (task, None)),
    };
    let asked = route::asked(message);
    let (task, outcome) = match route::route(message, owner, factory) {
        _ if reopening.is_some() => (reopening.map(|(task, _)| task), "reopened"),
        _ if ended => (None, "ignored"),
        _ if keyed.is_some() && route::withdraws(message) => {
            (keyed.as_ref().map(|task| task.id), "withdrew")
        }
        Decision::Create(new) => {
            tx.execute(
                "INSERT INTO tasks
                   (key, workflow, step, state, band, lane, team, project, lane_derived, trigger, source, repo, entered, tldr, intervention, lead,
                    pre_title, pre_text, pre_context, pre_script, added_by, auto_answer, intent, noop, issue_order, labels)
                 VALUES (?1, ?2, ?3, 'queued', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?12, ?13, ?14,
                   ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
                params![
                    new.key,
                    new.workflow,
                    new.step,
                    new.band,
                    new.lane,
                    new.team,
                    new.project,
                    new.lane_derived,
                    new.trigger,
                    new.source,
                    new.repo,
                    new.tldr
                        .as_deref()
                        .map(str::trim)
                        .filter(|tldr| !tldr.is_empty())
                        .map(|tldr| crate::search::fit(tldr, counter)),
                    new.intervention.map(|intervention| intervention.as_str()),
                    new.lead,
                    new.title,
                    new.text,
                    new.context,
                    new.pre.as_ref().map(|pre| &pre.script),
                    new.session,
                    new.auto_answer.map(|level| level.as_str()),
                    new.intent,
                    (!new.noop.is_empty()).then(|| serde_json::json!(new.noop).to_string()),
                    new.order.is_object().then(|| new.order.to_string()),
                    (!new.labels.is_empty()).then(|| serde_json::json!(new.labels).to_string())
                ],
            )?;
            let id = tx.last_insert_rowid();
            if new.staged {
                tx.execute("INSERT INTO staged_tasks (task) VALUES (?1)", [id])?;
            }
            if message.data["picked"] == true {
                tx.execute("INSERT INTO picked_tasks (task) VALUES (?1)", [id])?;
            }
            tx.execute(
                "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
                params![id, new.key],
            )?;
            // Its own issue, pull request or thread wakes it and reopens it once done. It reads from
            // the request's time, so a reply posted before the task existed still reaches it.
            if let Some(resource) = crate::subscribe::resource(&new.key) {
                tx.execute(
                    "INSERT INTO subscriptions (task, resource, created) VALUES (?1, ?2,
                       min(strftime('%Y-%m-%dT%H:%M:%SZ', ?3, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now')))",
                    params![id, resource, message.time.as_second()],
                )?;
                tx.execute(
                    "DELETE FROM subscriptions WHERE resource = ?2 AND task != ?1
                     AND task IN (SELECT id FROM tasks WHERE state = 'done')",
                    params![id, resource],
                )?;
            }
            if let Some(hold) = &new.hold {
                crate::hold::filed(tx, id, hold, factory)?;
            }
            if let Some(pre) = &new.pre
                && let Some(question) = &pre.asked
            {
                crate::hold::asked(tx, id, &pre.script, question)?;
            }
            crate::relate::created(tx, id, &new.key, &new.relates)?;
            if let Some(batch) = &new.batch {
                crate::batch::created(tx, id, &new.key, batch)?;
            }
            (Some(id), "created")
        }
        // A parked task's release starts its first run, which reads the events it kept.
        Decision::Keep(id) if feedback => (
            Some(id),
            match crate::hold::unpark(
                tx,
                id,
                message.data["trigger"].as_str().unwrap_or("?"),
                asked
                    .as_ref()
                    .map(|(script, question)| (script.as_str(), question.as_str())),
            )? {
                true => "released",
                false => "coalesced",
            },
        ),
        Decision::Keep(id) if route::tick(message, factory) => (
            Some(id),
            if wakes(tx, id, factory)? {
                "woke"
            } else {
                "coalesced"
            },
        ),
        Decision::Keep(id) if message.kind == priory_intake::request::REQUESTED => {
            (Some(id), "said")
        }
        Decision::Keep(id) => (Some(id), "kept"),
        Decision::Ignore => (None, "ignored"),
    };
    if let Some(id) = task.filter(|_| ["created", "kept"].contains(&outcome)) {
        merged(tx, id, message)?;
    }
    crate::keep_busy::routed(tx, message, task.filter(|_| outcome == "created"))?;
    let running = match task {
        Some(id) => tx
            .query_row(
                "SELECT 1 FROM tasks WHERE id = ?1 AND state = 'running'",
                [id],
                |_| Ok(()),
            )
            .optional()?
            .is_some(),
        None => false,
    };
    // A debater never reads what the task keeps: the step after the debate reads it unread.
    let debating = match task {
        Some(id) if running => crate::debate::open(tx, id)?,
        _ => false,
    };
    let outbox = if let Some(task) = task.filter(|_| running && !debating && outcome == "kept") {
        let mut text = placed(tx, task, &resources, &heard_line(message))?;
        if crate::triage::item(&message.kind, &message.data).is_some() {
            text = format!("{text}\n{}", crate::triage::RULE);
        }
        tx.execute(
            "INSERT INTO outbox (task, text) VALUES (?1, ?2)",
            params![task, text],
        )?;
        Some(tx.last_insert_rowid())
    } else {
        None
    };
    let seq = record(tx, message, task, outcome, outbox)?;
    if outcome == "ignored"
        && let Some(line) = crate::tools::unheard(tx, message)?
    {
        crate::post::report(tx, "priory", &line)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
    }
    crate::grades::label(tx, trace, message)?;
    crate::memories::reviewed(tx, trace, message)?;
    if message.kind == "linear.view.changed" {
        crate::post::report(tx, "linear", &refiltered(&message.data))?;
    }
    crate::milestones::read(tx, factory, message)?;
    crate::hold::event(tx, &resources)?;
    if message.kind == "linear.issue.left"
        && let Some(resource) = resources.first()
    {
        crate::hold::left(tx, resource, &crate::hold::origin(&message.data))?;
        crate::keep_busy::left(tx, resource)?;
    }
    if message.kind == "linear.issue.entered"
        && let Some(resource) = resources.first()
    {
        crate::hold::entered(tx, resource, &crate::hold::origin(&message.data))?;
    }
    if message.kind == priory_intake::intake::PR_CLOSED && message.data["merged"] == true {
        crate::tools::restack_stacked(tx, trace, seq, &message.data)?;
    }
    // The keyed task keeps the event; another task that shares the resource hears it through its
    // wait or its subscription. A merge that fires a gate may end a run a person's `say` started.
    let mut kill = settled;
    if message.kind == priory_intake::intake::BRANCH_CHECKS {
        kill.extend(crate::red_base::moved(tx, &message.data, factory)?);
    }
    for other in owners.iter().filter(|other| Some(other.id) != task) {
        let (fired, ended) = crate::tools::event(tx, other.id, seq, factory)?;
        kill.extend(ended);
        if fired {
            continue;
        }
        let heard = match delivered(tx, other.id, message, &resources, None, factory)? {
            Some(heard) => Some(heard),
            // A task that cannot hear it now keeps it for its next run, as the first owner does.
            None if subscribes(tx, other.id, &resources, &message.kind, closed)? => {
                told(tx, other.id, message)?;
                Some(("kept", None))
            }
            None => None,
        };
        if let Some((outcome, prompt)) = heard {
            tx.execute(
                "INSERT OR IGNORE INTO subscription_deliveries (seq, task, outcome, outbox)
                 VALUES (?1, ?2, ?3, ?4)",
                params![seq, other.id, outcome, prompt],
            )?;
            crate::news::keep(tx, other.id, seq, &message.kind, &message.data)?;
        }
    }
    match (task, outcome) {
        (Some(task), "kept") => {
            crate::news::keep(tx, task, seq, &message.kind, &message.data)?;
            let (fired, ended) = crate::tools::event(tx, task, seq, factory)?;
            kill.extend(ended);
            if !fired {
                if delivered(tx, task, message, &resources, Some(seq), factory)?
                    .is_some_and(|(outcome, _)| outcome == "woke")
                {
                    tx.execute("UPDATE inbox SET outcome = 'woke' WHERE seq = ?1", [seq])?;
                } else {
                    told(tx, task, message)?;
                }
            }
        }
        (Some(task), "woke") => {
            let line = line(
                &message.kind,
                message.subject.as_deref(),
                &message.data.to_string(),
            );
            let text = message.data["prompt"].as_str().unwrap_or(&line);
            let text = match crate::findings::memory(tx, task)? {
                Some(memory) => format!("{text}\n{memory}"),
                None => text.to_owned(),
            };
            crate::tools::wake_on(tx, task, &text, Some(seq))?;
        }
        (Some(task), "said") => {
            let state: String =
                tx.query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
                    row.get(0)
                })?;
            let text = message.data["text"].as_str().unwrap_or_default();
            let text = format!("{}{text}", crate::tools::SAYS);
            // An agent that cannot hear it yet reads the request with its next prompt instead.
            if crate::tools::say_or_hold(tx, task, &text, &state, &factory.workflows)?.is_err() {
                tx.execute("UPDATE inbox SET outcome = 'kept' WHERE seq = ?1", [seq])?;
                kill.extend(crate::tools::event(tx, task, seq, factory)?.1);
            } else {
                tx.execute(
                    "UPDATE inbox SET outbox = (SELECT max(id) FROM outbox WHERE task = ?2 AND state IN ('queued', 'held'))
                     WHERE seq = ?1",
                    [seq, task],
                )?;
            }
        }
        (Some(task), "reopened") => {
            let source = reopening.and_then(|(_, source)| source);
            crate::tools::reopen(tx, trace, task, source.unwrap_or(seq))?;
            if let Some(source) = source {
                tx.execute(
                    "UPDATE inbox SET task = ?2, outcome = 'reopened' WHERE seq = ?1",
                    [source, task],
                )?;
            }
            if let Some((script, question)) = &asked {
                crate::hold::asked(tx, task, script, question)?;
            }
        }
        (Some(task), "withdrew") => {
            kill.extend(crate::tools::cancel(tx, task, "review request removed")?);
            return Ok(kill);
        }
        _ => {}
    }
    // After the delivery above, so the close reaches its subscribers.
    if [CLOSED, ISSUE_CLOSED].contains(&message.kind.as_str()) {
        tx.execute(
            "INSERT OR REPLACE INTO closed_subscriptions (task, resource, created, chosen)
             SELECT task, resource, created, chosen FROM subscriptions WHERE resource = ?1",
            [resources.first()],
        )?;
        tx.execute(
            "DELETE FROM subscriptions WHERE resource = ?1",
            [resources.first()],
        )?;
    }
    Ok(kill)
}

/// Stores `message` in the inbox with the task it went to and its outcome, and returns its seq.
pub(crate) fn record(
    tx: &Transaction,
    message: &Message,
    task: Option<i64>,
    outcome: &str,
    outbox: Option<i64>,
) -> rusqlite::Result<i64> {
    tx.query_row(
        "INSERT INTO inbox (id, type, subject, time, data, links, task, outcome, outbox)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (id) DO UPDATE SET task = excluded.task, outcome = excluded.outcome,
           outbox = excluded.outbox
         RETURNING seq",
        params![
            message.id.to_string(),
            message.kind,
            message.subject,
            message.time.to_string(),
            message.data.to_string(),
            serde_json::to_string(&message.links).expect("links serialize"),
            task,
            outcome,
            outbox
        ],
        |row| row.get(0),
    )
}

/// Subscribes the task whose branch is the head of the open pull request `message` names, on the
/// first event of that pull request, when no other active task owns it, and adds it to its stack.
/// A head named after the task's branch, `priory/7-api`, counts too when its base is the trunk (a
/// branch outside `priory/`) or another branch of the task. So a pull request or a stack a worker
/// opened itself is its own, and a later `unsubscribe` holds.
fn claim_pull_request(tx: &Transaction, message: &Message) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(repo), Some(number), Some(head)) = (
        data["repo"].as_str(),
        data["pull_request"].as_u64(),
        data["head_branch"].as_str(),
    ) else {
        return Ok(());
    };
    if !message.kind.starts_with("github.") || message.kind == CLOSED || data["open"] == false {
        return Ok(());
    }
    if data.get("head_repo").is_some_and(|head| head != repo) {
        return Ok(());
    }
    let resource = route::pull_request(repo, number);
    let base = data["base_branch"].as_str().unwrap_or_default();
    let claimer = tx
        .query_row(
            "SELECT owns.task, tasks.worktree FROM owns JOIN tasks ON tasks.id = owns.task
             WHERE owns.resource GLOB 'github:*@*' AND tasks.state NOT IN ('failed', 'dropped')
             AND (owns.resource = ?2 OR (?2 GLOB owns.resource || '-?*'
               AND (?4 NOT GLOB 'priory/*' OR ('github:' || ?3 || '@' || ?4) = owns.resource
                 OR ('github:' || ?3 || '@' || ?4) GLOB owns.resource || '-?*')))
             AND NOT EXISTS (SELECT 1 FROM owned JOIN tasks AS other ON other.id = owned.task
               WHERE owned.resource = ?1 AND owned.task != owns.task
               AND other.state NOT IN ('done', 'failed', 'dropped'))
             AND NOT EXISTS (SELECT 1 FROM inbox WHERE 'github:' || json_extract(data, '$.repo') || '#'
                 || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue')) = ?1
               AND json_extract(data, '$.pull_request') IS NOT NULL AND outcome != 'outsider')
             ORDER BY owns.task DESC LIMIT 1",
            params![resource, route::branch(repo, head), repo, base],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?;
    // Only a branch the task made in its worktree is its own: a same-named one is someone else's.
    let made = |worktree: &str| {
        priory_runtime::runtime::head(std::path::Path::new(worktree), head).is_some()
    };
    let Some((task, Some(_))) =
        claimer.filter(|(_, worktree)| worktree.as_deref().is_some_and(made))
    else {
        return Ok(());
    };
    tx.execute(
        "INSERT OR IGNORE INTO subscriptions (task, resource) VALUES (?1, ?2)",
        params![task, resource],
    )?;
    // A pull request `open-pr` already recorded keeps the base it was opened on.
    let known = tx
        .query_row(
            "SELECT 1 FROM pull_requests WHERE task = ?1 AND resource = ?2",
            params![task, resource],
            |_| Ok(()),
        )
        .optional()?;
    if known.is_some() {
        return Ok(());
    }
    crate::stack::record(tx, task, &resource, head, base)
}

/// Whether `task` sleeps where an event can wake it: asleep at a model step, with no daemon's
/// checks gate, no `plan` approval open and no result a gate holds, since a human step or a gate
/// has no agent turn to wake.
fn wakes(tx: &Transaction, task: i64, factory: &Factory) -> rusqlite::Result<bool> {
    let asleep_at: Option<(String, String)> = tx
        .query_row(
            &format!(
                "SELECT workflow, step FROM tasks WHERE id = ?1 AND state = 'asleep'
                 AND NOT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND fired IS NULL AND withdrawn IS NULL AND daemon)
                 AND NOT EXISTS (SELECT 1 FROM asks WHERE task = ?1 AND kind = 'step'
                   AND answer IS NULL AND withdrawn IS NULL)
                 AND NOT EXISTS ({})",
                crate::tools::HELD
            ),
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(asleep_at.is_some_and(|(workflow, step)| {
        factory
            .workflows
            .get(&workflow)
            .and_then(|workflow| workflow.value.step(&step))
            .is_some_and(|step| step.decides == priory_factory::factory::Decider::Model)
    }))
}

/// Delivers `message` to `task` when it subscribes to a resource of `resources` and no wait took
/// it: a wake while it sleeps where an event can wake it, else a queued prompt while it runs. `kept`
/// is the inbox entry when `task` kept the message, whose own prompt is already queued. Returns
/// `woke` or `kept`, with the prompt that carries the message, when it reached the task.
fn delivered(
    tx: &Transaction,
    task: i64,
    message: &Message,
    resources: &[String],
    kept: Option<i64>,
    factory: &Factory,
) -> rusqlite::Result<Option<(&'static str, Option<i64>)>> {
    let closed = crate::tools::closed_pull(&message.kind, &message.data).is_some();
    if !subscribes(tx, task, resources, &message.kind, closed)? {
        return Ok(None);
    }
    let queued = |tx: &Transaction| -> rusqlite::Result<Option<i64>> {
        tx.query_row(
            "SELECT max(id) FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0",
            [task],
            |row| row.get(0),
        )
    };
    let line = heard_line(message);
    // An event the task keeps that was written while it ran, such as the agent's own comment,
    // wakes nothing: its next wake carries it. To the second, as waits: the last second is after.
    // A comment the intake knows no agent wrote is a person's, whenever it was written.
    // An item a decision model settled wakes no one; the task's next prompt carries it.
    let fresh: bool = !crate::decision::settled(&message.data)
        && (kept.is_none() || crate::tools::not_agents(&message.data)
        || tx.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM runs WHERE id = (SELECT max(id) FROM runs WHERE task = ?1)
               AND julianday(?2) >= (SELECT julianday(min(started)) FROM runs WHERE task = ?1)
               AND julianday(?2) < julianday(ended))",
            params![task, message.time.to_string()],
            |row| row.get(0),
        )?);
    if fresh && wakes(tx, task, factory)? {
        crate::tools::wake_on(tx, task, &placed(tx, task, resources, &line)?, kept)?;
        return Ok(Some(("woke", queued(tx)?)));
    }
    if fresh && crate::tools::gate_feedback(tx, task, message, kept)? {
        return Ok(Some(("woke", queued(tx)?)));
    }
    if kept.is_none()
        && tx.execute(
            "INSERT INTO outbox (task, text) SELECT id, ?2 FROM tasks WHERE id = ?1 AND state = 'running'
             AND NOT EXISTS (SELECT 1 FROM debates WHERE task = ?1 AND ended IS NULL)",
            params![task, placed(tx, task, resources, &line)?],
        )? == 1
    {
        return Ok(Some(("kept", Some(tx.last_insert_rowid()))));
    }
    Ok(None)
}

/// The line a task's prompt carries for `message`, and for feedback on a merged or closed pull
/// request, the line that says so.
fn heard_line(message: &Message) -> String {
    let text = line(
        &message.kind,
        message.subject.as_deref(),
        &message.data.to_string(),
    );
    match crate::tools::after_close(&message.kind, &message.data) {
        Some(note) => format!("{text}\n{note}"),
        None => text,
    }
}

/// `owners`, then each other active task whose subscription to any of `resources` a close ended.
fn with_closed(
    tx: &Transaction,
    mut owners: Vec<Task>,
    resources: &[String],
) -> rusqlite::Result<Vec<Task>> {
    let resources = serde_json::to_string(resources).expect("resources serialize");
    let closed: Vec<i64> = tx
        .prepare(
            "SELECT DISTINCT tasks.id FROM closed_subscriptions JOIN tasks ON tasks.id = task
             WHERE resource IN (SELECT value FROM json_each(?1))
             AND tasks.state NOT IN ('done', 'failed', 'dropped') ORDER BY tasks.id",
        )?
        .query_map([resources], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in closed {
        if !owners.iter().any(|owner| owner.id == id) {
            owners.push(Task { id });
        }
    }
    Ok(owners)
}

/// Adds what a person said in `message` to the open step ask of `task`, since no agent runs while
/// a person decides and the answer may lead to `done` with no run at all.
fn told(tx: &Transaction, task: i64, message: &Message) -> rusqlite::Result<bool> {
    if !OWN_KEY.contains(&message.kind.as_str()) || message.data["own"] == true {
        return Ok(false);
    }
    let line = crate::tools::heard(&message.kind, message.subject.as_deref(), &message.data);
    crate::tools::tell_ask(tx, task, &line)
}

/// The events a task's subscription to its own key carries: what people say, edit, close and take
/// out of a view. Checks,
/// labels and pushes stay with the checks gate and waits, since each would start a run.
pub(crate) const OWN_KEY: [&str; 11] = [
    "github.pull_request_review.submitted",
    "github.pull_request.comment",
    "github.pull_request_review_comment",
    CLOSED,
    "github.issues.comment",
    ISSUE_CLOSED,
    "linear.comment.created",
    "linear.issue.state_changed",
    "linear.issue.updated",
    "linear.issue.left",
    "slack.thread.replied",
];

/// `line`, after the place in the stack of `task` of the pull request `resources` names first, as
/// `#58, 2 of 3: <line>`.
fn placed(
    tx: &Transaction,
    task: i64,
    resources: &[String],
    line: &str,
) -> rusqlite::Result<String> {
    let place = match resources.first() {
        Some(resource) => crate::stack::place(tx, task, resource)?,
        None => None,
    };
    Ok(place.map_or_else(|| line.to_owned(), |place| format!("{place}: {line}")))
}

/// Whether `task` subscribes to any of `resources` with no open wait on them: a wait on the
/// resource decides which of its events wake the task. Its own key's subscription takes only
/// events of `OWN_KEY` kinds. Feedback on a `closed` pull request takes the subscriptions its
/// close ended too.
fn subscribes(
    tx: &Transaction,
    task: i64,
    resources: &[String],
    kind: &str,
    closed: bool,
) -> rusqlite::Result<bool> {
    let resources = serde_json::to_string(resources).expect("resources serialize");
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM (SELECT task, resource, chosen FROM subscriptions
             UNION ALL SELECT task, resource, chosen FROM closed_subscriptions WHERE ?4)
           WHERE task = ?1 AND resource IN (SELECT value FROM json_each(?2))
           AND (?3 OR chosen OR resource IS NOT (SELECT key FROM tasks WHERE id = ?1)))
         AND NOT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND fired IS NULL AND withdrawn IS NULL
           AND resource IN (SELECT value FROM json_each(?2)))",
        params![task, resources, OWN_KEY.contains(&kind), closed],
        |row| row.get(0),
    )
}

/// The factory's bands, highest first, as the daemon last recorded them.
pub fn band_names(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare("SELECT name FROM bands ORDER BY rank")?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// Refuses `band` with the factory's list when the factory has no band of that name.
pub fn check_band(db: &Connection, band: &str) -> Result<(), String> {
    let bands = band_names(db).map_err(|error| error.to_string())?;
    if bands.iter().any(|known| known == band) {
        return Ok(());
    }
    Err(format!("band `{band}` is not one of {}", bands.join(", ")))
}

/// Records the factory's bands, highest first, and its `[queue] age`, so listings and moves read
/// them without the factory.
pub(crate) fn bands(
    db: &mut Connection,
    bands: &[&str],
    age: Option<(Duration, usize)>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM bands", [])?;
    tx.execute("DELETE FROM aging", [])?;
    if let Some((every, top)) = age {
        tx.execute(
            "INSERT INTO aging (id, every, top) VALUES (1, ?1, ?2)",
            params![
                i64::try_from(every.as_secs()).unwrap_or(i64::MAX),
                top as i64
            ],
        )?;
    }
    for (rank, band) in bands.iter().enumerate() {
        tx.execute(
            "INSERT INTO bands (name, rank) VALUES (?1, ?2)",
            params![band, rank as i64],
        )?;
    }
    // Tasks from before bands have none: the last band is what a request without one gets.
    tx.execute(
        "UPDATE tasks SET band = ?1 WHERE band IS NULL",
        [bands.last()],
    )?;
    tx.commit()
}

/// Records `[patterns] least`, so the desk and `priory patterns` read it without the factory.
pub(crate) fn pattern_least(db: &Connection, least: u32) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO pattern_least (id, least) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET least = ?1 WHERE least IS NOT ?1",
        [least],
    )
    .map(drop)
}

/// Records `[queue] fair` and each lane's `weight`, so listings show the order the daemon starts
/// tasks in without the factory.
pub(crate) fn fairness(
    db: &mut Connection,
    fair: Option<Fair>,
    weights: &[(&str, u32)],
) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    match fair {
        Some(fair) => tx.execute(
            "INSERT INTO fairness (id, key) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET key = ?1",
            [match fair {
                Fair::Lane => "lane",
                Fair::Trigger => "trigger",
            }],
        ),
        None => tx.execute("DELETE FROM fairness", []),
    }?;
    tx.execute("DELETE FROM lane_weights", [])?;
    for (lane, weight) in weights {
        tx.execute(
            "INSERT INTO lane_weights (lane, weight) VALUES (?1, ?2)",
            rusqlite::params![lane, weight],
        )?;
    }
    tx.commit()
}

/// Records each workflow's human steps whose answer lets an irreversible step run, so listings
/// read an ask's risk without the factory.
pub(crate) fn irreversible_asks(
    db: &mut Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM irreversible_asks", [])?;
    for (name, workflow) in workflows {
        for step in &workflow.value.steps {
            if let Some(lets) = explain::irreversible_step_after(&workflow.value, &step.id) {
                tx.execute(
                    "INSERT INTO irreversible_asks (workflow, step, lets) VALUES (?1, ?2, ?3)",
                    params![name, step.id, lets],
                )?;
            }
        }
    }
    tx.commit()
}

/// Records each workflow's steps whose asks only a person answers, with why, as
/// `explain::undelegable` says for an ask that runs no command, so the desk reads them without
/// the factory.
pub(crate) fn undelegable_asks(
    db: &mut Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM undelegable_asks", [])?;
    for (name, workflow) in workflows {
        for step in &workflow.value.steps {
            if let Some(why) = explain::undelegable(&workflow.value, &step.id, false) {
                tx.execute(
                    "INSERT INTO undelegable_asks (workflow, step, why) VALUES (?1, ?2, ?3)",
                    params![name, step.id, why],
                )?;
            }
        }
    }
    tx.commit()
}

/// Records each workflow's steps whose ask takes a person's written answer, and its model steps
/// that read one, so the answer path and the listings read them alike.
pub(crate) fn written_steps(
    db: &mut Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM written_steps", [])?;
    for (name, workflow) in workflows {
        for step in &workflow.value.steps {
            let model = step.decides == Decider::Model && step.debate.is_none();
            let asks = match step.decides {
                Decider::Human => Some("back"),
                _ if model => Some("redirect"),
                _ => None,
            };
            let reads = model && step.effect != Effect::Irreversible;
            if asks.is_some() || reads {
                tx.execute(
                    "INSERT INTO written_steps (workflow, step, asks, reads) VALUES (?1, ?2, ?3, ?4)",
                    params![name, step.id, asks, reads],
                )?;
            }
        }
    }
    tx.commit()
}

/// Records each workflow's `wake_band`, so a wake reads it without the factory.
pub(crate) fn wake_bands(
    db: &mut Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM wake_bands", [])?;
    for (name, workflow) in workflows {
        if let Some(band) = &workflow.value.wake_band {
            tx.execute(
                "INSERT INTO wake_bands (workflow, band) VALUES (?1, ?2)",
                params![name, band],
            )?;
        }
    }
    tx.commit()
}

/// Fires every time wait whose instant passed and task wait whose task ended, and asks about each
/// done gate pending past the factory's `ci_timeout` or waiting on its base past its
/// `red_base_timeout`. `head` reads the commit a branch points to in
/// a worktree.
pub(crate) fn due(
    db: &mut Connection,
    factory: &Factory,
    head: &dyn Fn(&str, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    crate::tools::due(&tx)?;
    let ci_timeout = factory
        .settings
        .as_ref()
        .and_then(|settings| settings.value.ci_timeout)
        .unwrap_or(crate::tools::CI_TIMEOUT);
    crate::tools::timed_out(&tx, factory, ci_timeout)?;
    let red_base_timeout = factory
        .settings
        .as_ref()
        .and_then(|settings| settings.value.red_base_timeout)
        .unwrap_or(crate::red_base::RED_BASE_TIMEOUT);
    crate::red_base::timed_out(&tx, factory, red_base_timeout)?;
    crate::hold::due(&tx)?;
    crate::hold::merged(&tx, factory, head)?;
    tx.commit()
}

/// How many tasks with `key` ended: done, failed or dropped.
pub fn ended(db: &Connection, key: &str) -> rusqlite::Result<u64> {
    db.query_row(
        "SELECT count(*) FROM tasks WHERE key = ?1 AND state IN ('done', 'failed', 'dropped')",
        [key],
        |row| row.get::<_, i64>(0).map(i64::unsigned_abs),
    )
}

/// The resource and the agent's last prompt of each open wait that the intake polls for, then the
/// pull request or Linear issue and creation time of each unmet merge condition and each issue
/// condition of an open hold, met or not, then each subscription of a task that has not failed or
/// been dropped, nor been done for 7 days, and the own key of the newest task on a key that failed or
/// was dropped, then the branch of each
/// active task, or of a task done in the last 10 minutes whose branch no event named yet, so the
/// intake sees a pull request its worker opened itself, then each pull request whose close ended a
/// subscription of a task still active or done for under 8 days, then each Linear issue a pool
/// holds, from its entry on. Each comes with its rank: 0 for an open wait or hold, 1 for an active
/// task, 2 for one that ended or a pool item, 3 for a closed pull request, whose feedback the intake
/// reads.
pub fn watched(db: &Connection) -> rusqlite::Result<Vec<(String, String, u8)>> {
    db.prepare(
        "SELECT resource, since, rank FROM (
           SELECT 0 AS source, waits.id, waits.resource, coalesce(waits.since, waits.created) AS since,
             0 AS rank
           FROM waits
           JOIN tasks ON tasks.id = waits.task AND tasks.state NOT IN ('done', 'failed', 'dropped')
           WHERE waits.fired IS NULL AND waits.withdrawn IS NULL
           AND waits.kind IN ('linear_comment', 'linear_state', 'slack_reply', 'pull_request', 'checks', 'review')
           UNION ALL
           SELECT 1, holds.id, holds.resource, holds.created, 0 FROM holds
           JOIN tasks ON tasks.id = holds.task AND tasks.state NOT IN ('done', 'failed', 'dropped')
           WHERE holds.kind IN ('merge', 'issue') AND holds.released IS NULL
           AND (holds.met IS NULL OR holds.kind = 'issue')
           UNION ALL
           SELECT 2, subscriptions.rowid, subscriptions.resource, subscriptions.created,
             CASE WHEN tasks.state IN ('done', 'failed', 'dropped') THEN 2 ELSE 1 END
           FROM subscriptions
           JOIN tasks ON tasks.id = subscriptions.task AND (tasks.state NOT IN ('failed', 'dropped')
             -- A comment on the own key of an ended task's newest generation asks for a revive.
             OR (subscriptions.resource = tasks.key
               AND tasks.id = (SELECT max(id) FROM tasks AS newest WHERE newest.key = tasks.key)))
           -- Slack reads one thread per call, so an ended task's own thread is read for a week only.
           WHERE NOT (tasks.state IN ('done', 'failed', 'dropped') AND subscriptions.resource = tasks.key
             AND tasks.key GLOB 'slack:*' AND julianday('now') - julianday(tasks.changed) >= 7)
           -- Feedback reopens a done task for a week; after that its subscriptions only grow the list.
           AND NOT (tasks.state = 'done' AND julianday('now') - julianday(tasks.changed) >= ?1)
           UNION ALL
           SELECT 4, closed_subscriptions.rowid, closed_subscriptions.resource,
             closed_subscriptions.created, 3
           FROM closed_subscriptions JOIN tasks ON tasks.id = closed_subscriptions.task
           WHERE tasks.state NOT IN ('failed', 'dropped')
           -- A day past the reopen window, so a poll reads feedback written just inside it.
           AND NOT (tasks.state = 'done' AND julianday('now') - julianday(tasks.changed) >= ?1 + 1)
           AND EXISTS (SELECT 1 FROM inbox WHERE type = 'github.pull_request.closed'
             AND 'github:' || json_extract(data, '$.repo') || '#' || json_extract(data, '$.pull_request')
               = closed_subscriptions.resource)
           UNION ALL
           -- A Linear pool item, whose label edits change the zone the picker reads.
           SELECT 5, pool_items.rowid, pool_items.key, pool_items.entered, 2 FROM pool_items
           WHERE pool_items.key GLOB 'linear:*'
           UNION ALL
           SELECT 3, owns.rowid, owns.resource, tasks.changed,
             CASE WHEN tasks.state IN ('done', 'failed', 'dropped') THEN 2 ELSE 1 END FROM owns
           JOIN tasks ON tasks.id = owns.task
           WHERE owns.resource GLOB 'github:*@*' AND (tasks.state NOT IN ('done', 'failed', 'dropped')
             OR (tasks.state = 'done' AND julianday('now') - julianday(tasks.changed) < 10.0 / 1440
               AND NOT EXISTS (SELECT 1 FROM inbox WHERE inbox.outcome != 'outsider' AND owns.resource =
                 'github:' || json_extract(inbox.data, '$.repo') || '@' || json_extract(inbox.data, '$.head_branch'))))
         ) WHERE since IS NOT NULL ORDER BY source, id",
    )?
    .query_map([CLOSED_FEEDBACK_DAYS], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?
    .collect()
}

/// The merged pull requests of a task, the pull request's repository, number, head and base branch,
/// merge commit and merge time, merged since `since` and with no check run event at the merge
/// commit that saw every check complete: the commits the intake still reads check runs at.
pub fn merges(db: &Connection, since: &str) -> rusqlite::Result<Vec<priory_intake::intake::Merge>> {
    db.prepare(&format!(
        "SELECT DISTINCT json_extract(data, '$.repo'), json_extract(data, '$.pull_request'),
           json_extract(data, '$.head_branch'), json_extract(data, '$.base_branch'),
           json_extract(data, '$.merge_commit'), time
         FROM inbox closed
         WHERE type = ?1 AND json_extract(data, '$.merged') = 1 AND time >= ?2
         AND json_extract(data, '$.merge_commit') IS NOT NULL
         AND (EXISTS (SELECT 1 FROM pull_requests WHERE resource = 'github:'
               || json_extract(closed.data, '$.repo') || '#' || json_extract(closed.data, '$.pull_request'))
           OR EXISTS (SELECT 1 FROM owns WHERE resource = 'github:'
               || json_extract(closed.data, '$.repo') || '@' || json_extract(closed.data, '$.head_branch')))
         AND NOT EXISTS (SELECT 1 FROM inbox WHERE type = ?3
           AND json_extract(data, '$.repo') = json_extract(closed.data, '$.repo')
           AND json_extract(data, '$.head_sha') = json_extract(closed.data, '$.merge_commit')
           AND json_extract(data, '$.pending') = 0
           -- A crash may have stored the passing events of the batch and not the failing ones.
           AND json_extract(data, '$.failing') <= (SELECT count(*) FROM inbox AS red
             WHERE red.type = ?3 AND json_extract(red.data, '$.repo') = json_extract(closed.data, '$.repo')
             AND json_extract(red.data, '$.head_sha') = json_extract(closed.data, '$.merge_commit')
             AND {}))
         ORDER BY time",
        crate::route::COUNTED_RED
    ))?
    .query_map(params![CLOSED, since, CHECKED], |row| {
        Ok(priory_intake::intake::Merge {
            repo: row.get(0)?,
            pull_request: row.get::<_, i64>(1)? as u64,
            head_branch: row.get(2)?,
            base_branch: row.get(3)?,
            commit: row.get(4)?,
            time: row.get(5)?,
        })
    })?
    .collect()
}

/// Fires the disk waits the free disk that `free` measures satisfies; measures only while one is open.
pub(crate) fn disk_due(
    db: &mut Connection,
    free: impl FnOnce() -> Option<u64>,
) -> rusqlite::Result<()> {
    let open = db
        .query_row(
            "SELECT 1 FROM waits WHERE kind = 'disk' AND fired IS NULL AND withdrawn IS NULL",
            [],
            |_| Ok(()),
        )
        .optional()?;
    let Some(free) = open.and_then(|()| free()) else {
        return Ok(());
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    crate::tools::disk_due(&tx, free)?;
    tx.commit()
}

/// The active task whose own key is `key`, or the oldest batch part of it, keyed `<key>.<part>`:
/// owning the key as a resource is not enough.
pub(crate) fn keyed(tx: &Transaction, key: Option<&String>) -> rusqlite::Result<Option<Task>> {
    tx.query_row(
        "SELECT id FROM tasks WHERE (key = ?1 OR batch IS NOT NULL
           AND substr(key, 1, length(?1) + 1) = ?1 || '.' AND batch_entry IS NOT NULL)
         AND state NOT IN ('done', 'failed', 'dropped') ORDER BY key != ?1, id LIMIT 1",
        [key],
        |row| Ok(Task { id: row.get(0)? }),
    )
    .optional()
}

/// The tasks a comment trigger's task request joins: the one its source event reached, kept or
/// reopened, then every active task that owns its pull request.
fn joined(
    tx: &Transaction,
    message: &Message,
    resources: &[String],
) -> rusqlite::Result<Vec<Task>> {
    let reached = tx
        .query_row(
            "SELECT task FROM inbox WHERE id = ?1 AND task IS NOT NULL",
            [message.data["source"].as_str()],
            |row| Ok(Task { id: row.get(0)? }),
        )
        .optional()?;
    Ok(reached.into_iter().chain(owners(tx, resources)?).collect())
}

/// Whether a comment's task request `message` joins a task here: the one its comment reached, an
/// active one that owns its pull request, or the done one a screened comment's request reopens.
pub(crate) fn joins(
    tx: &Transaction,
    message: &Message,
    factory: &Factory,
) -> rusqlite::Result<bool> {
    Ok(!joined(tx, message, &route::resources(message))?.is_empty()
        || crate::screened::reopenable(tx, message, factory)?.is_some())
}

/// Whether the newest task keyed `key` failed or was dropped. A trial from `priory trigger try`
/// does not count, so cancelling one leaves the trigger's real feedback to start a task.
fn key_ended(tx: &Transaction, key: Option<&String>) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT 1 FROM tasks WHERE key = ?1 AND state IN ('failed', 'dropped')
         AND id = (SELECT max(id) FROM tasks AS newest WHERE newest.key = ?1
           AND NOT EXISTS (SELECT 1 FROM staged_tasks WHERE staged_tasks.task = newest.id))",
        [key],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
}

/// The active task that owns any of `resources`: one whose own key is among them, else the oldest.
pub(crate) fn owner(tx: &Connection, resources: &[String]) -> rusqlite::Result<Option<Task>> {
    Ok(owners(tx, resources)?.into_iter().next())
}

/// Why `task` cannot take `resource`: another task owns it and `task` does not own it yet.
pub(crate) fn taken(
    tx: &Transaction,
    task: i64,
    resource: &str,
) -> rusqlite::Result<Option<String>> {
    let owns = tx
        .query_row(
            "SELECT 1 FROM owned WHERE task = ?1 AND resource = ?2",
            params![task, resource],
            |_| Ok(()),
        )
        .optional()?;
    if owns.is_some() {
        return Ok(None);
    }
    let other = owner(tx, &[resource.to_owned()])?.filter(|other| other.id != task);
    Ok(other.map(|other| format!("{resource} belongs to task {}, not this one", other.id)))
}

/// Every active task that owns any of `resources`, in the order `owner` ranks them. The oldest
/// active batch part of a resource, keyed `<resource>.<part>`, owns it too, and only that part.
/// Subscribes task `id` to the issue, pull request or thread of a request whose `pre` script
/// printed another `key`, so that resource's own events, which name no printed key, still reach it.
fn merged(tx: &Transaction, id: i64, message: &Message) -> rusqlite::Result<()> {
    if message.kind != route::TASK_REQUESTED {
        return Ok(());
    }
    let Some(resource) = message.data["pre"]["key"]["from"]
        .as_str()
        .and_then(crate::subscribe::resource)
    else {
        return Ok(());
    };
    tx.execute(
        "INSERT OR IGNORE INTO subscriptions (task, resource, created) VALUES (?1, ?2,
           min(strftime('%Y-%m-%dT%H:%M:%SZ', ?3, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now')))",
        params![id, resource, message.time.as_second()],
    )
    .map(drop)
}

fn owners(tx: &Connection, resources: &[String]) -> rusqlite::Result<Vec<Task>> {
    let resources = serde_json::to_string(resources).expect("resources serialize");
    tx.prepare(
        "SELECT DISTINCT tasks.id, tasks.key IN (SELECT value FROM json_each(?1)) AS keyed
         FROM tasks WHERE tasks.state NOT IN ('done', 'failed', 'dropped')
         AND (tasks.id IN (SELECT task FROM owned WHERE resource IN (SELECT value FROM json_each(?1)))
           OR tasks.id = (SELECT min(part.id) FROM tasks AS part, json_each(?1) AS named
             WHERE part.batch_entry IS NOT NULL
             AND part.state NOT IN ('done', 'failed', 'dropped')
             AND substr(part.key, 1, length(named.value) + 1) = named.value || '.'))
         ORDER BY keyed DESC, tasks.id",
    )?
    .query_map([resources], |row| Ok(Task { id: row.get(0)? }))?
    .collect()
}

/// The newest task in any state that owns `resource`, by key, claim, wait or subscription, or the
/// newest active task that owns `branch`, the resource of its pull request's head branch.
pub fn any_owner(
    db: &Connection,
    resource: &str,
    branch: Option<&str>,
) -> rusqlite::Result<Option<i64>> {
    db.query_row(
        "SELECT coalesce((SELECT max(task) FROM owned WHERE resource = ?1),
           (SELECT max(owns.task) FROM owns JOIN tasks ON tasks.id = owns.task
            WHERE owns.resource = ?2 AND tasks.state NOT IN ('done', 'failed', 'dropped')))",
        params![resource, branch],
        |row| row.get(0),
    )
}

/// What `priory attach` names: a task, which stands for its live run, or one run.
pub enum Attach {
    Task(i64),
    Run(i64),
}

/// A live run's id, tmux session and the harness session its pane is tagged with.
pub struct Attached {
    pub id: i64,
    pub task: i64,
    pub tmux: String,
    pub session: String,
}

/// The live run `target` names, or why it has none.
pub fn live_run(db: &Connection, target: &Attach) -> Result<Attached, String> {
    let at = |error: rusqlite::Error| error.to_string();
    let live = |row: &rusqlite::Row| {
        Ok(Attached {
            id: row.get(0)?,
            tmux: row.get(1)?,
            session: row.get(2)?,
            task: row.get(3)?,
        })
    };
    match *target {
        Attach::Run(run) => {
            let found = db
                .query_row(
                    "SELECT id, tmux, session, task, ended_as FROM runs WHERE id = ?1",
                    [run],
                    |row| Ok((live(row)?, row.get::<_, Option<String>>(4)?)),
                )
                .optional()
                .map_err(at)?;
            match found {
                None => Err(format!("no run {run}")),
                Some((_, Some(end))) => Err(format!("run {run} ended as {end}")),
                Some((live, None)) => Ok(live),
            }
        }
        Attach::Task(task) => {
            let state: Option<String> = db
                .query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(at)?;
            let Some(state) = state else {
                return Err(format!("no task {task}"));
            };
            db.query_row(
                "SELECT id, tmux, session, task FROM runs WHERE task = ?1 AND ended IS NULL",
                [task],
                live,
            )
            .optional()
            .map_err(at)?
            .ok_or_else(|| format!("task {task} is {state}, with no live run"))
        }
    }
}

/// The kept run `target` names: the run itself, or the task's kept run.
pub fn kept_run(db: &Connection, target: &Attach) -> Result<Option<Attached>, String> {
    let (column, id) = match *target {
        Attach::Run(run) => ("runs.id", run),
        Attach::Task(task) => ("kept_runs.task", task),
    };
    db.query_row(
        &format!(
            "SELECT runs.id, runs.tmux, runs.session, runs.task FROM kept_runs
             JOIN runs ON runs.id = kept_runs.run WHERE {column} = ?1"
        ),
        [id],
        |row| {
            Ok(Attached {
                id: row.get(0)?,
                tmux: row.get(1)?,
                session: row.get(2)?,
                task: row.get(3)?,
            })
        },
    )
    .optional()
    .map_err(|error| error.to_string())
}

/// Whether `task` is asleep and not retired, so `priory attach` can wake it.
pub fn wakeable(db: &Connection, task: i64) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1 AND state = 'asleep' AND retired IS NULL)",
        [task],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

/// The state of `task`, such as `asleep` or `done`.
pub fn task_state(db: &Connection, task: i64) -> Result<String, String> {
    db.query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
        row.get(0)
    })
    .optional()
    .map_err(|error| error.to_string())?
    .ok_or_else(|| format!("no task {task}"))
}

/// What `task` sleeps on: each open ask, as `ask N (question's first line)`, then each open wait.
pub fn sleeps_on(db: &Connection, task: i64) -> Result<Vec<String>, String> {
    let at = |error: rusqlite::Error| error.to_string();
    let mut asks = db
        .prepare(
            "SELECT id, question FROM asks
             WHERE task = ?1 AND answer IS NULL AND withdrawn IS NULL ORDER BY id",
        )
        .map_err(at)?;
    let asks = asks
        .query_map([task], |row| {
            let (id, question): (i64, String) = (row.get(0)?, row.get(1)?);
            let line = question.lines().next().unwrap_or_default().to_owned();
            Ok(format!("ask {id} ({line})"))
        })
        .map_err(at)?;
    let mut waits = db
        .prepare(
            "SELECT kind, resource, until, target FROM waits
             WHERE task = ?1 AND fired IS NULL AND withdrawn IS NULL ORDER BY id",
        )
        .map_err(at)?;
    let waits = waits
        .query_map([task], |row| {
            let kind: String = row.get(0)?;
            let resource: Option<String> = row.get(1)?;
            let until: Option<String> = row.get(2)?;
            let target: Option<i64> = row.get(3)?;
            Ok(match (kind.as_str(), target) {
                ("time", _) => format!("the time {}", until.unwrap_or_default()),
                ("task", Some(target)) => format!("task {target}"),
                (kind, _) => format!(
                    "the {} of {}",
                    kind.replace('_', " "),
                    resource.unwrap_or_default()
                ),
            })
        })
        .map_err(at)?;
    asks.chain(waits).collect::<Result<_, _>>().map_err(at)
}

/// Why the live run `run` shows no pane to the tmux server this process reaches.
pub fn no_pane(run: &Attached) -> String {
    format!(
        "tmux session {} on this tmux server runs no live pane of run {}'s agent; \
         run attach with the daemon's TMUX and TMUX_TMPDIR",
        run.tmux, run.id
    )
}

/// The rows of `query`, each column as text and `-` for null, tab-separated after `header`.
pub fn print(
    db: &Connection,
    header: &str,
    query: &str,
    params: impl rusqlite::Params,
) -> rusqlite::Result<()> {
    emit(header);
    let mut statement = db.prepare(query)?;
    let columns = statement.column_count();
    let mut rows = statement.query(params)?;
    while let Some(row) = rows.next()? {
        let cells = (0..columns)
            .map(|i| {
                Ok(match row.get_ref(i)? {
                    rusqlite::types::ValueRef::Null => "-".to_owned(),
                    rusqlite::types::ValueRef::Integer(n) => n.to_string(),
                    value => value.as_str()?.to_owned(),
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()?;
        emit(&cells.join("\t"));
    }
    Ok(())
}

/// The state's revision, which every committed change to what a listing shows bumps.
pub fn revision(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("SELECT value FROM revision", [], |row| row.get(0))
}

/// Refuses a person's change made on a read at `expected` once the state moved past it.
pub fn expect_revision(db: &Connection, expected: Option<i64>) -> Result<(), String> {
    let Some(expected) = expected else {
        return Ok(());
    };
    let at = revision(db).map_err(|error| error.to_string())?;
    if at != expected {
        return Err(format!("the state is at revision {at}, not {expected}"));
    }
    Ok(())
}

/// The revision once it differs from `since`, or the same one after `timeout`.
pub fn wait(db: &Connection, since: i64, timeout: Duration) -> rusqlite::Result<i64> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let revision = revision(db)?;
        if revision != since || std::time::Instant::now() >= deadline {
            return Ok(revision);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Prints `line`. A reader that closed the pipe, as `head` does, ends the listing without a message.
pub fn emit(line: &str) {
    let Err(error) = writeln!(std::io::stdout(), "{line}") else {
        return;
    };
    if error.kind() == std::io::ErrorKind::BrokenPipe {
        std::process::exit(0);
    }
    eprintln!("priory: stdout: {error}");
    std::process::exit(1);
}

/// Every trace record, oldest first, as CloudEvents JSON.
pub fn events(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut statement = db.prepare("SELECT event FROM trace ORDER BY seq")?;
    statement.query_map([], |row| row.get(0))?.collect()
}

/// One event as an agent reads it: type, subject and data on one line.
pub(crate) fn line(kind: &str, subject: Option<&str>, data: &str) -> String {
    format!("{kind} {} {data}", subject.unwrap_or("-"))
}

/// A queued task the daemon may start a run for.
pub(crate) struct Admission {
    pub task: i64,
    pub workflow: String,
    pub step: String,
    pub trigger: String,
    pub repo: Option<String>,
    /// Queued, not ready: its run is the task's first and gets the step's prompt.
    pub fresh: bool,
    /// The head task this task's last run was stopped for, until its next result, ask or wait.
    pub preempted: Option<i64>,
    /// The task's lane, whose `max_running` may hold its start.
    pub lane: Option<String>,
    /// From `priory trigger try`: no irreversible step runs, whatever the trigger says.
    pub staged: bool,
    /// Ready again after a lifted hold or a revive, with no run since.
    pub restarted: bool,
    /// Its run starts in its kept process, which the room already counts.
    pub kept: bool,
    pub band: Option<String>,
    pub batch: Option<i64>,
}

/// One pass over the queue.
pub(crate) struct Pass {
    /// The task to start, if any. The pass stops at it.
    pub admission: Option<Admission>,
    /// What live runs and held grants reserved in this pass.
    pub promised: room::Need,
    /// The tasks passed that wait for room, by what their queue's head lacks.
    pub waiting: BTreeMap<&'static str, u64>,
}

/// The first queued or ready task at a model step, in start order, that fits in the runner's room.
/// Each one before it gets the reason it waits.
pub(crate) fn admissible<'r>(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    share: &Share,
    room: impl Fn() -> &'r Result<Room, String>,
    watched: &dyn Fn(&str) -> bool,
    checking: &dyn Fn(&Admission) -> Option<String>,
) -> rusqlite::Result<Pass> {
    crate::milestones::place(db)?;
    let mut statement = db.prepare(&format!(
        "SELECT id, workflow, step, trigger, state = 'queued', repo, preempted, lane,
           EXISTS (SELECT 1 FROM staged_tasks WHERE staged_tasks.task = tasks.id),
           EXISTS (SELECT 1 FROM restarted WHERE restarted.task = tasks.id
             AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id
               AND runs.id > restarted.after)), band, batch FROM tasks
             WHERE state IN ('queued', 'ready')
             -- A task marked to be held while it ran is held on the next tick.
             AND NOT EXISTS (SELECT 1 FROM holds WHERE holds.task = tasks.id
               AND holds.released IS NULL)
             -- A task waits while a recipe runs in its worktree, or a teardown is owed there.
             AND NOT EXISTS (SELECT 1 FROM recipes WHERE recipes.task = tasks.id
               AND recipes.ended IS NULL
               AND (recipes.started IS NOT NULL OR recipes.moment = 'teardown'))
             -- With several runners, only a task whose key the log gives this one, and not one
             -- whose `kept`, or `waiting` after one, it waits to read back. A lead task stays on its ask's runner.
             AND (?1 IS NULL OR tasks.trigger IN (?2, 'priory/consult') OR EXISTS (SELECT 1 FROM claims WHERE claims.key = tasks.key
               AND claims.runner = ?1
               AND NOT (claims.hold != 'kept' AND claims.published IS 'kept')
               AND NOT (claims.hold = 'kept' AND claims.published IS 'waiting')))
             ORDER BY {START_ORDER}"
    ))?;
    let queued = statement
        .query_map(params![runner, crate::tools::LEAD_TRIGGER], |row| {
            Ok(Admission {
                task: row.get(0)?,
                workflow: row.get(1)?,
                step: row.get(2)?,
                trigger: row.get(3)?,
                fresh: row.get(4)?,
                repo: row.get(5)?,
                preempted: row.get(6)?,
                lane: row.get(7)?,
                staged: row.get(8)?,
                restarted: row.get(9)?,
                band: row.get(10)?,
                batch: row.get(11)?,
                kept: false,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let promised = promised(db, factory)?;
    let checks = crate::starts::Checks::new(db, factory, runner)?;
    // The first task that waits for room: no task behind it starts, so it is never starved.
    let mut head = None;
    let mut waiting = BTreeMap::new();
    let mut stall = None;
    let mut planned = false;
    for admission in queued {
        let Some(step) = factory
            .workflows
            .get(&admission.workflow)
            .and_then(|workflow| workflow.value.step(&admission.step))
            .filter(|step| step.decides == priory_factory::factory::Decider::Model)
        else {
            continue;
        };
        let kept = crate::kept::of(db, admission.task)?
            .is_some_and(|kept| crate::kept::carries(factory, &kept, step));
        if kept {
            let harness = step
                .agent
                .as_ref()
                .and_then(|name| factory.agents.get(name))
                .map(|agent| &agent.value.harness);
            let waits = checks.wake(
                db,
                admission.task,
                (&admission.trigger, admission.lane.as_deref()),
                harness,
                || checking(&admission),
            )?;
            let Some(reason) = waits else {
                return Ok(Pass {
                    admission: Some(Admission {
                        kept: true,
                        ..admission
                    }),
                    promised,
                    waiting,
                });
            };
            db.execute(
                "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND reason IS NOT ?2",
                params![admission.task, reason],
            )?;
            continue;
        }
        let helper = [crate::tools::LEAD_TRIGGER, crate::consult::TRIGGER]
            .contains(&admission.trigger.as_str());
        let speaker = match &step.debate {
            Some(debate) => Some(crate::debate::speaker_of(db, admission.task, step, debate)?),
            None => None,
        };
        let agent = speaker
            .as_ref()
            .or(step.agent.as_ref())
            .and_then(|name| Some((name, &factory.agents.get(name)?.value)));
        let busy = match agent {
            Some((name, agent)) if matches!(agent.session, Session::Shared) => serving(db, name)?
                .map(|task| {
                    format!("waits for agent {name}: its shared session serves task {task}")
                })
                .or(crate::idle::compacting(db, name)?.then(|| {
                    format!("waits for agent {name}: its shared session is being compacted")
                })),
            _ => None,
        };
        // A lead's or an investigator's task finishes a task that already ran, so no hold for new
        // work applies to it.
        let new_work = admission.fresh && !helper;
        // A pause holds new and restarted tasks: a woken or resumed one is `ready` and goes on.
        let restarted = admission.restarted && !helper;
        let busy = match busy {
            Some(reason) => Some(reason),
            None => checks
                .waits(
                    db,
                    &crate::starts::Start {
                        who: crate::starts::Who::Queued(admission.task),
                        trigger: &admission.trigger,
                        lane: admission.lane.as_deref(),
                        band: admission.band.as_deref(),
                        batch: admission.batch,
                        harness: agent.map(|(_, agent)| &agent.harness),
                        new_work,
                        restarted,
                        helper,
                    },
                    || checking(&admission),
                )?
                .map(|wait| wait.reason),
        };
        let busy = match (busy, agent) {
            (None, Some((_, agent))) if crate::cloud::is_cloud(agent) => {
                crate::cloud::waits(db, factory, admission.task)?
            }
            (busy, _) => busy,
        };
        let waits = match (busy, head) {
            (Some(reason), _) => Some(reason),
            // The sweeper frees the room the queue waits for, so it never waits for room itself.
            (None, _) if admission.trigger == crate::stall::TRIGGER => None,
            // A cloud run takes no room here, so it never waits for it or behind a task that does.
            (None, _) if agent.is_some_and(|(_, agent)| crate::cloud::is_cloud(agent)) => None,
            (None, Some((head, cause))) => {
                *waiting.entry(cause).or_default() += 1;
                Some(format!("waits behind task {head}, which waits for room"))
            }
            (None, None) => {
                let need = room::need(agent.map(|(_, agent)| agent));
                match room() {
                    Ok(measured) => {
                        let short = room::wait(measured, share, promised, need);
                        let mut reason = short.as_ref().map(|short| short.reason.clone());
                        // A lead that can never fit never answers: dropping it returns its ask.
                        if let Some(reason) = reason
                            .as_ref()
                            .filter(|_| helper && !room::fits_ever(measured, share, need))
                        {
                            db.execute(
                                "UPDATE tasks SET state = 'dropped', reason = ?2 WHERE id = ?1",
                                params![admission.task, reason],
                            )?;
                            continue;
                        }
                        if let Some(short) = &short {
                            *waiting.entry(short.cause()).or_default() += 1;
                        }
                        // A task that can never fit would hold the queue forever.
                        if let Some(short) = short
                            .as_ref()
                            .filter(|_| room::fits_ever(measured, share, need))
                        {
                            head = Some((admission.task, short.cause()));
                            // Waiting only for live runs to end is backpressure, not a stall.
                            stall = room::wait(measured, share, room::Need::default(), need)
                                .map(|short| (admission.task, short));
                            // Only memory and declared disk are promises a stop gives back.
                            if short.resource != "CPU" {
                                planned = true;
                                let urgent = crate::preempt::Head {
                                    task: admission.task,
                                    need,
                                    measured,
                                    promised,
                                };
                                if let Some(plan) =
                                    crate::preempt::plan(db, factory, share, &urgent, watched)?
                                {
                                    reason = reason.map(|reason| format!("{reason}; {plan}"));
                                }
                            }
                        }
                        reason
                    }
                    Err(error) => {
                        head = Some((admission.task, room::UNMEASURED));
                        *waiting.entry(room::UNMEASURED).or_default() += 1;
                        Some(format!("waits for room: cannot measure it: {error}"))
                    }
                }
            }
        };
        let Some(mut reason) = waits else {
            return Ok(Pass {
                admission: Some(admission),
                promised,
                waiting,
            });
        };
        // A stopped task waits for the room its stop made; its own plan, if any, says more.
        if let Some(head) = admission.preempted
            && (reason.starts_with("waits behind")
                || reason.starts_with("waits for room") && !reason.contains("; "))
        {
            let (band, _) = crate::preempt::prompt(db, factory, head)?;
            reason = format!("stopped for task {head} ({band}); resumes when there is room");
        }
        db.execute(
            "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND reason IS NOT ?2",
            params![admission.task, reason],
        )?;
    }
    if !planned {
        crate::preempt::withdraw(db)?;
    }
    crate::stall::record(db, stall.as_ref().map(|(task, short)| (*task, short)))?;
    Ok(Pass {
        admission: None,
        promised,
        waiting,
    })
}

/// Why this runner's filters hold `task` now, if they do. They hold only a task that never ran a
/// step, since one that started stays on its runner, and never a lead's, an investigator's or a sweeper's. A
/// factory of one runner has no runner name, so its one runner file applies.
pub(crate) fn filtered(
    db: &Connection,
    factory: &Factory,
    runner: Option<&str>,
    task: i64,
) -> rusqlite::Result<Option<String>> {
    let Some(runner) = runner.or_else(|| match factory.runners.keys().collect::<Vec<_>>()[..] {
        [one] => Some(one.as_str()),
        _ => None,
    }) else {
        return Ok(None);
    };
    let (labels, started): (Option<String>, bool) = db.query_row(
        "SELECT labels, trigger IN (?2, ?3, ?4) OR EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
           OR EXISTS (SELECT 1 FROM actions WHERE actions.task = tasks.id)
         FROM tasks WHERE id = ?1",
        params![
            task,
            crate::tools::LEAD_TRIGGER,
            crate::consult::TRIGGER,
            crate::stall::TRIGGER
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if started {
        return Ok(None);
    }
    let labels = labels
        .and_then(|labels| serde_json::from_str(&labels).ok())
        .unwrap_or_default();
    Ok(refused(factory, Some(runner), &labels))
}

/// Why this runner's filters refuse a task with `labels` that never ran a step, if they do.
pub(crate) fn refused(
    factory: &Factory,
    runner: Option<&str>,
    labels: &priory_factory::filters::Labels,
) -> Option<String> {
    let runner = runner.or_else(|| match factory.runners.keys().collect::<Vec<_>>()[..] {
        [one] => Some(one.as_str()),
        _ => None,
    })?;
    let now = priory_intake::intake::now().unwrap_or_else(|_| jiff::Timestamp::now());
    crate::runners::refusal(factory, runner, labels, now)
}

/// Why a task waits for its lane's or trigger's `max_running`, as `waits for its lane: 2 of 2
/// running`. A lane's cap is the one in force now. A run counts from its start to its end.
pub(crate) fn crowded(
    db: &Connection,
    factory: &Factory,
    trigger: &str,
    lane: Option<&str>,
) -> rusqlite::Result<Option<String>> {
    let now = priory_intake::intake::now().unwrap_or_else(|_| jiff::Timestamp::now());
    let lane = lane.and_then(|lane| {
        let max = factory.lanes().lane.get(lane)?.cap(now)?;
        Some(("lane", lane, max))
    });
    let trigger = factory
        .triggers
        .get(trigger)
        .and_then(|loaded| loaded.value.max_running)
        .map(|max| ("trigger", trigger, max));
    for (kind, name, max) in lane.into_iter().chain(trigger) {
        let running = running_in(db, kind, name)?;
        if running >= i64::from(max) {
            return Ok(Some(format!(
                "waits for its {kind}: {running} of {max} running"
            )));
        }
    }
    Ok(None)
}

/// How many tasks of a `lane` or `trigger` named `name` have a live run.
pub(crate) fn running_in(db: &Connection, kind: &str, name: &str) -> rusqlite::Result<i64> {
    let column = if kind == "lane" {
        "tasks.lane"
    } else {
        "tasks.trigger"
    };
    db.query_row(
        &format!(
            "SELECT count(*) FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.ended IS NULL AND {column} = ?1"
        ),
        [name],
        |row| row.get(0),
    )
}

/// Pauses admissions with `reason`: no queued task starts until `unpause`, or until `until`, an RFC
/// 3339 UTC time to the second. A second pause keeps the first one's start and takes the new
/// reason and end.
pub fn pause(
    db: &Connection,
    reason: Option<&str>,
    until: Option<&str>,
) -> rusqlite::Result<String> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    lift_ended(&tx)?;
    tx.execute(
        &format!(
            "INSERT INTO pause (id, reason, since) VALUES (1, ?1, {NOW})
             ON CONFLICT (id) DO UPDATE SET reason = ?1"
        ),
        [reason],
    )?;
    match until {
        Some(until) => tx.execute(
            "INSERT INTO pause_ends (id, since, until) SELECT 1, since, ?1 FROM pause WHERE true
             ON CONFLICT (id) DO UPDATE SET since = excluded.since, until = ?1",
            [until],
        )?,
        None => tx.execute("DELETE FROM pause_ends", [])?,
    };
    tx.commit()?;
    Ok(match until {
        Some(until) => {
            format!(
                "priory is paused until {until}: no queued task starts before then or `priory unpause`"
            )
        }
        None => "priory is paused: no queued task starts until `priory unpause`".to_owned(),
    })
}

/// Ends the pause, so queued tasks start again.
pub fn unpause(db: &Connection) -> rusqlite::Result<String> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    lift_ended(&tx)?;
    tx.execute("DELETE FROM pause_ends", [])?;
    let deleted = tx.execute("DELETE FROM pause", [])?;
    tx.commit()?;
    Ok(match deleted {
        0 => "priory was not paused".to_owned(),
        _ => "priory is unpaused".to_owned(),
    })
}

/// The time a pause's end is compared with: `PRIORY_NOW` when set, so a test can stand at any time.
fn pause_clock() -> String {
    priory_intake::intake::now()
        .unwrap_or_else(|_| jiff::Timestamp::now())
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// The pause if it still holds at `?1`: one without an end, or one whose end is later.
const HOLDING: &str =
    "FROM pause LEFT JOIN pause_ends USING (id, since) WHERE until IS NULL OR until > ?1";

/// Deletes a pause whose end has passed, and logs that it ended. Readers skip such a pause anyway,
/// so this only tidies the row.
pub(crate) fn lift_pause(db: &Connection) -> rusqlite::Result<()> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate)?;
    lift_ended(&tx)?;
    tx.commit()
}

/// Deletes a pause whose end has passed, inside a transaction that a `pause` or `unpause` shares.
fn lift_ended(db: &Transaction) -> rusqlite::Result<()> {
    let ended: Option<(String, String)> = db
        .query_row(
            "DELETE FROM pause_ends WHERE until <= ?1 RETURNING until, since",
            [pause_clock()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((until, since)) = ended
        && db.execute("DELETE FROM pause WHERE since = ?1", [&since])? > 0
    {
        eprintln!("priory: the pause ended at {until}");
    }
    Ok(())
}

/// Whether a pause holds admissions now.
pub(crate) fn is_paused(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        &format!("SELECT EXISTS (SELECT 1 {HOLDING})"),
        [pause_clock()],
        |row| row.get(0),
    )
}

/// Marks `task` ready again after a lifted hold, a revive or a reopen, so a pause holds it until its
/// next run. A task left asleep is not marked: an event that wakes it later is no restart.
pub(crate) fn restart(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM restarted WHERE task = ?1", [task])?;
    tx.execute(
        "INSERT INTO restarted (task, after)
         SELECT ?1, coalesce((SELECT max(id) FROM runs WHERE task = ?1), 0)
         FROM tasks WHERE id = ?1 AND state IN ('ready', 'running')",
        [task],
    )
    .map(drop)
}

/// Why a queued task waits while admissions are paused:
/// `waits: priory is paused[ until <end>][: <reason>]`.
pub(crate) fn paused(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &format!(
            "SELECT 'waits: priory is paused' || coalesce(' until ' || until, '')
               || coalesce(': ' || reason, '') {HOLDING}"
        ),
        [pause_clock()],
        |row| row.get(0),
    )
    .optional()
}

/// The socket line of `POST /api/seen`: `{"seen": {"person": ..., "at": ...}}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenLine {
    pub seen: Visit,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visit {
    pub person: String,
    pub at: jiff::Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<i64>,
}

/// Records that `person` looked at the desk at `at`, so its Since you looked starts there, or at
/// task `task`, which clears that task's changed mark. Whole seconds, as inbox times are: the desk
/// lists events from the visit's second on, so an event in that second shows again rather than
/// never.
pub fn seen(db: &Connection, visit: &Visit) -> rusqlite::Result<String> {
    let (person, at) = (
        &visit.person,
        visit.at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
    );
    let Some(task) = visit.task else {
        db.execute(
            "INSERT INTO visits (person, seen) VALUES (?1, ?2)
             ON CONFLICT (person) DO UPDATE SET seen = ?2",
            [person, &at],
        )?;
        return Ok(format!("{person} looked at {at}"));
    };
    db.execute(
        "INSERT INTO task_visits (person, task, seen) VALUES (?1, ?2, ?3)
         ON CONFLICT (person, task) DO UPDATE SET seen = ?3",
        params![person, task, at],
    )?;
    Ok(format!("{person} looked at task {task} at {at}"))
}

/// The desk's line while admissions are paused, `paused since <since>[ until <end>][: <reason>]`,
/// and the pause's end.
pub fn pause_banner(db: &Connection) -> rusqlite::Result<Option<(String, Option<String>)>> {
    db.query_row(
        &format!(
            "SELECT 'paused since ' || since || coalesce(' until ' || until, '')
               || coalesce(': ' || reason, ''), until {HOLDING}"
        ),
        [pause_clock()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// The task whose live run holds `agent`'s shared session, which runs one turn at a time.
fn serving(db: &Connection, agent: &str) -> rusqlite::Result<Option<i64>> {
    db.query_row(
        "SELECT task FROM runs WHERE agent = ?1 AND ended IS NULL",
        [agent],
        |row| row.get(0),
    )
    .optional()
}

/// The memory and disk the agents of live runs declared and do not use yet, plus every held memory
/// grant in full. A run's use is its scope's memory, which measured free memory already leaves out.
/// A run with no scope keeps its whole declaration until it ends.
pub(crate) fn promised(db: &Connection, factory: &Factory) -> rusqlite::Result<room::Need> {
    let mut live = Vec::new();
    let promised = promised_with(db, factory, None, |run, tmux, session| {
        live.push((run, session.to_owned()));
        crate::usage::memory(run, tmux, session)
    })?;
    crate::usage::keep(db, &live);
    Ok(promised)
}

/// `promised` without the runs of task `except`, with `used` measuring what a live run, its tmux
/// session and harness session, uses.
pub(crate) fn promised_with(
    db: &Connection,
    factory: &Factory,
    except: Option<i64>,
    mut used: impl FnMut(i64, &str, &str) -> Option<u64>,
) -> rusqlite::Result<room::Need> {
    let held: i64 = db.query_row(
        "SELECT coalesce(sum(bytes), 0) FROM grants WHERE state = 'held'",
        [],
        |row| row.get(0),
    )?;
    let mut statement = db.prepare(
        "SELECT id, agent, tmux, session FROM runs WHERE ended IS NULL AND task IS NOT ?1
         AND harness IS NOT 'claude-cloud'",
    )?;
    // A run recorded before schema 5 has no agent.
    let mut runs = statement.query_map([except], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    // A granted command may not have allocated yet, so a held grant counts in full.
    let held = room::Need {
        memory: held as u64,
        disk: 0,
    };
    runs.try_fold(held, |sum, run| {
        let (id, agent, tmux, session) = run?;
        let agent = agent.and_then(|name| factory.agents.get(&name));
        let need = room::need(agent.map(|agent| &agent.value));
        Ok(sum.plus(room::unused(need, used(id, &tmux, &session))))
    })
}

/// A task at a code step, whose action the daemon runs.
pub(crate) struct Due {
    pub task: i64,
    pub workflow: String,
    pub step: String,
    pub trigger: String,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    /// From `priory trigger try`: no irreversible step runs, whatever the trigger says.
    pub staged: bool,
}

/// The queued or ready tasks at a code step, oldest first.
pub(crate) fn actionable(
    db: &Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<Vec<Due>> {
    let mut statement = db.prepare(
        "SELECT id, workflow, step, trigger, branch, worktree, repo,
           EXISTS (SELECT 1 FROM staged_tasks WHERE staged_tasks.task = tasks.id) FROM tasks
         WHERE state = 'ready' OR state = 'queued' AND NOT ?1
         ORDER BY id",
    )?;
    let tasks = statement.query_map([is_paused(db)?], |row| {
        Ok(Due {
            task: row.get(0)?,
            workflow: row.get(1)?,
            step: row.get(2)?,
            trigger: row.get(3)?,
            branch: row.get(4)?,
            worktree: row.get(5)?,
            repo: row.get(6)?,
            staged: row.get(7)?,
        })
    })?;
    let mut due = Vec::new();
    for task in tasks {
        let task = task?;
        let code = workflows
            .get(&task.workflow)
            .and_then(|workflow| workflow.value.step(&task.step))
            .is_some_and(|step| step.decides == priory_factory::factory::Decider::Code);
        if code {
            due.push(task);
        }
    }
    Ok(due)
}

/// Records the process group of `run` action `id` and its start time, so a restarted daemon kills
/// it and never a process that reused its pid.
pub(crate) fn command_spawned(
    db: &Connection,
    id: i64,
    pid: u32,
    started: Option<i64>,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE actions SET pid = ?2, pid_started = ?3 WHERE id = ?1",
        params![id, pid, started],
    )?;
    Ok(())
}

/// Whether action `id`'s command is still wanted. A `run` action is its task's current attempt: the
/// task runs the action's step, and no later action exists, as one a cancel and revive would start.
/// An answer's command belongs to the task's generation it was answered in, while the task is active,
/// whatever the task does meanwhile.
pub(crate) const CURRENT_COMMAND: &str = "SELECT CASE actions.action
     WHEN 'answer' THEN tasks.generation IS actions.generation
       AND tasks.state NOT IN ('done', 'failed', 'dropped')
     ELSE tasks.state = 'running'
       AND tasks.step = actions.step
       AND actions.id = (SELECT max(id) FROM actions AS later WHERE later.task = actions.task) END
   FROM actions JOIN tasks ON tasks.id = actions.task WHERE actions.id = ?1";

pub(crate) fn command_wanted(db: &Connection, id: i64) -> rusqlite::Result<bool> {
    db.query_row(CURRENT_COMMAND, [id], |row| row.get(0))
}

/// The answers whose command waits to start: stored, never spawned, so never run.
pub(crate) fn unstarted_answers(db: &Connection) -> rusqlite::Result<Vec<(i64, i64, String)>> {
    let mut statement = db.prepare(
        "SELECT id, task, command FROM actions
         WHERE action = 'answer' AND ended IS NULL AND pid IS NULL ORDER BY id",
    )?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

/// The answer commands a stopped daemon left running, each with its process group and that
/// group's start time when recorded.
pub(crate) fn orphan_answers(
    db: &Connection,
) -> rusqlite::Result<Vec<(i64, Option<crate::stall::Group>)>> {
    let mut statement = db.prepare(
        "SELECT id, pid, pid_started FROM actions
         WHERE action = 'answer' AND ended IS NULL AND pid IS NOT NULL",
    )?;
    statement
        .query_map([], |row| {
            let pid: Option<u32> = row.get(1)?;
            Ok((row.get(0)?, pid.zip(row.get(2)?)))
        })?
        .collect()
}

/// The `run` actions a stopped daemon left running, each with its process group and that group's
/// start time when both were recorded.
pub(crate) fn orphan_commands(
    db: &Connection,
) -> rusqlite::Result<Vec<(i64, Option<crate::stall::Group>)>> {
    let mut statement = db.prepare(
        "SELECT id, pid, pid_started FROM actions WHERE action = 'run' AND ended IS NULL",
    )?;
    statement
        .query_map([], |row| {
            let pid: Option<u32> = row.get(1)?;
            Ok((row.get(0)?, pid.zip(row.get(2)?)))
        })?
        .collect()
}

/// What the latest result of a task says for an action to describe its pull request or issue.
pub(crate) struct Described {
    pub summary: String,
    pub evidence: Option<String>,
    /// The branches of the stack to open, bottom first; none for the task's branch alone.
    pub branches: Option<Vec<String>>,
}

/// The summary, evidence and stack branches of the task's latest result.
pub(crate) fn last_result(db: &Connection, task: i64) -> rusqlite::Result<Option<Described>> {
    db.query_row(
        "SELECT summary, evidence, result_branches.branches FROM results
         LEFT JOIN result_branches USING (run) WHERE task = ?1 ORDER BY run DESC LIMIT 1",
        [task],
        |row| {
            let branches: Option<String> = row.get(2)?;
            Ok(Described {
                summary: row.get(0)?,
                evidence: row.get(1)?,
                branches: branches
                    .map(|branches| serde_json::from_str(&branches).expect("branches are JSON")),
            })
        },
    )
    .optional()
}

/// What a new run needs recorded before its tmux session starts.
pub(crate) struct NewRun<'a> {
    pub task: i64,
    pub step: &'a str,
    pub agent: &'a str,
    pub tmux: &'a str,
    pub session: &'a str,
    /// None for an investigator's task of a person's consult, which names no repository.
    pub repo: Option<&'a str>,
    /// None for an investigator's task, which works in an empty folder.
    pub branch: Option<&'a str>,
    pub worktree: &'a str,
    /// The step's prompt, for a fresh task. A ready task has its prompt queued.
    pub prompt: Option<&'a str>,
    /// How the step ends, which every prompt that wakes the task repeats.
    pub ending: &'a str,
    /// The session is the agent's shared one, which other tasks' runs resume too.
    pub shared: bool,
    /// What the agent's shared session starts with, which a later run compares its own against.
    pub definition: &'a str,
    /// The line telling a resumed shared session what changed in its agent.
    pub changed: Option<&'a str>,
    /// Derives the lane of a task again, once, now that its branch is known.
    pub lanes: &'a Lanes,
    /// A hash of the factory's skills and instructions the run gets, if any.
    pub kit_hash: Option<&'a str>,
    /// The kit commit the run gets, if any.
    pub kit_commit: Option<&'a str>,
    /// The debate the run takes a turn of. Its prompt carries no kept event: debaters judge, and
    /// the next step reads the events.
    pub debate: Option<i64>,
    /// The memories repository's commit the run gets, if any.
    pub memories_commit: Option<&'a str>,
    /// The harness that runs it, as `harness` in the agent's file names it.
    pub harness: &'a str,
    /// It resumes a session rather than starting one.
    pub resumes: bool,
    /// The sandbox of the task's workflow its agent starts in, if any.
    pub sandbox: Option<&'a str>,
    /// The detached checkout the run works in, if any.
    pub checkout: Option<&'a str>,
    /// The step's entry prompt, which a run in a detached checkout reads in each new conversation.
    pub instructions: Option<&'a str>,
    /// What a run in a detached checkout reads after the step's prompt: the checkout, the brief and
    /// the diff.
    pub review: Option<&'a str>,
}

/// The agent's shared session, once a run of it reached `SessionStart`, which every task resumes.
pub(crate) fn shared(db: &Connection, agent: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT session FROM shared_sessions WHERE agent = ?1
         AND EXISTS (SELECT 1 FROM runs WHERE runs.session = shared_sessions.session AND ready = 1)
         AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.session = shared_sessions.session
           AND ended_as = 'unresumed')",
        [agent],
        |row| row.get(0),
    )
    .optional()
}

/// The harness session of the task's latest run of `agent` that Claude started, which a new run of
/// that agent resumes.
pub(crate) fn resumable(
    db: &Connection,
    task: i64,
    agent: &str,
) -> rusqlite::Result<Option<String>> {
    db.query_row(
        // A session the agent once shared stays shared, so two tasks cannot both resume it, even
        // after a harness change gave the agent another shared session.
        "SELECT session FROM runs WHERE task = ?1 AND agent = ?2 AND ready = 1 AND debate IS NULL
         AND session NOT IN (SELECT session FROM shared_sessions)
         AND session NOT IN (SELECT session FROM runs GROUP BY session HAVING count(DISTINCT task) > 1)
         AND session NOT IN (SELECT session FROM runs WHERE ended_as = 'unresumed')
         -- A detached checkout's conversation ran in a folder that is gone.
         AND session NOT IN (SELECT session FROM runs JOIN run_checkouts ON run_checkouts.run = runs.id)
         ORDER BY id DESC LIMIT 1",
        params![task, agent],
        |row| row.get(0),
    )
    .optional()
}

/// The transcript an earlier run of `session` recorded, if any.
pub(crate) fn transcript(db: &Connection, session: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT transcript FROM runs WHERE session = ?1 AND transcript IS NOT NULL
         ORDER BY id DESC LIMIT 1",
        [session],
        |row| row.get(0),
    )
    .optional()
}

/// What the shared `session` started with, if it was recorded.
pub(crate) fn definition(db: &Connection, session: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT definition FROM shared_sessions WHERE session = ?1",
        [session],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

/// The harness's own id for `session`, when it differs from Priory's, as Codex's thread id does.
pub(crate) fn thread(db: &Connection, session: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT thread FROM runs WHERE session = ?1 AND thread IS NOT NULL ORDER BY id DESC LIMIT 1",
        [session],
        |row| row.get(0),
    )
    .optional()
}

/// Records a run and its first prompt: the step's prompt, if any, then the task's source event and
/// every event it kept that no prompt carried yet. Returns the run id.
pub(crate) fn start(db: &mut Connection, run: &NewRun) -> rusqlite::Result<i64> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // A new process replaces a kept one, in the same tmux session the start kills.
    tx.execute("DELETE FROM kept_runs WHERE task = ?1", [run.task])?;
    tx.execute(
        "INSERT INTO runs (task, step, agent, tmux, session, kit_hash, kit_commit, memories_commit,
           debate, harness, resumes, sandbox)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            run.task,
            run.step,
            run.agent,
            run.tmux,
            run.session,
            run.kit_hash,
            run.kit_commit,
            run.memories_commit,
            run.debate,
            run.harness,
            run.resumes,
            run.sandbox
        ],
    )?;
    let id = tx.last_insert_rowid();
    if let Some(checkout) = run.checkout {
        tx.execute(
            "INSERT INTO run_checkouts (run, path) VALUES (?1, ?2)",
            params![id, checkout],
        )?;
    }
    tx.execute(
        "UPDATE tasks SET state = 'running', branch = ?2, worktree = ?3, reason = NULL, ending = ?4,
           retired = NULL
         WHERE id = ?1",
        params![run.task, run.branch, run.worktree, run.ending],
    )?;
    let (key, team, project, derived): (String, Option<String>, Option<String>, bool) = tx
        .query_row(
            "SELECT key, team, project, lane_derived FROM tasks WHERE id = ?1",
            [run.task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
    if derived {
        let lane = run.lanes.lane(&Subject {
            key: &key,
            team: team.as_deref(),
            project: project.as_deref(),
            branch: run.branch,
        });
        tx.execute(
            "UPDATE tasks SET lane = ?2, lane_derived = 0 WHERE id = ?1",
            params![run.task, lane],
        )?;
    }
    if let (Some(repo), Some(branch)) = (run.repo, run.branch) {
        tx.execute(
            "INSERT OR IGNORE INTO owns (task, resource) VALUES (?1, ?2)",
            params![run.task, route::branch(repo, branch)],
        )?;
    }
    first_prompt(
        &tx,
        run.task,
        run.prompt,
        run.review,
        run.debate,
        run.instructions,
    )?;
    if run.shared {
        share(&tx, run)?;
    }
    tx.commit()?;
    Ok(id)
}

/// Queues a new run's first prompt: `prompt`, if any, then `review`, the task's events no prompt
/// carried yet and the says held for it. A run that resumes a conversation reads them with the
/// prompt that woke it.
pub(crate) fn first_prompt(
    tx: &Transaction,
    task: i64,
    prompt: Option<&str>,
    review: Option<&str>,
    debate: Option<i64>,
    instructions: Option<&str>,
) -> rusqlite::Result<()> {
    let mut text = prompt.unwrap_or_default().to_owned();
    if let Some(review) = review {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(review);
    }
    let unread = match debate {
        Some(_) => Vec::new(),
        None => unread(tx, task, true, None)?,
    };
    for (_, _, line) in &unread {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(line);
    }
    let events: Vec<i64> = unread.iter().map(|(seq, _, _)| *seq).collect();
    if crate::triage::any(tx, &events)? {
        text = format!("{text}\n{}", crate::triage::RULE);
    }
    if let Some(pending) = crate::decision::pending(tx, task)? {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&pending);
    }
    let held = match debate {
        Some(_) => Vec::new(),
        None => {
            crate::news::expire(tx, task)?;
            held(tx, task)?
        }
    };
    for (_, said) in &held {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(said);
    }
    // A resumed run reads what waited for it with the prompt that woke it, in its first turn.
    let entry: Option<i64> = match prompt {
        None if !text.is_empty() => tx.query_row(
            "SELECT min(id) FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0",
            [task],
            |row| row.get(0),
        )?,
        _ => None,
    };
    // A new conversation that an answer, a wait or a lost run starts lacks the step's prompt.
    let lead = match (prompt, instructions, entry) {
        (None, Some(instructions), Some(entry)) => {
            let queued: String =
                tx.query_row("SELECT text FROM outbox WHERE id = ?1", [entry], |row| {
                    row.get(0)
                })?;
            (!queued.contains(instructions)).then_some(instructions)
        }
        (None, Some(instructions), None) => Some(instructions),
        _ => None,
    };
    if !text.is_empty() {
        let prompt = match entry {
            Some(entry) => {
                tx.execute(
                    "UPDATE outbox SET text = coalesce(?3 || char(10), '') || text || char(10) || ?2
                     WHERE id = ?1",
                    params![entry, text, lead],
                )?;
                entry
            }
            None => {
                if let Some(lead) = lead {
                    text = format!("{lead}\n{text}");
                }
                tx.execute(
                    "INSERT INTO outbox (task, text) VALUES (?1, ?2)",
                    params![task, text],
                )?;
                tx.last_insert_rowid()
            }
        };
        carry(tx, task, prompt, &unread)?;
        for (id, _) in &held {
            tx.execute(
                "UPDATE inbox SET outbox = ?1 WHERE outbox = ?2",
                params![prompt, id],
            )?;
            tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        }
    }
    Ok(())
}

/// The task's brief: its plan's fields, else its source event as its first prompt carried it.
pub(crate) fn brief(db: &mut Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let tx = db.transaction()?;
    let plan = crate::tools::plan_text(&tx, task)?;
    if plan.is_some() {
        return Ok(plan);
    }
    let source: Option<(String, Option<String>, String)> = tx
        .query_row(
            "SELECT type, subject, data FROM inbox WHERE id = (SELECT source FROM tasks WHERE id = ?1)",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    source
        .map(|(kind, subject, data)| requested(&tx, task, &kind, subject.as_deref(), &data))
        .transpose()
}

/// The texts held for `task`, such as what a person said during a debate or a pair's line, by
/// outbox id. Its next run outside a debate reads them with its first prompt.
fn held(tx: &Transaction, task: i64) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut statement =
        tx.prepare("SELECT id, text FROM outbox WHERE task = ?1 AND state = 'held' ORDER BY id")?;
    statement
        .query_map([task], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// Each event `task` kept that no prompt carries, by seq, with whether a subscription delivered it
/// (its inbox entry belongs to another task) and its line: its own kept events, those a
/// subscription kept for it, and with `source` its source event, leaving out `except` and each item
/// that waits for the person's call.
pub(crate) fn unread(
    tx: &Transaction,
    task: i64,
    source: bool,
    except: Option<i64>,
) -> rusqlite::Result<Vec<(i64, bool, String)>> {
    let pending = crate::decision::PENDING;
    let mut statement = tx.prepare(&format!(
        "SELECT seq, 0, type, subject, data, id = (SELECT source FROM tasks WHERE id = ?1)
         FROM inbox WHERE outbox IS NULL AND seq IS NOT ?3 AND NOT {pending}
           AND ((task = ?1 AND outcome = 'kept')
             OR (?2 AND id = (SELECT source FROM tasks WHERE id = ?1)))
         UNION ALL
         SELECT inbox.seq, 1, inbox.type, inbox.subject, inbox.data, 0
         FROM subscription_deliveries AS heard JOIN inbox ON inbox.seq = heard.seq
         WHERE heard.task = ?1 AND heard.outcome = 'kept' AND heard.outbox IS NULL
           AND heard.seq IS NOT ?3 AND NOT {pending}
         ORDER BY 1"
    ))?;
    let mut rows = statement.query(params![task, source, except])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let (kind, subject) = (row.get::<_, String>(2)?, row.get::<_, Option<String>>(3)?);
        let data = row.get::<_, String>(4)?;
        let line = match row.get::<_, bool>(5)? {
            true => requested(tx, task, &kind, subject.as_deref(), &data)?,
            false => line(&kind, subject.as_deref(), &data),
        };
        events.push((row.get(0)?, row.get(1)?, line));
    }
    Ok(events)
}

/// The line of `task`'s source event, as its first prompt had it; empty without an event.
pub(crate) fn source(tx: &Transaction, task: i64) -> rusqlite::Result<String> {
    let event = tx
        .query_row(
            "SELECT type, subject, data FROM inbox
             WHERE id = (SELECT source FROM tasks WHERE id = ?1)",
            [task],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    match event {
        Some((kind, subject, data)) => requested(tx, task, &kind, subject.as_deref(), &data),
        None => Ok(String::new()),
    }
}

/// The line of `task`'s source event, with the title and text its trigger's `pre` script gave in
/// place of the event's, and the context it added after it.
fn requested(
    tx: &Transaction,
    task: i64,
    kind: &str,
    subject: Option<&str>,
    data: &str,
) -> rusqlite::Result<String> {
    let (title, text, context, by): (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = tx.query_row(
        "SELECT pre_title, pre_text, pre_context, pre_script FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let mut said = match (
        &title,
        &text,
        serde_json::from_str::<serde_json::Value>(data),
    ) {
        (None, None, _) | (_, _, Err(_)) => line(kind, subject, data),
        (_, _, Ok(mut value)) => {
            if let Some(title) = title {
                value["title"] = serde_json::json!(title);
            }
            if let Some(text) = text {
                let field = ["text", "body", "description", "prompt"]
                    .into_iter()
                    .find(|field| value[*field].is_string())
                    .unwrap_or("text");
                value[field] = serde_json::json!(text);
            }
            line(kind, subject, &value.to_string())
        }
    };
    if let Some(context) = context {
        let by = by.unwrap_or_default();
        said.push_str(&format!(
            "\nContext from the trigger's pre script {by}:\n{context}"
        ));
    }
    said.push_str(&intent(tx, task)?);
    Ok(said)
}

/// The lines of the brief that carry the intent and the no-op cases of `task`'s trigger, if it
/// named any.
fn intent(tx: &Transaction, task: i64) -> rusqlite::Result<String> {
    let (intent, noop): (Option<String>, Option<String>) = tx.query_row(
        "SELECT intent, noop FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let mut said = String::new();
    if let Some(intent) = intent {
        said.push_str(&format!("\nThe trigger's intent: {intent}"));
    }
    let noop: Vec<String> = noop
        .and_then(|noop| serde_json::from_str(&noop).ok())
        .unwrap_or_default();
    if !noop.is_empty() {
        said.push_str(
            "\nIf one of these cases holds, raise no ask and write nothing: end the step with a result that names the case.",
        );
        for case in noop {
            said.push_str(&format!("\n- {case}"));
        }
    }
    Ok(said)
}

/// Records that prompt `outbox` carries the `unread` events of `task`.
pub(crate) fn carry(
    tx: &Transaction,
    task: i64,
    outbox: i64,
    unread: &[(i64, bool, String)],
) -> rusqlite::Result<()> {
    for (seq, heard, _) in unread {
        if *heard {
            tx.execute(
                "UPDATE subscription_deliveries SET outbox = ?1 WHERE seq = ?2 AND task = ?3",
                params![outbox, seq, task],
            )?;
        } else {
            tx.execute(
                "UPDATE inbox SET outbox = ?1 WHERE seq = ?2",
                params![outbox, seq],
            )?;
        }
    }
    Ok(())
}

/// Records the run's session as its agent's shared one, and names the task in its first prompt.
fn share(tx: &Transaction, run: &NewRun) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO shared_sessions (agent, session, definition) VALUES (?1, ?2, ?3)
         ON CONFLICT (agent) DO UPDATE SET session = excluded.session, definition = excluded.definition",
        params![run.agent, run.session, run.definition],
    )?;
    let (key, trigger): (String, String) = tx.query_row(
        "SELECT key, trigger FROM tasks WHERE id = ?1",
        [run.task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let intro = format!(
        "This is task {} ({key}), from trigger {trigger}, in the worktree {}. Earlier turns of this conversation may belong to other tasks.",
        run.task, run.worktree
    );
    let intro = match run.changed {
        Some(changed) => format!("{changed}\n{intro}"),
        None => intro,
    };
    let prepended = tx.execute(
        "UPDATE outbox SET text = ?2 || char(10) || text WHERE id =
         (SELECT min(id) FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0)",
        params![run.task, intro],
    )?;
    if prepended == 0 {
        tx.execute(
            "INSERT INTO outbox (task, text) VALUES (?1, ?2)",
            params![run.task, intro],
        )?;
    }
    Ok(())
}

/// Queues again the prompt `run` was launched with when it never reached `SessionStart`, so it never
/// took it.
pub(crate) fn requeue_unready(tx: &Transaction, run: i64) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE outbox SET state = 'queued', run = NULL, attempted = NULL
         WHERE run = ?1 AND state IN ('attempted', 'uncertain') AND (SELECT NOT ready FROM runs WHERE id = ?1)",
        [run],
    )
    .map(drop)
}

/// Blocks `task` with `reason`, ending its live run first as `ended_as`, if it has one, after reading
/// its transcript.
pub(crate) fn block(
    db: &mut Connection,
    trace: &Trace,
    task: i64,
    ended_as: &str,
    reason: &str,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let live = tx
        .query_row(
            "SELECT id FROM runs WHERE task = ?1 AND ended IS NULL",
            [task],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    if let Some(run) = live {
        // The step goes on after a resume, so the turn cut short still counts toward it.
        crate::trace::account(&tx, trace, run, None)?;
        requeue_unready(&tx, run)?;
    }
    tx.execute(
        &format!("UPDATE runs SET ended = {NOW}, ended_as = ?2 WHERE task = ?1 AND ended IS NULL"),
        params![task, ended_as],
    )?;
    // A run that started without its `.envrc` keeps saying so, since that may be why it stopped.
    tx.execute(
        "UPDATE tasks SET state = 'blocked', reason = ?2 || coalesce('; ' || CASE
           WHEN ?3 AND instr(reason, ?4) = 1 THEN reason END, '')
         WHERE id = ?1",
        params![task, reason, live.is_some(), WITHOUT_ENVRC],
    )?;
    tx.commit()
}

/// How many tasks are queued or ready to start a run.
pub(crate) fn waiting(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT count(*) FROM tasks WHERE state IN ('queued', 'ready')",
        [],
        |row| row.get(0),
    )
}

pub(crate) struct LiveRun {
    pub id: i64,
    pub task: i64,
    pub step: String,
    pub agent: String,
    pub workflow: String,
    pub tmux: String,
    pub session: String,
    pub worktree: Option<String>,
    /// Its `SessionStart` arrived.
    pub ready: bool,
    /// The seconds since it started, while no `SessionStart` arrived.
    pub waited: Option<i64>,
    /// The name of the harness it started in, whatever its agent's is now.
    pub harness: Option<String>,
    /// 1 when it started under `direnv exec`, 2 once direnv failed and it started without, else 0.
    pub direnv: i64,
    /// It resumed a session rather than starting one.
    pub resumes: bool,
    /// How long its current turn has run, in seconds.
    pub turn: Option<i64>,
    /// Claude's message for the permission prompt it shows, if any.
    pub prompted: Option<String>,
}

/// How many seconds a harness gets to reach `SessionStart`.
pub(crate) const READY_WITHIN: i64 = 60;

/// `READY_WITHIN` for a harness with recorded trust, which is slow, not stuck on the trust dialog.
const TRUSTED_READY_WITHIN: i64 = 180;

/// How many seconds direnv gets to load an `.envrc`, which may build a cold nix shell first.
const DIRENV_READY_WITHIN: i64 = 600;

/// The window that a run started `waited` seconds ago, without `SessionStart`, ran past, if any.
/// Under direnv its harness's window counts from `handed`, the seconds since direnv handed over.
pub(crate) fn late(waited: i64, direnv: bool, handed: Option<i64>, trusted: bool) -> Option<i64> {
    let harness = if trusted {
        TRUSTED_READY_WITHIN
    } else {
        READY_WITHIN
    };
    let (past, within) = match (direnv, handed) {
        (false, _) => (waited >= harness, harness),
        (true, None) => (waited >= DIRENV_READY_WITHIN, DIRENV_READY_WITHIN),
        // The run can write the marker's time, so the whole start has a limit of its own.
        (true, Some(handed)) => (
            handed >= harness || waited >= DIRENV_READY_WITHIN + harness,
            harness,
        ),
    };
    past.then_some(within)
}

/// How the reason of a task whose run started without its `.envrc` begins.
const WITHOUT_ENVRC: &str = "started without its .envrc: ";

/// Says on `task` that its run started without its `.envrc`, and why.
pub(crate) fn without_envrc(db: &Connection, task: i64, why: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1",
        params![task, format!("{WITHOUT_ENVRC}{why}")],
    )?;
    Ok(())
}

/// Marks run `run` as started under direnv (1), or as started without its `.envrc` after direnv
/// failed (2).
pub(crate) fn direnv(db: &Connection, run: i64, state: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE runs SET direnv = ?2 WHERE id = ?1",
        params![run, state],
    )?;
    Ok(())
}

pub(crate) fn live(db: &Connection) -> rusqlite::Result<Vec<LiveRun>> {
    let mut statement = db.prepare(
        "SELECT runs.id, runs.task, runs.step, tasks.workflow, runs.tmux, runs.session, tasks.worktree,
         CASE WHEN NOT runs.ready THEN unixepoch('now') - unixepoch(runs.started) END,
         unixepoch('now') - unixepoch(runs.turn), runs.prompted, coalesce(runs.agent, ''), runs.ready,
         coalesce(runs.direnv, 0), runs.harness, coalesce(runs.resumes, 0)
         FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.ended IS NULL ORDER BY runs.id",
    )?;
    statement
        .query_map([], |row| {
            Ok(LiveRun {
                id: row.get(0)?,
                task: row.get(1)?,
                step: row.get(2)?,
                workflow: row.get(3)?,
                tmux: row.get(4)?,
                session: row.get(5)?,
                worktree: row.get(6)?,
                waited: row.get(7)?,
                turn: row.get(8)?,
                prompted: row.get(9)?,
                agent: row.get(10)?,
                ready: row.get(11)?,
                direnv: row.get(12)?,
                harness: row.get(13)?,
                resumes: row.get(14)?,
            })
        })?
        .collect()
}

/// A signal from a run's harness, as `priory hook` sends it on the socket.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Signal {
    pub event: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The session transcript Claude names in every hook.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
    /// The harness's own session id, when it chose one apart from `session`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// Why `SessionStart` fired, such as `startup` or `compact`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Applies a hook signal: the run is idle after `SessionStart` or `Stop`, and busy after
/// `UserPromptSubmit`, which also confirms its attempted prompt when the submitted text matches.
/// After `Stop`, the task moves on by the run's result or ask. The hook's call id `call` is taken
/// in the same transaction, so a daemon killed before it commits leaves the spooled signal to the
/// next daemon. Returns a tmux session to kill.
pub(crate) fn signal(
    db: &mut Connection,
    signal: &Signal,
    call: Option<&str>,
    trace: &Trace,
    watched: &dyn Fn(&str) -> bool,
) -> rusqlite::Result<Option<String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(call) = call {
        crate::calls::take(&tx, call)?;
    }
    let Some(run) = tx
        .query_row(
            "SELECT id FROM runs WHERE session = ?1 AND ended IS NULL",
            [&signal.session],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    else {
        let kill = crate::idle::signal(&tx, signal)?;
        tx.commit()?;
        return Ok(kill);
    };
    tx.execute(
        &format!("UPDATE runs SET signaled = {NOW} WHERE id = ?1"),
        [run],
    )?;
    let mut kill = None;
    match signal.event.as_str() {
        // Claude also fires it for its own compaction mid-turn; Codex 0.170 only with the next turn.
        "SessionStart" | "PostCompact"
            if signal.event == "PostCompact" || signal.source.as_deref() == Some("compact") =>
        {
            crate::tools::compacted(&tx, trace, run, false)?;
        }
        "SessionStart" => {
            tx.execute(
                "UPDATE runs SET idle = 1, ready = 1, turn = NULL, nudgeable = 0, thread = coalesce(?2, thread),
                   session_started = coalesce(session_started, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
                 WHERE id = ?1",
                params![run, signal.thread],
            )?;
            let context = crate::trace::begin(&tx, trace, run, signal.transcript.as_deref())?;
            // A resumed session may already be past `compactAt`, as when every task ends in one result.
            crate::tools::overflow(&tx, &signal.session, &context, trace)?;
        }
        "Stop" => {
            tx.execute("UPDATE runs SET idle = 1, turn = NULL WHERE id = ?1", [run])?;
            let context = crate::trace::account(&tx, trace, run, signal.transcript.as_deref())?;
            crate::gauge::after(&tx, trace, run, context.0)?;
            // A run marked for a hold or an urgent wake ends here; its resumed session compacts instead.
            if crate::hold::stops(&tx, run, trace.factory)? {
                kill = crate::tools::stop_marked(
                    &tx,
                    &signal.session,
                    trace,
                    crate::tools::Stopped::Held,
                )?;
            } else if let Some(head) = crate::preempt::due(&tx, run, watched)? {
                kill = crate::tools::stop_marked(
                    &tx,
                    &signal.session,
                    trace,
                    crate::tools::Stopped::For(head),
                )?;
            // The run settles its ask or wait once its compact is typed, so it never sleeps past it.
            // A result carried into the next step on this process compacts there. A run whose gate
            // grades waits, idle, for the verdict, which settles it and compacts from its reading.
            } else if crate::gates::grading(&tx, run)?.is_some() {
                crate::gauge::keep(&tx, &signal.session, &context)?;
                kill = crate::tools::held_stop(&tx, &signal.session, trace)?;
            } else if !crate::tools::overflow(&tx, &signal.session, &context, trace)? {
                kill = crate::tools::stop(&tx, &signal.session, trace)?;
                crate::tools::overflow(&tx, &signal.session, &context, trace)?;
            }
            tx.execute("UPDATE runs SET nudgeable = 0 WHERE id = ?1", [run])?;
        }
        "UserPromptSubmit" => {
            tx.execute(
                &format!("UPDATE runs SET idle = 0, turn = {NOW}, nudgeable = 0 WHERE id = ?1"),
                [run],
            )?;
            // A `/compact` fires no UserPromptSubmit, so this turn started after one still typed.
            tx.execute(
                "UPDATE gauge_compactions SET interrupted = 1 WHERE outbox IN (SELECT id FROM outbox
                 WHERE run = ?1 AND compact = 1 AND state IN ('attempted', 'uncertain'))",
                [run],
            )?;
            let attempted = tx
                .query_row(
                    "SELECT id, text, nudge FROM outbox WHERE run = ?1 AND state IN ('attempted', 'uncertain')
                     AND compact = 0",
                    [run],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, bool>(2)?,
                        ))
                    },
                )
                .optional()?;
            if let Some((id, text, nudge)) = attempted
                && signal.prompt.as_deref().is_some_and(|prompt| {
                    pasted(prompt)
                        .split_whitespace()
                        .eq(priory_runtime::runtime::typable(&text).split_whitespace())
                })
            {
                tx.execute(
                    &format!(
                        "UPDATE outbox SET state = 'confirmed', confirmed = {CONFIRMED} WHERE id = ?1"
                    ),
                    [id],
                )?;
                tx.execute(
                    "UPDATE runs SET nudgeable = ?2 WHERE id = ?1",
                    params![run, !nudge],
                )?;
            }
        }
        "PermissionPrompt" => {
            tx.execute(
                "UPDATE runs SET prompted = coalesce(?2, 'a permission prompt') WHERE id = ?1",
                params![run, signal.message],
            )?;
        }
        _ => {}
    }
    tx.commit()?;
    Ok(kill)
}

/// The prompt inside the `pasted_content` tag that Claude Code 2.1.328 wraps a paste in, before its
/// hook sees it; `prompt` itself when it has no such tag.
fn pasted(prompt: &str) -> &str {
    prompt
        .trim()
        .strip_prefix("<pasted_content")
        .and_then(|rest| rest.split_once('>'))
        .and_then(|(attributes, body)| body.strip_suffix(&format!("</pasted_content{attributes}>")))
        .unwrap_or(prompt)
}

/// A prompt marked `attempted`, to type into its run's tmux session.
pub(crate) struct Attempt {
    pub outbox: i64,
    pub tmux: String,
    pub session: String,
    pub text: String,
    pub compact: bool,
}

/// How long after its `SessionStart` a run first gets a prompt. Claude fires the hook before its
/// input reads keys, and takes keys that wait for it, an Enter among them, as one paste.
const SETTLE: &str = "1 seconds";

/// Marks the oldest queued prompt of an idle live run `attempted` and the run busy, in one
/// transaction, before anything is typed. A gauge `/compact` goes ahead once the run's
/// process took a prompt: in this run, or in the run it carries on from, which has no
/// `SessionStart` of its own. So a new process's first prompt is never one. A task with an attempted or uncertain prompt gets none
/// while the process it went to may still hold its text: its run is live, as a run carried into the
/// next step takes over the prompts of the run it continues. A run whose keyboard a person holds
/// gets none until the grant ends, a run gets none within `SETTLE` of its `SessionStart`, and a task
/// gets none while a person's picks on its report may still come (`sections::PICKS`).
pub(crate) fn attempt(db: &mut Connection) -> rusqlite::Result<Option<Attempt>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let next = tx
        .query_row(
            &format!("SELECT outbox.id, runs.id, runs.tmux, runs.session, outbox.text, outbox.compact FROM runs
             JOIN outbox ON outbox.task = runs.task AND outbox.state = 'queued'
             WHERE runs.ended IS NULL AND runs.idle = 1 AND runs.harness IS NOT 'claude-cloud'
             AND (runs.session_started IS NULL
               OR julianday(runs.session_started) <= julianday('now', '-{SETTLE}'))
             AND NOT EXISTS (SELECT 1 FROM gates WHERE gates.run = runs.id AND gates.state = 'grading')
             AND NOT EXISTS (SELECT 1 FROM pick_windows WHERE pick_windows.task = runs.task
               AND julianday(pick_windows.until) > julianday('now'))
             AND NOT EXISTS (
               SELECT 1 FROM outbox AS open JOIN runs AS typed ON typed.id = open.run
               WHERE open.task = runs.task AND open.state IN ('attempted', 'uncertain')
               AND typed.ended IS NULL)
             AND NOT EXISTS (SELECT 1 FROM keyboard_grants AS held WHERE held.run = runs.id
               AND held.ended IS NULL AND julianday(held.ends) > julianday('now'))
             ORDER BY EXISTS (SELECT 1 FROM gauge_compactions AS gauge
               WHERE gauge.outbox = outbox.id) AND (runs.session_started IS NULL
               OR EXISTS (SELECT 1 FROM outbox AS typed
                 WHERE typed.run = runs.id AND typed.state = 'confirmed')) DESC, outbox.id LIMIT 1"),
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(1)?,
                    Attempt {
                        outbox: row.get(0)?,
                        tmux: row.get(2)?,
                        session: row.get(3)?,
                        text: row.get(4)?,
                        compact: row.get(5)?,
                    },
                ))
            },
        )
        .optional()?;
    let Some((run, attempt)) = next else {
        return Ok(None);
    };
    let outbox = attempt.outbox;
    tx.execute(
        &format!(
            "UPDATE outbox SET state = 'attempted', run = ?2, attempted = {NOW} WHERE id = ?1"
        ),
        params![outbox, run],
    )?;
    // No UserPromptSubmit may stamp a compaction's turn, so its step timeout starts here.
    tx.execute(
        &format!(
            "UPDATE runs SET idle = 0,
             turn = CASE WHEN (SELECT compact FROM outbox WHERE id = ?2) THEN {NOW} ELSE turn END
             WHERE id = ?1"
        ),
        [run, outbox],
    )?;
    tx.commit()?;
    Ok(Some(attempt))
}

/// Where a pasted prompt stands while the daemon waits for its `UserPromptSubmit`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Delivery {
    /// No longer `attempted`: confirmed, withdrawn or already `uncertain`.
    Settled,
    /// Its run ended before a submit confirmed it.
    Ended,
    /// Its run is in a turn the prompt did not start, such as one Claude starts for a finished
    /// background task. An Enter there would not submit the paste.
    Busy,
    /// Its run is between turns, so an Enter submits the paste.
    Idle,
}

/// Where the attempted prompt `outbox` stands. A `/compact` stamps its turn when attempted and
/// fires no `UserPromptSubmit`, so it reads `Busy` until it settles.
pub(crate) fn delivery(db: &Connection, outbox: i64) -> rusqlite::Result<Delivery> {
    Ok(db
        .query_row(
            "SELECT outbox.state = 'attempted', runs.ended IS NOT NULL, runs.turn IS NOT NULL
             FROM outbox JOIN runs ON runs.id = outbox.run WHERE outbox.id = ?1",
            [outbox],
            |row| match (row.get(0)?, row.get(1)?, row.get(2)?) {
                (false, _, _) => Ok(Delivery::Settled),
                (true, true, _) => Ok(Delivery::Ended),
                (true, false, true) => Ok(Delivery::Busy),
                (true, false, false) => Ok(Delivery::Idle),
            },
        )
        .optional()?
        .unwrap_or(Delivery::Settled))
}

/// Whether a person holds the keyboard of the run the prompt `outbox` was pasted into.
pub(crate) fn keyboard_held(db: &Connection, outbox: i64) -> rusqlite::Result<bool> {
    db.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM outbox JOIN runs ON runs.id = outbox.run
               WHERE outbox.id = ?1 AND {})",
            crate::preempt::KEYBOARD_HELD
        ),
        [outbox],
        |row| row.get(0),
    )
}

/// Marks the attempted prompt `outbox` `uncertain`: Enter was pressed twice and no
/// `UserPromptSubmit` came, so its text may still sit in the agent's input.
pub(crate) fn unconfirmed(db: &Connection, outbox: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE outbox SET state = 'uncertain' WHERE id = ?1 AND state = 'attempted'",
        [outbox],
    )?;
    Ok(())
}

/// Marks the task's oldest queued prompt `attempted` by `run`, which takes it as its first prompt
/// at launch, and returns its text.
pub(crate) fn claim(db: &mut Connection, run: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &format!(
            "UPDATE outbox SET state = 'attempted', run = ?1, attempted = {NOW} WHERE id =
             (SELECT min(outbox.id) FROM outbox JOIN runs ON runs.task = outbox.task
              WHERE runs.id = ?1 AND outbox.state = 'queued' AND outbox.compact = 0)
             RETURNING text"
        ),
        [run],
        |row| row.get(0),
    )
    .optional()
}

/// The tmux sessions and harness sessions of ended runs that no live or kept run carries on in
/// that tmux session. A shared harness session lives on in another task's tmux session.
pub(crate) fn ended_sessions(
    db: &Connection,
) -> rusqlite::Result<std::collections::BTreeSet<(String, String)>> {
    let mut statement = db.prepare(
        "SELECT DISTINCT tmux, session FROM runs WHERE ended IS NOT NULL
         AND (tmux, session) NOT IN (SELECT tmux, session FROM runs WHERE ended IS NULL)
         AND (tmux, session) NOT IN (SELECT runs.tmux, runs.session FROM kept_runs
           JOIN runs ON runs.id = kept_runs.run)",
    )?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// After a restart, a prompt attempted but never confirmed may or may not have been typed.
pub(crate) fn uncertain(db: &Connection) -> rusqlite::Result<usize> {
    db.execute(
        "UPDATE outbox SET state = 'uncertain' WHERE state = 'attempted'",
        [],
    )
}

/// The socket line of `POST /api/tasks/{id}/move`: `{"move": {...}}`, `priory move` with its
/// `--expected`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveLine {
    pub r#move: Move,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    pub task: i64,
    pub band: Option<String>,
    pub place: Option<Place>,
    pub expected: i64,
}

/// Applies a move line as `priory move` does, and says what moved where. A line with neither a
/// band nor a place is refused, as the verb's usage is: `move_task` would reset the task's place.
pub fn move_line(db: &mut Connection, line: Move) -> Result<String, String> {
    if line.band.is_none() && line.place.is_none() {
        return Err("move takes a band, a place or both".to_owned());
    }
    move_task(
        db,
        line.task,
        line.band.as_deref(),
        line.place,
        Some(line.expected),
    )?;
    Ok(format!("task {} moved", line.task))
}

/// Where `priory move` puts a task in its band's person order. A socket line carries it as
/// `"top"`, `{"before": 7}` or `{"after": 7}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Top,
    Before(i64),
    After(i64),
}

/// Moves the active `task` to `band`, at `place` in that band's person order. Without a band it
/// stays in its own, or joins the band of the task it goes before or after. Without a place it
/// goes after the tasks a person ordered, by age.
pub fn move_task(
    db: &mut Connection,
    task: i64,
    band: Option<&str>,
    place: Option<Place>,
    expected: Option<i64>,
) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    expect_revision(&tx, expected)?;
    moved(&tx, task, band, place)?;
    tx.commit().map_err(|error| error.to_string())
}

pub(crate) fn moved(
    tx: &Transaction,
    task: i64,
    band: Option<&str>,
    place: Option<Place>,
) -> Result<(), String> {
    let error = |error: rusqlite::Error| error.to_string();
    let band_of = |id: i64| -> Result<String, String> {
        tx.query_row(
            "SELECT coalesce(band, '') FROM tasks WHERE id = ?1
             AND state NOT IN ('done', 'failed', 'dropped')",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(error)?
        .ok_or_else(|| format!("task {id} is not active"))
    };
    let own = band_of(task)?;
    if let Some(band) = band {
        check_band(tx, band)?;
    }
    // A person's move ends a wake's raise: the task stays where they put it.
    tx.execute("DELETE FROM woken WHERE task = ?1", [task])
        .map_err(error)?;
    let other = match place {
        Some(Place::Before(other) | Place::After(other)) if other == task => {
            return Err(format!("task {task} cannot move next to itself"));
        }
        Some(Place::Before(other) | Place::After(other)) => Some((other, band_of(other)?)),
        _ => None,
    };
    let target = match (band, &other) {
        (Some(band), Some((other, theirs))) if band != theirs => {
            return Err(format!("task {other} is in band `{theirs}`, not `{band}`"));
        }
        (Some(band), _) => band.to_owned(),
        (None, Some((_, theirs))) => theirs.clone(),
        (None, None) => own,
    };
    let Some(place) = place else {
        tx.execute(
            "UPDATE tasks SET band = ?2, position = NULL WHERE id = ?1",
            params![task, target],
        )
        .map_err(error)?;
        return Ok(());
    };
    // A task that started since the last pass still has its place in the queue.
    crate::milestones::place(tx).map_err(error)?;
    let mut order: Vec<i64> = tx
        .prepare(&format!(
            "SELECT id FROM tasks WHERE coalesce(band, '') = ?1 AND id != ?2
             AND state NOT IN ('done', 'failed', 'dropped') ORDER BY {START_ORDER}"
        ))
        .and_then(|mut statement| {
            statement
                .query_map(params![target, task], |row| row.get(0))?
                .collect()
        })
        .map_err(error)?;
    let at = match place {
        Place::Top => 0,
        Place::Before(other) | Place::After(other) => {
            let at = order
                .iter()
                .position(|id| *id == other)
                .expect("other is active in the band");
            at + usize::from(matches!(place, Place::After(_)))
        }
    };
    order.insert(at, task);
    tx.execute(
        "UPDATE tasks SET band = ?2 WHERE id = ?1",
        params![task, target],
    )
    .map_err(error)?;
    for (position, id) in order.iter().enumerate() {
        tx.execute(
            "UPDATE tasks SET position = ?2 WHERE id = ?1",
            params![id, position as i64 + 1],
        )
        .map_err(error)?;
    }
    Ok(())
}

#[cfg(test)]
mod move_line_tests;

#[cfg(test)]
mod push_kinds;

#[cfg(test)]
mod autopilot_times;

#[cfg(test)]
mod listing_indexes;

#[cfg(test)]
mod inbox_lookups;

#[cfg(test)]
mod promises;

#[cfg(test)]
mod ready_within;

#[cfg(test)]
mod migrations;

#[cfg(test)]
mod consult_steps;

#[cfg(test)]
mod undelegable_steps;
