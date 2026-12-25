-- The state scripts/bench/desk.py measures the desk on: 2,000 tasks, 330,000 inbox rows of about 450
-- bytes, 43,000 of them in the last day, one row in four dated 3 hours before its neighbours, the
-- outcomes and types of a busy factory, open asks, 4 held tasks waiting on a merge, and no ANALYZE.
-- No row is dated within 20 minutes of 24 hours ago, so two runs a few minutes apart count the same.
PRAGMA foreign_keys = off;
BEGIN;
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000)
INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source, repo, reason, changed,
  created, tldr)
SELECT i, 'github:acme/shop#' || i, 'implement', 'implement',
  CASE WHEN i % 100 = 1 THEN 'blocked' WHEN i % 100 = 2 THEN 'failed' WHEN i % 50 = 3 THEN 'running'
    WHEN i % 50 = 4 THEN 'queued' WHEN i % 50 = 5 THEN 'held' WHEN i % 40 = 6 THEN 'asleep'
    ELSE 'done' END,
  'payments', 'github', 'seed-' || i, 'acme/shop', 'synthetic reason ' || i,
  strftime('%Y-%m-%dT%H:%M:%SZ', 'now', printf('-%d minutes', (2000 - i) * 300 + 2000)),
  strftime('%Y-%m-%dT%H:%M:%SZ', 'now', printf('-%d minutes', (2000 - i) * 300 + 3000)),
  'Synthetic task number ' || i
FROM n;
INSERT INTO owns (task, resource) SELECT id, key FROM tasks;
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 330000),
  shaped AS (SELECT i, i % 1000 AS b FROM n)
INSERT INTO inbox (seq, id, type, subject, time, data, links, task, outcome, read)
SELECT i, 'seed-' || i,
  CASE WHEN b < 470 THEN 'github.check_run.completed' WHEN b < 640 THEN 'priory.task.held'
    WHEN b < 690 THEN 'factory.intake.polled' WHEN b < 728 THEN 'factory.task.requested'
    WHEN b < 762 THEN 'priory.task.claimed' WHEN b < 791 THEN 'schedule.fired'
    WHEN b < 819 THEN 'github.pull_request.check_runs' WHEN b < 845 THEN 'priory.run.posted'
    WHEN b < 859 THEN 'github.branch.check_runs' WHEN b < 873 THEN 'linear.issue.state_changed'
    WHEN b < 882 THEN 'github.pull_request.opened' WHEN b < 890 THEN 'github.pull_request.closed'
    WHEN b < 897 THEN 'github.pull_request_review.submitted'
    WHEN b < 900 THEN 'github.pull_request.comment' WHEN b < 930 THEN 'linear.comment.created'
    WHEN b < 980 THEN 'priory.step.cost' WHEN b < 990 THEN 'priory.runner.alive'
    WHEN b < 999 THEN 'priory.report' ELSE 'factory.intake.dropped' END,
  'github:acme/shop#' || (1 + i % 2000),
  -- 287,001 to 330,000 fall in the last 23.5 hours, the rest from 400 days to 25 hours ago.
  strftime('%Y-%m-%dT%H:%M:%SZ', 'now', printf('-%d seconds', CASE
      WHEN i <= 287000 THEN 90000 + (287000 - i) * 120 + iif(i % 4 = 0, 10800, 0)
      WHEN i % 4 = 0 AND (330000 - i) * 84600 / 43000 < 73000
        THEN (330000 - i) * 84600 / 43000 + 10860
      ELSE (330000 - i) * 84600 / 43000 + 60 END)),
  json_object('repo', 'acme/shop', 'pull_request', 1 + i % 2000, 'head_sha', printf('%040x', i),
    'name', 'test (' || (i % 12) || ')', 'conclusion', iif(i % 7 = 0, 'failure', 'success'),
    'merged', iif(i % 10 = 0, 0, 1), 'own', iif(b BETWEEN 897 AND 898, 1, 0),
    'actor', 'someone-' || (i % 40), 'body', 'A synthetic comment number ' || i,
    'url', 'https://github.com/acme/shop/pull/' || (1 + i % 2000), 'line', 'report line ' || i,
    'key', 'github:acme/shop#' || (5000 + i), 'source', 'seed-' || (i - 1), 'trigger', 'pulls',
    'script', 'pre.sh', 'reason', 'not for this factory', 'pad', printf('%.*c', 160, 'x')),
  '[]',
  CASE WHEN b BETWEEN 425 AND 469 OR b BETWEEN 859 AND 872 OR b BETWEEN 894 AND 899
    THEN 1 + i % 2000 END,
  -- 20% of the last day is ignored, and 52% of the rows before it, as on a busy factory.
  CASE WHEN i > 287000 AND b < 320 THEN 'noted' WHEN b < 425 OR b BETWEEN 762 AND 858 THEN 'ignored'
    WHEN b < 470 OR b BETWEEN 859 AND 872 OR b BETWEEN 894 AND 899 THEN 'kept'
    WHEN b BETWEEN 728 AND 761 THEN 'claimed'
    WHEN b BETWEEN 873 AND 881 OR b BETWEEN 900 AND 929 THEN 'elsewhere'
    WHEN b BETWEEN 890 AND 893 THEN 'outsider' WHEN b = 999 THEN 'dropped' ELSE 'noted' END,
  CASE WHEN b BETWEEN 990 AND 998 AND i < 329000 THEN '2026-01-01T00:00:00Z' END
FROM shaped;
INSERT INTO subscription_deliveries (seq, task, outcome)
  SELECT seq, 1 + (seq * 7) % 2000, 'kept' FROM inbox WHERE seq % 1000 = 896;
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 150)
INSERT INTO asks (id, task, step, kind, question, options, title, text, answer, created)
SELECT i, iif(i % 5 = 0, NULL, (i * 13) % 2000 + 1), iif(i % 5 = 0, NULL, 'implement'),
  iif(i % 5 = 0, 'outside', 'step'), 'Pick one for ' || i, '["yes","no"]', 'Ask ' || i,
  'text ' || i, iif(i % 4 = 0, NULL, 'yes'),
  strftime('%Y-%m-%dT%H:%M:%SZ', 'now', printf('-%d minutes', 3000 - i))
FROM n;
INSERT INTO holds (task, reason, kind, resource, resume, released)
  SELECT id, 'waits for the merge of ' || (id + 1), 'merge', 'github:acme/shop#' || (id + 1),
    'queued', NULL FROM tasks WHERE state = 'held' AND id % 500 = 5;
INSERT INTO holds (task, reason, kind, resume)
  SELECT id, 'waits for a person', 'person', 'queued' FROM tasks
  WHERE state = 'held' AND id % 500 != 5;
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 160)
INSERT INTO holds (task, reason, kind, resume, released)
  SELECT (i * 12) % 2000 + 1, 'held ' || i, 'person', 'queued', iif(i % 3 = 0, NULL, '2026-01-01')
  FROM n;
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
INSERT INTO outbox (task, text, state) SELECT i % 2000 + 1, 'prompt ' || i, 'confirmed' FROM n;
WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 12000)
INSERT INTO trace (id, type, time, event)
SELECT 't' || i, CASE i % 3 WHEN 0 THEN 'factory.run.trusted' WHEN 1 THEN 'factory.step.ended'
    ELSE 'factory.step.labeled' END,
  strftime('%Y-%m-%dT%H:%M:%SZ', 'now', printf('-%d minutes', (12000 - i) * 10 + 30)),
  json_object('data', json_object('task', i % 2000 + 1))
FROM n;
COMMIT;
