// `held_states` keeps what another runner's held message says of its task: its state, step and when
// its state changed. On a runner, it keeps the state and step it last said of its own task. A table
// of its own, unlike ADD COLUMN, runs again on a file the upgrade tests set back to an older version.
// `remote_runs` and `remote_merges` keep the runs and merges other runners post. `run_posts` holds
// what this runner last said of each of its runs, `run_ends` each run's last step end in the trace,
// and `run_reads` how far it read the trace for them. `merge_posts` holds how far it read the
// inbox's merges, so it says each once. Both reads start 8 days back, as far as runs post.
// `runs_by_end` finds the runs live or ended lately without reading every run.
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
CREATE TABLE IF NOT EXISTS run_ends (
  run INTEGER PRIMARY KEY,
  seq INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS runs_by_end ON runs (ended);
CREATE TABLE IF NOT EXISTS run_reads (next INTEGER NOT NULL);
INSERT INTO run_reads (next) SELECT coalesce((SELECT seq FROM trace
  WHERE julianday(time) < julianday('now', '-8 days') ORDER BY julianday(time) DESC LIMIT 1), 0)
  WHERE NOT EXISTS (SELECT 1 FROM run_reads);
CREATE TABLE IF NOT EXISTS merge_posts (next INTEGER NOT NULL);
INSERT INTO merge_posts (next) SELECT coalesce((SELECT seq FROM inbox
  WHERE julianday(time) < julianday('now', '-8 days') ORDER BY julianday(time) DESC LIMIT 1), 0)
  WHERE NOT EXISTS (SELECT 1 FROM merge_posts);
",
    bumps!("remote_runs", "remote_merges"),
    "PRAGMA user_version = 197;\n"
);
