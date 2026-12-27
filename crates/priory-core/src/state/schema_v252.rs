// `priory costs` reads the cost messages of its windows by their record's time, each runner's
// newest one, and the merged closes of its windows by day, not the whole inbox. The queries repeat
// these expressions and the types literally.
pub(super) const SCHEMA_252: &str = "CREATE INDEX IF NOT EXISTS inbox_costs_by_time
  ON inbox (json_extract(data, '$.time')) WHERE type = 'priory.step.cost';
CREATE INDEX IF NOT EXISTS inbox_costs_by_runner
  ON inbox (json_extract(data, '$.runner'), json_extract(data, '$.time'))
  WHERE type = 'priory.step.cost';
CREATE INDEX IF NOT EXISTS inbox_closes_by_day
  ON inbox (julianday(time)) WHERE type = 'github.pull_request.closed';
PRAGMA user_version = 252;
";
