-- The state scripts/bench/costs.py measures `priory costs` on: 90 days of 3 runners, `box` this
-- machine and `laptop` and `server` sending cost messages, 5,000 tasks of 8 priced records each,
-- 3,000 owned merges, 250,000 other inbox rows and 100,000 other trace rows.
PRAGMA foreign_keys = off;
BEGIN;
INSERT OR REPLACE INTO runner (id, name) VALUES (1, 'box');
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source, repo, reason, changed, created, tldr)
SELECT i, 'github:acme/shop#' || i, 'implement', 'implement', 'done', 'payments', 'github', 'seed-' || i,
  'acme/shop', 'r', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', printf('-%d minutes', (5000 - i) * 25 + 10)),
  strftime('%Y-%m-%dT%H:%M:%SZ', 'now', printf('-%d minutes', (5000 - i) * 25 + 60)), 'Synthetic task ' || i
FROM n;
INSERT INTO owns (task, resource) SELECT id, key FROM tasks;
-- 8 priced records a task: box's in the trace, laptop's and server's as cost messages.
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 40000)
INSERT INTO trace (id, type, time, event)
SELECT 'c' || i, 'factory.step.ended',
  strftime('%Y-%m-%dT%H:%M:%fZ', 'now', printf('-%d seconds', (40000 - i) * 194 + 30)),
  json_object('data', json_object('task', CAST(i / 8 AS INTEGER) + 1, 'workflow', 'implement',
    'step', 'implement', 'decider', 'model', 'model', 'm1', 'machine', 'box', 'run', i,
    'tokens', json_object('input', 1000, 'output', 500, 'cache_read', 0, 'cache_write', 0)))
FROM n WHERE (i / 8) % 3 = 0;
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 40000)
INSERT INTO inbox (id, type, subject, time, data, links, outcome)
SELECT 'c' || i, 'priory.step.cost', 'github:acme/shop#' || (i / 8 + 1),
  strftime('%Y-%m-%dT%H:%M:%fZ', 'now', printf('-%d seconds', (40000 - i) * 194 + 20)),
  json_object('runner', CASE (i / 8) % 3 WHEN 1 THEN 'laptop' ELSE 'server' END, 'type', 'factory.step.ended',
    'time', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', printf('-%d seconds', (40000 - i) * 194 + 30)),
    'key', 'github:acme/shop#' || (i / 8 + 1), 'workflow', 'implement', 'step', 'implement',
    'agent', 'implementer', 'model', 'm1', 'machine', NULL, 'repo', 'acme/shop', 'lane', 'payments',
    'tokens', json_object('input', 1000, 'output', 500, 'cache_read', 0, 'cache_write', 0)),
  '[]', 'noted'
FROM n WHERE (i / 8) % 3 != 0;
-- 3,000 merged closes of owned pull requests.
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
INSERT INTO inbox (id, type, subject, time, data, links, outcome)
SELECT 'm' || i, 'github.pull_request.closed', 'acme/shop#' || i,
  strftime('%Y-%m-%dT%H:%M:%fZ', 'now', printf('-%d seconds', (3000 - i) * 2590 + 40)),
  json_object('repo', 'acme/shop', 'pull_request', i, 'merged', 1, 'title', 'Merge ' || i,
    'head_branch', 'b' || i, 'merge_commit', 'abcdef' || i), '[]', 'noted'
FROM n;
-- 250,000 other inbox rows and 100,000 other trace rows over the 90 days.
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 250000)
INSERT INTO inbox (id, type, subject, time, data, links, outcome)
SELECT 'o' || i, CASE i % 4 WHEN 0 THEN 'github.check_run.completed' WHEN 1 THEN 'priory.task.held'
  WHEN 2 THEN 'factory.intake.polled' ELSE 'priory.runner.alive' END, 'github:acme/shop#' || (i % 5000 + 1),
  strftime('%Y-%m-%dT%H:%M:%fZ', 'now', printf('-%d seconds', (250000 - i) * 31 + 50)),
  json_object('pad', printf('%.300c', 'x')), '[]', 'noted'
FROM n;
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100000)
INSERT INTO trace (id, type, time, event)
SELECT 'x' || i, CASE i % 2 WHEN 0 THEN 'factory.run.trusted' ELSE 'factory.step.labeled' END,
  strftime('%Y-%m-%dT%H:%M:%fZ', 'now', printf('-%d seconds', (100000 - i) * 77 + 50)),
  json_object('data', json_object('task', i % 5000 + 1))
FROM n;
COMMIT;
