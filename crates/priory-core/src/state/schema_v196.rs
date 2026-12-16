// What another runner's held message says of its task: its state, step and when its state changed.
// On a runner, the state and step it last said of its own task. Null from a build before them.
// `remote_runs` and `remote_merges` keep the runs and merges other runners post. `run_posts` holds
// what this runner last said of each of its runs, and `merge_posts` how far it read the inbox's
// merges, so it says each once.
pub(super) const SCHEMA_196: &str = concat!(
    "ALTER TABLE claim_holds ADD COLUMN state TEXT;
ALTER TABLE claim_holds ADD COLUMN step TEXT;
ALTER TABLE claim_holds ADD COLUMN changed TEXT;
CREATE TABLE IF NOT EXISTS remote_runs (
  runner  TEXT NOT NULL,
  run     INTEGER NOT NULL,
  key     TEXT NOT NULL,
  started TEXT NOT NULL,
  ended   TEXT,
  data    TEXT NOT NULL,
  PRIMARY KEY (runner, run)
);
CREATE TABLE IF NOT EXISTS remote_merges (
  pull_request TEXT PRIMARY KEY,
  runner       TEXT NOT NULL,
  key          TEXT,
  time         TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS run_posts (
  run  INTEGER PRIMARY KEY,
  said TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS merge_posts (next INTEGER NOT NULL);
INSERT INTO merge_posts (next) SELECT 0 WHERE NOT EXISTS (SELECT 1 FROM merge_posts);
",
    bumps!("remote_runs", "remote_merges"),
    "PRAGMA user_version = 196;\n"
);
