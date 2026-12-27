// Copies of other runners' pictures, which this machine fetched over the log when a page showed
// them: each by its runner and hash, with its bytes and the type they sniff as, or why it shows
// none. The parts of a fetch wait in `remote_picture_parts`, and `remote_picture_wants` names the
// fetches this machine asked for. A part's `body` comes last, so a read of its other columns skips
// it. `picture_sends` keeps when this runner last sent each of its own.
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
  sha256 TEXT PRIMARY KEY,
  sent   INTEGER NOT NULL
);
PRAGMA user_version = 252;
";
