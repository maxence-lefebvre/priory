// `held_states` keeps what another runner's held message says of its task: its state, step and when
// its state changed. On a runner, it keeps the state and step it last said of its own task. A table
// of its own, unlike ADD COLUMN, runs again on a file the upgrade tests set back to an older version.
// `remote_runs` and `remote_merges` keep the runs and merges other runners post. `run_posts` holds
// what this runner last said of each of its runs, and `merge_posts` how far it read the inbox's
// merges, so it says each once.
pub(super) const SCHEMA_197: &str = concat!(
    "CREATE TABLE IF NOT EXISTS held_states (
  key     TEXT PRIMARY KEY,
  runner  TEXT NOT NULL,
  state   TEXT NOT NULL,
  step    TEXT,
  changed TEXT
);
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
    "PRAGMA user_version = 197;\n"
);
