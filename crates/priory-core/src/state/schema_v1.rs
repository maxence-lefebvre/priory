pub(super) const SCHEMA: &str = "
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

pub(super) const SCHEMA_2: &str = "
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

pub(super) const SCHEMA_3: &str = "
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

pub(super) const SCHEMA_4: &str = "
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

pub(super) const SCHEMA_5: &str = "
ALTER TABLE runs ADD COLUMN agent TEXT;
PRAGMA user_version = 5;
";

pub(super) const SCHEMA_6: &str = "
ALTER TABLE waits ADD COLUMN daemon INTEGER NOT NULL DEFAULT 0;
ALTER TABLE results ADD COLUMN inbox INTEGER REFERENCES inbox (seq);
PRAGMA user_version = 6;
";

pub(super) const SCHEMA_7: &str = "
ALTER TABLE runs ADD COLUMN turn TEXT;
ALTER TABLE runs ADD COLUMN prompted TEXT;
ALTER TABLE tasks ADD COLUMN changed TEXT;
UPDATE tasks SET changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now');
CREATE TRIGGER task_changed AFTER UPDATE OF state ON tasks WHEN NEW.state IS NOT OLD.state
  BEGIN UPDATE tasks SET changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = NEW.id; END;
PRAGMA user_version = 7;
";

pub(super) const SCHEMA_8: &str = "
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

pub(super) const SCHEMA_9: &str = "
CREATE TABLE shared_sessions (
  agent   TEXT PRIMARY KEY,
  session TEXT NOT NULL
);
CREATE UNIQUE INDEX one_live_run_per_session ON runs (session) WHERE ended IS NULL;
PRAGMA user_version = 9;
";

pub(super) const SCHEMA_10: &str = "
ALTER TABLE tasks ADD COLUMN ending TEXT;
PRAGMA user_version = 10;
";

pub(super) const SCHEMA_11: &str = "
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

pub(super) const SCHEMA_12: &str = "
ALTER TABLE tasks ADD COLUMN position INTEGER;
CREATE TABLE bands (
  name TEXT PRIMARY KEY,
  rank INTEGER NOT NULL
);
PRAGMA user_version = 12;
";

pub(super) const SCHEMA_13: &str = "
ALTER TABLE tasks ADD COLUMN team TEXT;
ALTER TABLE tasks ADD COLUMN project TEXT;
ALTER TABLE tasks ADD COLUMN lane_derived INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 13;
";

pub(super) const SCHEMA_14: &str = "
ALTER TABLE runs ADD COLUMN thread TEXT;
PRAGMA user_version = 14;
";

pub(super) const SCHEMA_15: &str = "
ALTER TABLE outbox ADD COLUMN nudge INTEGER NOT NULL DEFAULT 0;
ALTER TABLE runs ADD COLUMN nudgeable INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 15;
";

pub(super) const SCHEMA_16: &str = "
ALTER TABLE tasks ADD COLUMN generation INTEGER NOT NULL DEFAULT 1;
ALTER TABLE asks ADD COLUMN withdrawn INTEGER;
ALTER TABLE waits ADD COLUMN withdrawn INTEGER;
PRAGMA user_version = 16;
";

pub(super) const SCHEMA_17: &str = "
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

pub(super) const SCHEMA_18: &str = "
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

pub(super) const SCHEMA_19: &str = "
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

pub(super) const SCHEMA_20: &str = "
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

pub(super) const SCHEMA_21: &str = "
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

pub(super) const SCHEMA_22: &str = "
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
pub(super) const SCHEMA_23: &str = "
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

pub(super) const SCHEMA_24: &str = "
ALTER TABLE tasks ADD COLUMN repo TEXT;
UPDATE tasks SET repo = (SELECT json_extract(inbox.data, '$.repo') FROM inbox
  WHERE inbox.id = tasks.source AND inbox.type = 'priory.task.requested.cli')
  WHERE trigger = 'cli';
PRAGMA user_version = 24;
";

// A task queued on schema 10 had no `changed`, so migration 11 left its `entered` NULL.
pub(super) const SCHEMA_25: &str = "
UPDATE tasks SET entered = coalesce(changed, strftime('%Y-%m-%dT%H:%M:%SZ', 'now')) WHERE entered IS NULL;
PRAGMA user_version = 25;
";

