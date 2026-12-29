-- The busy state scripts/bench/browser.mjs adds to scripts/demo/seed.sql: 500 tasks, one in five
-- running, 300 asks of which one in ten is open, 5,000 inbox rows and a run for each task. The same
-- counts as the web server's seed in crates/priory/tests/speed.rs at scale 1.
WITH RECURSIVE h(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM h WHERE n < 500)
INSERT INTO tasks (id,key,workflow,step,state,band,lane,trigger,source,repo,tldr,created,changed,entered,model,branch)
SELECT 1000+n, printf('ENG-%d',1000+n), 'implement', CASE WHEN n%5=0 THEN 'implement' ELSE 'done' END, CASE WHEN n%5=0 THEN 'asleep' ELSE 'done' END,
 CASE n%3 WHEN 0 THEN 'now' WHEN 1 THEN 'today' ELSE 'later' END, CASE WHEN n%2=0 THEN 'payments' ELSE 'search' END,'linear',printf('b%d',n),'example/shop',
 printf('Busy task number %d with a title of ordinary length', n),
 strftime('%Y-%m-%dT%H:%M:%SZ','now',printf('-%d minutes', 30+n*7)), strftime('%Y-%m-%dT%H:%M:%SZ','now',printf('-%d minutes', 20+n*7)), strftime('%Y-%m-%dT%H:%M:%SZ','now',printf('-%d minutes', 20+n*7)),'claude-sonnet-5-5', printf('eng-%d',1000+n) FROM h;
WITH RECURSIVE h(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM h WHERE n < 300)
INSERT INTO asks (id,task,step,kind,revision,question,options,recommendation,tradeoff,title,created,answer,answered,answered_by)
SELECT 1000+n, 1000+n, 'implement','agent',1, printf('Which option for busy task %d?',n),'["a","b"]','a','A costs a little, b costs more.', printf('Pick for busy %d',n),
 strftime('%Y-%m-%dT%H:%M:%SZ','now',printf('-%d minutes', 25+n*7)),
 CASE WHEN n%10=0 THEN NULL ELSE 'a' END, CASE WHEN n%10=0 THEN NULL ELSE strftime('%Y-%m-%dT%H:%M:%SZ','now',printf('-%d minutes', 22+n*7)) END, CASE WHEN n%10=0 THEN NULL ELSE 'serve' END FROM h;
WITH RECURSIVE h(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM h WHERE n < 5000)
INSERT INTO inbox (id,type,subject,time,data,links,outcome,task)
SELECT printf('busy%d',n),'github.check_run.completed',printf('example/shop#%d',1000+n%500), strftime('%Y-%m-%dT%H:%M:%SZ','now',printf('-%d minutes', n)),
 printf('{"repo":"example/shop","pull_request":%d,"title":"ci: success","url":"https://github.com/example/shop/pull/%d/checks"}',1000+n%500,1000+n%500),'[]','routed',1000+1+n%500 FROM h;
WITH RECURSIVE h(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM h WHERE n < 500)
INSERT INTO runs (id,task,step,tmux,session,agent,started,ended,ended_as)
SELECT 5000+n, 1000+n, 'implement','demo',printf('busy-%d',n),'implementer', strftime('%Y-%m-%dT%H:%M:%SZ','now',printf('-%d minutes', 28+n*7)),
 CASE WHEN n%5=0 THEN NULL ELSE strftime('%Y-%m-%dT%H:%M:%SZ','now',printf('-%d minutes', 21+n*7)) END, CASE WHEN n%5=0 THEN NULL ELSE 'done' END FROM h;
