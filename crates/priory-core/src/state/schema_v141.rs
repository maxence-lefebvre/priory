// The context gauge: per session, the step its runs last heard, when a compaction of it last
// ended, and the reading of a `Stop` whose result a gate holds; per `/compact` the daemon queued,
// the tokens before it, whether a turn started while it was typed, and whether its record is
// written. Tables of their own, for the reason `cloud_heads` gives.
pub(super) const SCHEMA_141: &str = "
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
pub(super) const SCHEMA_142: &str = "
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
pub(super) const SCHEMA_143: &str = "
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
pub(super) const SCHEMA_144: &str = "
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
pub(super) const SCHEMA_145: &str = concat!(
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
pub(super) const SCHEMA_146: &str = "
CREATE TABLE IF NOT EXISTS staged_tasks (task INTEGER PRIMARY KEY);
PRAGMA user_version = 146;
";

// The reply to each line that came with a call id, so a line sent again after a lost reply, or
// replayed from a spool, gets it instead of a second apply. A reply that is null marks a line taken
// but not answered.
pub(super) const SCHEMA_147: &str = "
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
pub(super) const SCHEMA_148: &str = "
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
pub(super) const SCHEMA_149: &str = "
CREATE TABLE IF NOT EXISTS restarted (
  task  INTEGER PRIMARY KEY,
  after INTEGER NOT NULL
);
PRAGMA user_version = 149;
";

// The text of each person's `say` a queued prompt carries, apart from what other prompts merged
// into it, so a new generation reads only the say. A table of its own for the same reason as
// `cloud_heads`.
pub(super) const SCHEMA_150: &str = "
CREATE TABLE IF NOT EXISTS says (
  outbox INTEGER PRIMARY KEY,
  said   TEXT NOT NULL
);
PRAGMA user_version = 150;
";

// The hold each runner last published for a key's task, read from the log, and the one this runner
// sent for its own task, so a runner given a held task holds it as its old runner did. A table of its
// own for the same reason as `cloud_heads`. A null `spec` is no open hold.
pub(super) const SCHEMA_151: &str = "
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
pub(super) const SCHEMA_152: &str = concat!(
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
pub(super) const SCHEMA_153: &str = "CREATE TABLE intake_hosts (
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
pub(super) const SCHEMA_154: &str = "CREATE TABLE IF NOT EXISTS pool_items (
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
pub(super) const SCHEMA_155: &str = "CREATE TABLE IF NOT EXISTS pool_reads (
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
pub(super) const SCHEMA_156: &str = "
CREATE INDEX IF NOT EXISTS inbox_by_head ON inbox (json_extract(data, '$.head_sha'))
  WHERE json_extract(data, '$.head_sha') IS NOT NULL;
PRAGMA user_version = 156;
";

// Keep busy: the zone each picked item had, so a drop holds only until its zone changes. A table of
// its own for the same reason as `cloud_heads`.
pub(super) const SCHEMA_157: &str = "CREATE TABLE IF NOT EXISTS pool_pick_zones (
  pick TEXT PRIMARY KEY,
  zone TEXT NOT NULL
);
PRAGMA user_version = 157;
";

// Keep busy: the items a person skipped, the pools a person turned off, and the picker's last pass,
// which the desk's `keep_busy` line reads. `pool_status` holds one row.
pub(super) const SCHEMA_158: &str = "CREATE TABLE IF NOT EXISTS pool_skips (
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
pub(super) const SCHEMA_159: &str = "CREATE TABLE IF NOT EXISTS pool_claims (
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
pub(super) const SCHEMA_160: &str =
    "CREATE INDEX IF NOT EXISTS pool_claims_by_pool ON pool_claims (pool);
PRAGMA user_version = 160;
";

// The journal clock's first value is bounded by the latest task request: `apply` replays the clock
// under that rule, so a runner that upgrades holds the clock a runner reading the log anew would.
pub(super) const SCHEMA_161: &str = "PRAGMA user_version = 161;
";

// A pause can end by itself at `until`, an RFC 3339 UTC time to the second. A side table, unlike
// ADD COLUMN, runs again on a file the upgrade tests set back to an older version. Its `since`
// names the pause it ends, so an end an older release left behind ends no later pause.
pub(super) const SCHEMA_162: &str = concat!(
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
pub(super) const SCHEMA_163: &str = concat!(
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
pub(super) const SCHEMA_164: &str = concat!(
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
pub(super) const SCHEMA_165: &str = "
CREATE TABLE IF NOT EXISTS notices (
  run INTEGER PRIMARY KEY
);
PRAGMA user_version = 165;
";

// The kept runs: a run of a step with `keep` that ended asleep while its agent process stays, at
// most one per task. A side table, so the upgrade tests can migrate it again.
pub(super) const SCHEMA_166: &str = concat!(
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
pub(super) const SCHEMA_167: &str = "CREATE TABLE IF NOT EXISTS task_stops (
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
pub(super) const SCHEMA_168: &str = concat!(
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
pub(super) const SCHEMA_169: &str = concat!(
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
pub(super) const SCHEMA_170: &str = "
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
pub(super) const SCHEMA_171: &str = concat!(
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
pub(super) const SCHEMA_172: &str = concat!(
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
pub(super) const SCHEMA_173: &str = "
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
pub(super) const SCHEMA_174: &str = concat!(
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
pub(super) const SCHEMA_175: &str = "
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
pub(super) const SCHEMA_176: &str = "
CREATE INDEX IF NOT EXISTS inbox_by_subject ON inbox (subject, seq);
PRAGMA user_version = 176;
";

// When the open stall's desk row turned an alarm, and the push row it queued: only that row
// sends, so the row `push_a_stall` still queues at the stall's start sends nothing. An open stall
// already 5 minutes old counts as alarmed, with its push still queued if any, so an upgrade
// neither sends its push again nor loses it.
pub(super) const SCHEMA_177: &str = concat!(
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
pub(super) const SCHEMA_178: &str = concat!(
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
pub(super) const SCHEMA_179: &str = "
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
pub(super) const SCHEMA_180: &str = "
CREATE INDEX IF NOT EXISTS consults_by_step ON consults (task, generation, step);
PRAGMA user_version = 180;
";

// The fresh consult whose report a consult reused, asked again within the hour about the same
// subject (docs/daemon/tools.md#a-report-asked-again). A side table, so the upgrade tests can
// migrate it again.
pub(super) const SCHEMA_181: &str = concat!(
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
pub(super) const SCHEMA_182: &str = "
CREATE TABLE IF NOT EXISTS picked_tasks (task INTEGER PRIMARY KEY);
INSERT INTO picked_tasks (task) SELECT DISTINCT task FROM pool_picks
WHERE task IS NOT NULL AND task NOT IN (SELECT task FROM picked_tasks);
PRAGMA user_version = 182;
";

// Each time a lane or a batch reached its review limit, until its count dropped below it, and when
// the desk first showed it as held too long (docs/daemon/runs.md#review-limit). A side table, so
// the upgrade tests can migrate it again.
pub(super) const SCHEMA_183: &str = concat!(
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
pub(super) const SCHEMA_184: &str = "CREATE TABLE IF NOT EXISTS intake_repos (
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
pub(super) const SCHEMA_185: &str = concat!(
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
pub(super) const SCHEMA_186: &str = concat!(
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
pub(super) const SCHEMA_187: &str = concat!(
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
pub(super) const SCHEMA_188: &str = concat!(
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
// set back. A grant held across the upgrade has no row, so it reads as a person's.
pub(super) const SCHEMA_189: &str = "CREATE TABLE IF NOT EXISTS grant_owners (
  grant_id INTEGER PRIMARY KEY,
  session  TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS grant_owners_end AFTER DELETE ON grants
BEGIN DELETE FROM grant_owners WHERE grant_id = old.id; END;
PRAGMA user_version = 189;
";

/// One row until a runner sent the settles of the requests it served before it sent them live.
pub(super) const SCHEMA_190: &str =
    "CREATE TABLE IF NOT EXISTS settle_backfill (pending INTEGER NOT NULL);
INSERT INTO settle_backfill (pending) VALUES (1);
PRAGMA user_version = 190;
";

/// The Linear issue each task was requested for with `--issue`, as `linear:<ID>`.
pub(super) const SCHEMA_191: &str = "CREATE TABLE IF NOT EXISTS issue_links (
  task     INTEGER PRIMARY KEY,
  resource TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS issue_links_by_resource ON issue_links (resource);
PRAGMA user_version = 191;
";

// Each batch's runbook as people write it on the log: its operational steps, gates, notes and the
// order of its steps. Stack steps are read from the batch's entries, never stored.
pub(super) const SCHEMA_192: &str = concat!(
    "CREATE TABLE IF NOT EXISTS runbook_steps (
  batch       TEXT NOT NULL,
  id          TEXT NOT NULL,
  kind        TEXT NOT NULL,
  title       TEXT NOT NULL,
  environment TEXT,
  command     TEXT,
  by          TEXT NOT NULL,
  written     TEXT NOT NULL,
  done_by     TEXT,
  done_at     TEXT,
  version     TEXT,
  PRIMARY KEY (batch, id)
);
CREATE TABLE IF NOT EXISTS runbook_gates (
  batch  TEXT NOT NULL,
  step   TEXT NOT NULL,
  after  TEXT NOT NULL,
  moment TEXT NOT NULL,
  by     TEXT NOT NULL,
  PRIMARY KEY (batch, step, after)
);
CREATE TABLE IF NOT EXISTS runbook_notes (
  batch   TEXT NOT NULL,
  id      TEXT NOT NULL,
  text    TEXT NOT NULL,
  by      TEXT NOT NULL,
  written TEXT NOT NULL,
  PRIMARY KEY (batch, id)
);
CREATE TABLE IF NOT EXISTS runbook_orders (
  batch TEXT PRIMARY KEY,
  steps TEXT NOT NULL
);
",
    bumps!(
        "runbook_steps",
        "runbook_gates",
        "runbook_notes",
        "runbook_orders"
    ),
    "PRAGMA user_version = 192;
"
);

/// One row until a runner sent the cost of each priced record it wrote before it sent them live:
/// those up to `until`, past `next`. A runner's first tick sets `until`: a lone daemon sends none.
pub(super) const SCHEMA_193: &str =
    "CREATE TABLE IF NOT EXISTS cost_backfill (next INTEGER NOT NULL, until INTEGER);
INSERT INTO cost_backfill (next, until) SELECT 0, NULL
WHERE NOT EXISTS (SELECT 1 FROM cost_backfill);
PRAGMA user_version = 193;
";

// The time of the newest diocese heartbeat that said it sends the notifications of runners' notes.
// An older diocese says `pushes` but drops notes, so a runner keeps sending its own until this.
pub(super) const SCHEMA_194: &str = "CREATE TABLE IF NOT EXISTS diocese_notes (
  id   INTEGER PRIMARY KEY CHECK (id = 1),
  last INTEGER NOT NULL
);
PRAGMA user_version = 194;
";

// The held grants whose command took the grant over, so the room counts only what that command does
// not use yet. A grant with no row counts in full, as one held across the upgrade does.
pub(super) const SCHEMA_195: &str = "CREATE TABLE IF NOT EXISTS grant_runs (
  grant_id INTEGER PRIMARY KEY
);
CREATE TRIGGER IF NOT EXISTS grant_runs_end AFTER DELETE ON grants
BEGIN DELETE FROM grant_runs WHERE grant_id = old.id; END;
PRAGMA user_version = 195;
";

// The queue's jams: its head waited for room, for any cause, from `since`. A jam turns an alarm at
// `alarmed`, with the push in `push_queue` row `row`, and starts the jam agent task `agent` once.
// A jam with a `runner` is another runner's, which a diocese keeps from the log. No column
// references `tasks`, so a release before it can still delete a task. `diocese_jams` holds the time
// of the newest diocese heartbeat that said it sends the notifications of runners' jams.
pub(super) const SCHEMA_196: &str = concat!(
    "CREATE TABLE IF NOT EXISTS jams (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  runner   TEXT,
  task     INTEGER NOT NULL,
  resource TEXT NOT NULL,
  missing  TEXT,
  holders  TEXT NOT NULL DEFAULT '[]',
  line     TEXT NOT NULL DEFAULT '',
  since    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  alarmed  TEXT,
  row      INTEGER,
  agent    INTEGER,
  ended    TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS one_open_jam ON jams (coalesce(runner, '')) WHERE ended IS NULL;
CREATE TABLE IF NOT EXISTS diocese_jams (
  id   INTEGER PRIMARY KEY CHECK (id = 1),
  last INTEGER NOT NULL
);
",
    bumps!("jams"),
    "PRAGMA user_version = 196;
"
);
