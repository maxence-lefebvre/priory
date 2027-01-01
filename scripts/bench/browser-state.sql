-- The busy state scripts/bench/browser.mjs adds to scripts/demo/seed.sql: 500 tasks, one in five
-- running, 300 asks of which one in ten is open, 5,000 inbox rows and a run for each task. The same
-- counts as the web server's seed in crates/priory/tests/speed.rs at scale 1, then 300 reports.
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
-- 300 reports over 30 days: five series of abbots and schedules, one in four with open picks, a long trigger name.
WITH RECURSIVE h(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM h WHERE n < 300)
INSERT INTO reports (task,revision,report,put)
SELECT 1000+n, 1, json_object('date',date('now',printf('-%d days',(n-1)/10)),'greeting','Good morning',
  'headline', CASE WHEN n%7=0 THEN NULL ELSE printf('Report %d: the night was quiet and the queue is short',n) END,
  'line', printf('%d orders, %d errors on the old page.', n*3, n%9),
  'sections', json_array(json_object('id','s','title','Items','count',NULL,'rows',json_array(
    json_object('id',printf('r%d',n),'key',NULL,'text','Fix the price','meta',NULL,'state',NULL,'owner',NULL,'time',NULL,
      'pick', CASE WHEN n%4=0 THEN json_object('options',json_array('Fix now','Later'),'recommended','Fix now','choice',NULL) ELSE NULL END,'comments',json_array()))))),
  strftime('%Y-%m-%dT%H:%M:%fZ','now',printf('-%d days',(n-1)/10),printf('-%d minutes',(n%10)*37))
FROM h;
UPDATE report_heads SET
  series = CASE task%5 WHEN 0 THEN 'trigger/morning' WHEN 1 THEN 'trigger/stock' WHEN 2 THEN 'trigger/nightly-backup-of-the-photo-archive-and-the-customer-database' WHEN 3 THEN 'trigger/weekly' ELSE NULL END,
  writer = CASE task%5 WHEN 0 THEN json_object('abbot',json_object('id','lookout','name','Lookout'),'trigger','morning','source','schedule','workflow','briefing')
    WHEN 1 THEN json_object('abbot',json_object('id','tally','name','Tally'),'trigger','stock','source','schedule','workflow','stock')
    WHEN 2 THEN json_object('abbot',NULL,'trigger','nightly-backup-of-the-photo-archive-and-the-customer-database','source','schedule','workflow','backup-check')
    WHEN 3 THEN json_object('abbot',json_object('id','lookout','name','Lookout'),'trigger','weekly','source','schedule','workflow','review')
    ELSE NULL END
WHERE task BETWEEN 1001 AND 1300;
-- The person opened report 21, which the bench reads, and every second one of the 300, so the shelf
-- shows both and no read of a report goes out while the bench measures.
INSERT INTO report_reads (person,runner,task,key,read_at)
SELECT 'me', '', task, NULL, put FROM reports WHERE task = 21 OR task % 2 = 0;
-- Report 21, which the bench reads, and the report before it in its series, 20, each gain 300 rows
-- with keys: 80 rows stay, 220 are new and 170 are gone, as a long daily report changes.
WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i < 249),
rows(task, section, k) AS (
  SELECT 21, 'backlog', 'B-' || i FROM n WHERE i < 80
  UNION ALL SELECT 21, 'backlog', 'B-' || (1000 + i) FROM n WHERE i < 20
  UNION ALL SELECT 21, 'moved', 'M-' || (2000 + i) FROM n WHERE i < 200
  UNION ALL SELECT 20, 'backlog', 'B-' || i FROM n WHERE i < 100
  UNION ALL SELECT 20, 'moved', 'M-' || (100 + i) FROM n WHERE i < 150),
long(task, section, body) AS (
  SELECT task, section, json_group_array(json_object('id', NULL, 'key', k, 'text', 'Row ' || k || ' of the long report',
    'meta', 'a line of context', 'state', NULL, 'owner', NULL, 'time', NULL, 'pick', NULL, 'comments', json_array()))
  FROM rows GROUP BY task, section)
UPDATE reports SET report = json_insert(report, '$.sections[#]',
    json_object('id', 'backlog', 'title', 'Backlog', 'count', NULL,
      'rows', json((SELECT body FROM long WHERE long.task = reports.task AND section = 'backlog'))),
    '$.sections[#]',
    json_object('id', 'moved', 'title', 'Moved', 'count', NULL,
      'rows', json((SELECT body FROM long WHERE long.task = reports.task AND section = 'moved'))))
WHERE task IN (20, 21);