// A `/compact` the compact tool queued, which the next compaction confirms.
pub(super) const SCHEMA_26: &str = "
ALTER TABLE outbox ADD COLUMN compact INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 26;
";

// How far each OTLP endpoint has received the trace, by the last `trace.seq` it accepted.
pub(super) const SCHEMA_27: &str = "
CREATE TABLE IF NOT EXISTS exports (
  endpoint TEXT PRIMARY KEY,
  seq      INTEGER NOT NULL
);
PRAGMA user_version = 27;
";

// Search: the TL;DR, its keyword index, summarizer calls and embeddings.
pub(super) const SCHEMA_28: &str = "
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
pub(super) const SCHEMA_29: &str = "
ALTER TABLE results ADD COLUMN reason TEXT;
ALTER TABLE tasks ADD COLUMN grade TEXT;
ALTER TABLE tasks ADD COLUMN grade_reason TEXT;
PRAGMA user_version = 29;
";

pub(super) const SCHEMA_30: &str = "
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
pub(super) const SCHEMA_31: &str = "
ALTER TABLE inbox ADD COLUMN read TEXT;
PRAGMA user_version = 31;
";

// A person's pause: while its one row exists, no queued task starts a run. A prompt that `say`
// queued keeps its run from sleeping, so it is never stranded behind an ask or a wait.
pub(super) const SCHEMA_32: &str = "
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
pub(super) const SCHEMA_33: &str = "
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

pub(super) const SCHEMA_34: &str = "
CREATE TABLE reports (
  task     INTEGER PRIMARY KEY REFERENCES tasks (id),
  revision INTEGER NOT NULL,
  report   TEXT NOT NULL,
  put      TEXT NOT NULL
);
PRAGMA user_version = 34;
";

// The state's revision: every committed change to a table a listing reads bumps it, so a reader
// can wait for a change. A migration that rebuilds one of these tables recreates its triggers.
// It is idempotent, so a file set back to an older version, as the upgrade tests do, migrates again.
pub(super) const SCHEMA_35: &str = concat!(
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

pub(super) const SCHEMA_36: &str = concat!(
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
pub(super) const SCHEMA_37: &str = "
ALTER TABLE tasks ADD COLUMN progress TEXT;
PRAGMA user_version = 37;
";

// Each person's last visit to the desk, which its Since you looked counts from.
pub(super) const SCHEMA_38: &str = concat!(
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
pub(super) const SCHEMA_39: &str = "ALTER TABLE actions ADD COLUMN stdout TEXT;
ALTER TABLE actions ADD COLUMN stderr TEXT;
ALTER TABLE actions ADD COLUMN pid INTEGER;
ALTER TABLE actions ADD COLUMN pid_started INTEGER;
ALTER TABLE actions ADD COLUMN ended TEXT;
PRAGMA user_version = 39;
";

// A hold takes several conditions, one row each, and an issue condition. Each row is met on its
// own; the hold's rows are released together once all of them are met.
pub(super) const SCHEMA_40: &str = concat!(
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
pub(super) const SCHEMA_41: &str =
    "ALTER TABLE actions ADD COLUMN ask INTEGER REFERENCES asks (id);
ALTER TABLE actions ADD COLUMN revision INTEGER;
ALTER TABLE actions ADD COLUMN command TEXT;
ALTER TABLE actions ADD COLUMN generation INTEGER;
PRAGMA user_version = 41;
";

// A report pick's request, stored with the choice and deleted once it is published.
pub(super) const SCHEMA_42: &str = "CREATE TABLE dispatches (
  pick TEXT PRIMARY KEY,
  request TEXT NOT NULL
);
PRAGMA user_version = 42;
";

// Every revision of an ask as it was asked and answered, and every answer the daemon refused.
// Triggers record each revision and its answer, so no writer of `asks` can skip one. An ask stored
// before keeps only its current revision, dated when the ask was first asked.
pub(super) const SCHEMA_43: &str = concat!(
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
pub(super) const SCHEMA_44: &str = concat!(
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
pub(super) const SCHEMA_45: &str = "CREATE TABLE IF NOT EXISTS intake_sources (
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
pub(super) const SCHEMA_46: &str = "CREATE TABLE IF NOT EXISTS row_comments (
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
pub(super) const SCHEMA_47: &str = concat!(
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
pub(super) const SCHEMA_48: &str = "CREATE TABLE IF NOT EXISTS push_subscriptions (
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
pub(super) const SCHEMA_49: &str = "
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
