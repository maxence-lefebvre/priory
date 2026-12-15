// Evidence: each file a run's result carries, never changed; each step's `record` command the
// daemon owes or ran after a result; and the last item each approval covers.
pub(super) const SCHEMA_99: &str = concat!(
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
pub(super) const SCHEMA_100: &str = "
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
pub(super) const SCHEMA_101: &str = "
CREATE TABLE IF NOT EXISTS fairness (
  id  INTEGER PRIMARY KEY CHECK (id = 1),
  key TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS tasks_by_lane ON tasks (band, lane);
CREATE INDEX IF NOT EXISTS runs_of_task ON runs (task);
PRAGMA user_version = 101;
";

// A trigger's intent and no-op cases, as the task's trigger had them when it created the task.
pub(super) const SCHEMA_102: &str = "
ALTER TABLE tasks ADD COLUMN intent TEXT;
ALTER TABLE tasks ADD COLUMN noop TEXT;
PRAGMA user_version = 102;
";

// A lesson: a memory candidate scoped to the approval step a person rejected, and the lessons a
// gate's pre-review reads, as JSON.
pub(super) const SCHEMA_103: &str = "
ALTER TABLE memory_candidates ADD COLUMN step TEXT;
ALTER TABLE gates ADD COLUMN lessons TEXT;
PRAGMA user_version = 103;
";

// `[queue] age`: how many seconds a task waits in the queue for each band it moves up in start
// order, and the rank of the highest band it can reach. No row when the factory sets no age.
pub(super) const SCHEMA_104: &str = "
CREATE TABLE IF NOT EXISTS aging (
  id    INTEGER PRIMARY KEY CHECK (id = 1),
  every INTEGER NOT NULL CHECK (every > 0),
  top   INTEGER NOT NULL
);
PRAGMA user_version = 104;
";

// The ask a gate's held result waits on while a judge it names is not calibrated, shared by every
// gate whose uncalibrated judges are the same, and those judges' names as JSON.
pub(super) const SCHEMA_105: &str = "
ALTER TABLE gates ADD COLUMN ask INTEGER REFERENCES asks (id);
ALTER TABLE gates ADD COLUMN judges TEXT;
UPDATE gates SET ask = (SELECT id FROM asks WHERE asks.name LIKE 'gate-' || gates.id || '-%'
  ORDER BY id DESC LIMIT 1) WHERE state = 'grading';
PRAGMA user_version = 105;
";

// When a run's `SessionStart` arrived, to the millisecond, its harness, and whether it resumed a
// session, for the `runs` metrics group.
pub(super) const SCHEMA_106: &str = "
ALTER TABLE runs ADD COLUMN session_started TEXT;
ALTER TABLE runs ADD COLUMN harness TEXT;
ALTER TABLE runs ADD COLUMN resumes INTEGER;
PRAGMA user_version = 106;
";

// The sandbox a run's agent started in, for `priory runs` and its step's trace record.
pub(super) const SCHEMA_107: &str = "
ALTER TABLE runs ADD COLUMN sandbox TEXT;
PRAGMA user_version = 107;
";

// An outside ask has no task, and a person snoozes it too.
pub(super) const SCHEMA_108: &str = concat!(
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
pub(super) const SCHEMA_109: &str = concat!(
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
pub(super) const SCHEMA_110: &str = "
ALTER TABLE runs ADD COLUMN direnv INTEGER;
PRAGMA user_version = 110;
";

// A memory grant that timed out, whose request time a retry of its task's command keeps.
pub(super) const SCHEMA_111: &str = "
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
pub(super) const SCHEMA_112: &str = concat!(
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
pub(super) const SCHEMA_113: &str = "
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
pub(super) const SCHEMA_114: &str = "
ALTER TABLE tasks ADD COLUMN issue_order TEXT;
ALTER TABLE tasks ADD COLUMN slot INTEGER;
PRAGMA user_version = 114;
";

// The plan an approval ask shows, as it was when the ask's revision was raised, and the latest run
// each task had when a later generation of it began.
pub(super) const SCHEMA_115: &str = concat!(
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
pub(super) const SCHEMA_116: &str = "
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
pub(super) const SCHEMA_117: &str = "
ALTER TABLE tasks ADD COLUMN labels TEXT;
ALTER TABLE inbox ADD COLUMN reason TEXT;
CREATE INDEX inbox_unaccepted ON inbox (subject, seq) WHERE outcome = 'unaccepted';
PRAGMA user_version = 117;
";

// The commit a task's `.envrc` is checked against, when the daemon read it outside the clone.
pub(super) const SCHEMA_118: &str = "
CREATE TABLE IF NOT EXISTS envrc_bases (
  task  INTEGER PRIMARY KEY,
  sha   TEXT NOT NULL
);
PRAGMA user_version = 118;
";

// What a person let the daemon answer, for how long, and what became of each open ask meanwhile.
pub(super) const SCHEMA_119: &str = concat!(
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
pub(super) const SCHEMA_120: &str = "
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
pub(super) const SCHEMA_121: &str = "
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
pub(super) const SCHEMA_122: &str = "
CREATE INDEX IF NOT EXISTS tasks_by_source ON tasks (source);
CREATE INDEX IF NOT EXISTS inbox_closed_pulls ON inbox ('github:' || json_extract(data, '$.repo')
  || '#' || json_extract(data, '$.pull_request')) WHERE type = 'github.pull_request.closed';
PRAGMA user_version = 122;
";

// Routing a message looks up the inbox by pull request or issue, by task and by merge commit.
// Without these each lookup scans every entry. The queries repeat their expressions.
pub(super) const SCHEMA_123: &str = "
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
pub(super) const SCHEMA_124: &str = "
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
pub(super) const SCHEMA_125: &str = "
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
pub(super) const SCHEMA_126: &str = "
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
pub(super) const SCHEMA_127: &str = "
CREATE INDEX IF NOT EXISTS inbox_by_pull_nocase ON inbox (('github:' || json_extract(data, '$.repo')
  || '#' || json_extract(data, '$.pull_request')) COLLATE NOCASE)
  WHERE json_extract(data, '$.pull_request') IS NOT NULL;
PRAGMA user_version = 127;
";

// The commit a cloud run's session started from, which its push must descend from. A table of its
// own, since SQLite has no ADD COLUMN IF NOT EXISTS and a file set back a version migrates again.
pub(super) const SCHEMA_128: &str = "
CREATE TABLE IF NOT EXISTS cloud_heads (
  run  INTEGER PRIMARY KEY,
  head TEXT NOT NULL
);
PRAGMA user_version = 128;
";

// What each run used, measured from its scope while it lived and its worktree when it ended. A
// table of its own for the same reason as `cloud_heads`. A NULL value was not measured.
pub(super) const SCHEMA_129: &str = "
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
pub(super) const SCHEMA_130: &str = "
CREATE TABLE IF NOT EXISTS diocese (
  id   INTEGER PRIMARY KEY CHECK (id = 1),
  last INTEGER NOT NULL,
  back INTEGER NOT NULL,
  silent INTEGER
);
PRAGMA user_version = 130;
";

// Each cloud run's grant at the diocese's gateway, by the token's hash only, and the calls it carried.
pub(super) const SCHEMA_131: &str = "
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
pub(super) const SCHEMA_132: &str = "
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
pub(super) const SCHEMA_133: &str = "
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
pub(super) const SCHEMA_134: &str = "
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
pub(super) const SCHEMA_135: &str = "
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
pub(super) const SCHEMA_136: &str = "
CREATE TABLE IF NOT EXISTS run_checkouts (
  run  INTEGER PRIMARY KEY,
  path TEXT NOT NULL
);
PRAGMA user_version = 136;
";

// The revision of each report its agent wrote last, so a pick refuses only a report rewritten since
// the person read it, and when each task's last pick lands, so a burst of picks wakes its agent once.
pub(super) const SCHEMA_137: &str = "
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
pub(super) const SCHEMA_138: &str = "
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
pub(super) const SCHEMA_139: &str = "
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
pub(super) const SCHEMA_140: &str = "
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
