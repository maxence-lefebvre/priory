//! The desk's `comment` rows: a person's pull request comments that no agent read 15 minutes on.

/// One `DESK` row per pull request whose comments, reviews or thread comments from a trusted
/// person reached no agent within 15 minutes of being written, in the last 7 days. Priory watches
/// the pull request when a task owned it, subscribed to it, or a trigger requested one for the
/// comment. An agent read a comment once a confirmed prompt carries it. A close or merge after
/// the comment, and a person's own comment on a task a person dropped, need no one. The row names
/// the newest comment.
macro_rules! unanswered {
    () => {
        "SELECT 0, comments.time, 'comment', comments.seq, comments.task, tasks.lane,
           comments.subject || ': ' || CASE comments.count WHEN 1 THEN 'a comment'
             ELSE comments.count || ' comments' END || ', the newest by ' || comments.actor
             || ', reached no agent: ' || CASE
               WHEN tasks.id IS NULL THEN 'the trigger''s request was ' || comments.request
               WHEN tasks.state IN ('done', 'failed', 'dropped')
                 THEN 'task ' || tasks.id || ' ended ' || tasks.state
               WHEN tasks.state = 'held'
                 THEN 'task ' || tasks.id || ' is ' || coalesce(tasks.reason, 'held')
               WHEN tasks.state = 'running' THEN 'task ' || tasks.id || ' is in a turn since '
                 || coalesce((SELECT max(started) FROM runs WHERE runs.task = tasks.id
                   AND runs.ended IS NULL), '-')
               WHEN tasks.state = 'asleep'
                 THEN 'task ' || tasks.id || ' sleeps, and the comment did not wake it'
               WHEN tasks.state = 'blocked' THEN 'task ' || tasks.id || ' is blocked'
               ELSE 'task ' || tasks.id || ' waits in the queue' END
             || coalesce('; ' || comments.url, '')
         FROM (SELECT max(heard.seq) AS seq, heard.time, heard.subject, heard.actor, heard.url,
             heard.request, heard.task, count(*) AS count
           FROM (SELECT event.*,
               (SELECT request.outcome FROM inbox AS request
                 WHERE request.type = 'factory.task.requested'
                   AND json_extract(request.data, '$.key') = event.resource
                   AND json_extract(request.data, '$.source') = event.id
                 ORDER BY request.seq DESC LIMIT 1) AS request,
               coalesce(event.routed,
                 (SELECT max(delivery.task) FROM subscription_deliveries AS delivery
                   WHERE delivery.seq = event.seq),
                 (SELECT max(made.id) FROM tasks AS made WHERE made.source = event.id),
                 (SELECT max(owns.task) FROM owns WHERE owns.resource = event.resource),
                 (SELECT max(subscriptions.task) FROM subscriptions
                   WHERE subscriptions.resource = event.resource)) AS task
             FROM (SELECT seq, time, subject, id, task AS routed, outbox,
                 json_extract(data, '$.actor') AS actor, json_extract(data, '$.url') AS url,
                 coalesce(json_extract(data, '$.own'), 0) AS own,
                 'github:' || json_extract(data, '$.repo') || '#'
                   || json_extract(data, '$.pull_request') AS resource
               FROM inbox INDEXED BY inbox_pull_comments
               WHERE type IN ('github.pull_request.comment', 'github.pull_request_review_comment',
                   'github.pull_request_review.submitted')
                 AND time BETWEEN strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-7 days')
                   AND strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-15 minutes')
                 AND outcome != 'outsider'
                 AND NOT EXISTS (SELECT 1 FROM outbox WHERE outbox.id = inbox.outbox
                   AND outbox.state = 'confirmed')
                 AND coalesce(json_extract(data, '$.bot'), 0) != 1
                 AND coalesce(json_extract(data, '$.agent'), 0) != 1
                 AND coalesce(json_extract(data, '$.trial'), 0) != 1
                 AND coalesce(json_extract(data, '$.decided.class'), '') != 'nothing-to-do')
               AS event) AS heard
           WHERE coalesce(heard.request, '') != 'elsewhere'
             AND (heard.task IS NOT NULL OR heard.request IS NOT NULL)
             AND NOT (heard.own = 1
               AND (SELECT state FROM tasks WHERE tasks.id = heard.task) = 'dropped')
             AND NOT EXISTS (SELECT 1 FROM subscription_deliveries AS delivery
               JOIN outbox ON outbox.id = delivery.outbox
               WHERE delivery.seq = heard.seq AND outbox.state = 'confirmed')
             AND NOT EXISTS (SELECT 1 FROM inbox AS closed
               WHERE closed.type = 'github.pull_request.closed'
                 AND 'github:' || json_extract(closed.data, '$.repo') || '#'
                   || json_extract(closed.data, '$.pull_request') = heard.resource
                 AND closed.time >= heard.time)
           GROUP BY heard.resource) AS comments
         LEFT JOIN tasks ON tasks.id = comments.task"
    };
}

pub(crate) use unanswered;
