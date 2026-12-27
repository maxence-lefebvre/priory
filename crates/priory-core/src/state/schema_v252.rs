// Copies of other runners' pictures, which this machine fetched over the log when a page showed
// them: each by its runner and hash, with its bytes and the type they sniff as, or why it shows
// none. The parts of a fetch wait in `remote_picture_parts`, and `remote_picture_wants` names the
// fetches this machine asked for. A part's `body` comes last, so a read of its other columns skips
// it. `picture_sends` holds this runner's sends of its own pictures, one per picture and desk that
// wants it: the next part to queue, when the last parts went, and when the send ended.
pub(super) const SCHEMA_252: &str = "CREATE TABLE IF NOT EXISTS remote_pictures (
  runner  TEXT NOT NULL,
  sha256  TEXT NOT NULL,
  media   TEXT,
  bytes   BLOB,
  reason  TEXT,
  fetched INTEGER NOT NULL,
  PRIMARY KEY (runner, sha256),
  CHECK (bytes IS NOT NULL OR reason IS NOT NULL)
);
CREATE TABLE IF NOT EXISTS remote_picture_parts (
  runner   TEXT NOT NULL,
  sha256   TEXT NOT NULL,
  part     INTEGER NOT NULL,
  parts    INTEGER NOT NULL,
  received INTEGER NOT NULL,
  body     TEXT NOT NULL,
  PRIMARY KEY (runner, sha256, part)
);
CREATE TABLE IF NOT EXISTS remote_picture_wants (
  runner TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  wanted INTEGER NOT NULL,
  PRIMARY KEY (runner, sha256)
);
CREATE TABLE IF NOT EXISTS picture_sends (
  sha256  TEXT NOT NULL,
  desk    TEXT NOT NULL,
  ask     INTEGER NOT NULL,
  n       INTEGER NOT NULL,
  parts   INTEGER NOT NULL,
  next    INTEGER NOT NULL,
  started INTEGER NOT NULL,
  last    INTEGER NOT NULL,
  done    INTEGER,
  PRIMARY KEY (sha256, desk)
);
PRAGMA user_version = 252;
";

// `priory costs` reads the cost messages of its windows by their record's time, each runner's
// newest one, and the merged closes of its windows by day, not the whole inbox. The queries repeat
// these expressions and the types literally.
pub(super) const SCHEMA_253: &str = "CREATE INDEX IF NOT EXISTS inbox_costs_by_time
  ON inbox (json_extract(data, '$.time')) WHERE type = 'priory.step.cost';
CREATE INDEX IF NOT EXISTS inbox_costs_by_runner
  ON inbox (json_extract(data, '$.runner'), json_extract(data, '$.time'))
  WHERE type = 'priory.step.cost';
CREATE INDEX IF NOT EXISTS inbox_closes_by_day
  ON inbox (julianday(time)) WHERE type = 'github.pull_request.closed';
PRAGMA user_version = 253;
";

/// The stage of each workflow step, from the factory the daemon last loaded, so a listing names a
/// task's stage without the factory.
pub(super) const SCHEMA_254: &str = concat!(
    "CREATE TABLE IF NOT EXISTS step_stages (
  workflow TEXT NOT NULL,
  step     TEXT NOT NULL,
  stage    TEXT NOT NULL CHECK (stage IN ('plan', 'build', 'review', 'land')),
  PRIMARY KEY (workflow, step)
);
",
    bumps!("step_stages"),
    "PRAGMA user_version = 254;
"
);

// When each task began to wait for its claim to reach the log, while it waits: the desk raises an
// alarm for one that waited too long. The triggers keep it, so a release before it leaves no row.
pub(super) const SCHEMA_255: &str = "CREATE TABLE IF NOT EXISTS claim_waits (
  task  INTEGER PRIMARY KEY,
  since TEXT NOT NULL
);
CREATE TRIGGER IF NOT EXISTS a_claim_wait_starts AFTER UPDATE OF reason ON tasks
  WHEN NEW.reason LIKE 'waits for its claim to reach the log%'
    AND OLD.reason IS NOT NEW.reason BEGIN
  INSERT OR REPLACE INTO claim_waits (task, since)
    VALUES (NEW.id, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));
END;
CREATE TRIGGER IF NOT EXISTS a_claim_wait_ends AFTER UPDATE OF reason, state ON tasks
  WHEN coalesce(NEW.reason, '') NOT LIKE 'waits for its claim to reach the log%'
    OR NEW.state NOT IN ('queued', 'ready') BEGIN
  DELETE FROM claim_waits WHERE task = NEW.id;
END;
INSERT INTO claim_waits (task, since)
  SELECT id, strftime('%Y-%m-%dT%H:%M:%SZ', 'now') FROM tasks
  WHERE state IN ('queued', 'ready') AND reason LIKE 'waits for its claim to reach the log%';
PRAGMA user_version = 255;
";

// What each task's agent is doing, in one sentence, from its newest source, and the sentence its
// runner last posted on the log apart from a task post, with when.
pub(super) const SCHEMA_256: &str = concat!(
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
    "PRAGMA user_version = 256;
"
);
