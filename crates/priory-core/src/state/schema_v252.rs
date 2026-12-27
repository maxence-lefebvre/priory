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

// What each task's agent is doing, in one sentence, from its newest source, and the sentence its
// runner last posted on the log apart from a task post, with when.
pub(super) const SCHEMA_253: &str = concat!(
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
    "PRAGMA user_version = 253;
"
);
