// A task's stack: every pull request it opened or claimed, each based on the one below, and the
// branches a result asks `open-pr` to open, bottom first.
pub(super) const SCHEMA_50: &str = concat!(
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
pub(super) const SCHEMA_51: &str = "ALTER TABLE runs ADD COLUMN crossed INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 51;
";

// Every withdrawal of an ask's revision, such as a person's dismissal, with its time, for the
// attention report. A log, so an ask reopened later keeps it. Earlier withdrawals have none.
pub(super) const SCHEMA_52: &str = "CREATE TABLE IF NOT EXISTS ask_withdrawals (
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
pub(super) const SCHEMA_53: &str = "ALTER TABLE tasks ADD COLUMN intervention TEXT;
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
pub(super) const SCHEMA_54: &str = concat!(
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
pub(super) const SCHEMA_55: &str = concat!(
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
pub(super) const SCHEMA_56: &str = concat!(
    "ALTER TABLE irreversible_asks ADD COLUMN lets TEXT NOT NULL DEFAULT '';
",
    bumps!("irreversible_asks"),
    "PRAGMA user_version = 56;
"
);

// The desk finds an ask by `coalesce(name, id)` and lists the newest trace and inbox entries by
// `julianday(time)`; the attention report looks up snooze records by trace type, withdrawals by ask and
// asks by task. Without these each read scans every ask, trace record and inbox entry.
pub(super) const SCHEMA_57: &str = "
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
pub(super) const SCHEMA_58: &str = "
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
pub(super) const SCHEMA_59: &str = "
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
pub(super) const SCHEMA_60: &str = "
ALTER TABLE tasks ADD COLUMN files TEXT;
ALTER TABLE tasks ADD COLUMN files_run INTEGER;
PRAGMA user_version = 60;
";

// Findings: the problems a scheduled run handed to fix tasks, kept as the run memory of its next run.
pub(super) const SCHEMA_61: &str = "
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
pub(super) const SCHEMA_62: &str = "
ALTER TABLE results ADD COLUMN merge_risk TEXT;
ALTER TABLE tasks ADD COLUMN merge_risk TEXT;
PRAGMA user_version = 62;
";

// What a plan result proposed: its goal, how it is tested, the change to make and why, and how it will be proved.
pub(super) const SCHEMA_63: &str = "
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
pub(super) const SCHEMA_64: &str = "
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
pub(super) const SCHEMA_65: &str = "
ALTER TABLE subscriptions ADD COLUMN chosen INTEGER NOT NULL DEFAULT 0;
ALTER TABLE approvals ADD COLUMN generation INTEGER;
PRAGMA user_version = 65;
";

// The step a daemon's checks gate enters once every pull request of its task merged.
pub(super) const SCHEMA_66: &str = "
ALTER TABLE waits ADD COLUMN after TEXT;
PRAGMA user_version = 66;
";

pub(super) const SCHEMA_67: &str = "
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
pub(super) const SCHEMA_68: &str = "
ALTER TABLE todos ADD COLUMN connector TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS todos_open_connector ON todos (connector)
  WHERE connector IS NOT NULL AND done IS NULL;
PRAGMA user_version = 68;
";

// The class a result gave each review feedback item of a task, named by its URL.
pub(super) const SCHEMA_69: &str = concat!(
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

pub(super) const SCHEMA_70: &str = "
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
pub(super) const SCHEMA_71: &str = "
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
pub(super) const SCHEMA_72: &str = "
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
pub(super) const SCHEMA_73: &str = concat!(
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
pub(super) const SCHEMA_74: &str = concat!(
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
pub(super) const SCHEMA_75: &str = concat!(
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
pub(super) const SCHEMA_76: &str = "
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
pub(super) const SCHEMA_77: &str = concat!(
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
pub(super) const SCHEMA_78: &str = "ALTER TABLE runs ADD COLUMN kit_hash TEXT;
PRAGMA user_version = 78;
";

// Every runner's asks on every desk: each ask's `version`, raised by every change its post shows,
// and the version it last posted; the asks other runners posted; the answers and dismisses sent
// to another runner's ask, with what became of each; and the runner this file belongs to, which
// the listings name on its own rows. Asks closed before count as posted.
pub(super) const SCHEMA_79: &str = concat!(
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
pub(super) const SCHEMA_80: &str = "
ALTER TABLE tasks ADD COLUMN base_sha TEXT;
PRAGMA user_version = 80;
";

// A stacked entry's parent as the `waiting` moment met it: its top pull request, branch and head,
// which the entry's start revalidates and the parent's later pushes move.
pub(super) const SCHEMA_81: &str = "
ALTER TABLE tasks ADD COLUMN parent_pull_request TEXT;
ALTER TABLE tasks ADD COLUMN parent_branch TEXT;
ALTER TABLE tasks ADD COLUMN parent_head TEXT;
PRAGMA user_version = 81;
";

// A person's hold on a run's keyboard, by the hash of its secret, and each input sent under one: a
// row with no outcome is one whose send a crash may have cut, so it is never sent again.
pub(super) const SCHEMA_82: &str = concat!(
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
pub(super) const SCHEMA_83: &str = "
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
pub(super) const SCHEMA_84: &str = "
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
pub(super) const SCHEMA_85: &str = concat!(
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
pub(super) const SCHEMA_86: &str = concat!(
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
pub(super) const SCHEMA_87: &str = "
CREATE TABLE IF NOT EXISTS replay (
  id      INTEGER PRIMARY KEY CHECK (id = 1),
  started TEXT NOT NULL
);
PRAGMA user_version = 87;
";

// Each subscription a queued notification was handed to, recorded before its `curl` starts, so a
// daemon stopped mid-send does not send it there again, as the outbox does for a prompt.
pub(super) const SCHEMA_88: &str = "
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
pub(super) const SCHEMA_89: &str = "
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
pub(super) const SCHEMA_90: &str = concat!(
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
pub(super) const SCHEMA_91: &str = "
CREATE TABLE IF NOT EXISTS scoped_sent (
  run  INTEGER NOT NULL REFERENCES runs (id),
  file TEXT NOT NULL,
  PRIMARY KEY (run, file)
);
PRAGMA user_version = 91;
";

// The memories repository's commit this runner gives its runs, why its last fetch failed, and the
// commit each run got.
pub(super) const SCHEMA_92: &str = "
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
pub(super) const SCHEMA_93: &str = "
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
pub(super) const SCHEMA_94: &str = "
ALTER TABLE runs ADD COLUMN preempted_for INTEGER;
ALTER TABLE runs ADD COLUMN marked TEXT;
ALTER TABLE tasks ADD COLUMN preempted INTEGER;
ALTER TABLE tasks ADD COLUMN protected TEXT;
PRAGMA user_version = 94;
";

// A debate at a step: the commit its agents read and how it ended; each position a debater took,
// in order; and the debate each run took a turn of.
pub(super) const SCHEMA_95: &str = "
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
pub(super) const SCHEMA_96: &str = "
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
pub(super) const SCHEMA_97: &str = "ALTER TABLE tasks ADD COLUMN added_by TEXT;
PRAGMA user_version = 97;
";

// The confidence and rationale an agent states on its ask, and the lowest confidence at which the
// daemon answers a task's asks with their recommendation.
pub(super) const SCHEMA_98: &str = "
ALTER TABLE asks ADD COLUMN confidence TEXT CHECK (confidence IN ('high', 'medium', 'low'));
ALTER TABLE asks ADD COLUMN rationale TEXT;
ALTER TABLE tasks ADD COLUMN auto_answer TEXT CHECK (auto_answer IN ('high', 'medium'));
PRAGMA user_version = 98;
";
