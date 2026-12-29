-- The Desk of a normal morning, for the README's picture: five asks and one stopped task, no
-- autopilot. serve.sh seeds it in place of seed.sql when SEED names it. shots.sh opens ask 1.
INSERT INTO bands (name, rank) VALUES ('blocker',0),('now',1),('today',2),('later',3) ON CONFLICT DO NOTHING;
INSERT INTO tasks (id,key,workflow,step,state,band,lane,trigger,source,repo,tldr,created,changed,entered,model,branch,reason) VALUES
(1,'ENG-312','implement','implement','asleep','now','platform','linear','desk-1','example/shop','Retry webhook deliveries that fail',strftime('%Y-%m-%dT%H:%M:%SZ','now','-3 hours'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-9 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-9 minutes'),'claude-opus-5-5','eng-312-webhook-retries',NULL),
(2,'ENG-305','implement','approve-pr','asleep','today','payments','linear','desk-2','example/shop','Show order totals in the customer''s currency',strftime('%Y-%m-%dT%H:%M:%SZ','now','-5 hours'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-24 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-24 minutes'),'claude-sonnet-5-5','eng-305-currency-totals',NULL),
(3,'ENG-309','implement','implement','asleep','today','payments','linear','desk-3','example/shop','Export orders as CSV',strftime('%Y-%m-%dT%H:%M:%SZ','now','-4 hours'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-41 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-41 minutes'),'claude-sonnet-5-5','eng-309-csv-export',NULL),
(4,'ENG-301','implement','approve-pr','asleep','today','search','linear','desk-4','example/shop','Cache product search results for 60 seconds',strftime('%Y-%m-%dT%H:%M:%SZ','now','-6 hours'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-58 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-58 minutes'),'claude-sonnet-5-5','eng-301-search-cache',NULL),
(5,'ENG-315','implement','implement','asleep','later','platform','linear','desk-5','example/shop','Rename the customer id column',strftime('%Y-%m-%dT%H:%M:%SZ','now','-2 hours'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-73 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-73 minutes'),'claude-sonnet-5-5','eng-315-rename-customer-id',NULL),
(6,'ENG-307','implement','implement','blocked','today','payments','linear','desk-6','example/shop','Refund partial orders',strftime('%Y-%m-%dT%H:%M:%SZ','now','-7 hours'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-95 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-95 minutes'),'claude-sonnet-5-5','eng-307-partial-refunds','Its tests need the payment sandbox key, which the vault does not hold yet');
INSERT INTO runs (id,task,step,tmux,session,agent,started,ended,ended_as) VALUES
(1,1,'implement','demo','demo-1','implementer',strftime('%Y-%m-%dT%H:%M:%SZ','now','-50 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-9 minutes'),'asked'),
(2,2,'implement','demo','demo-2','implementer',strftime('%Y-%m-%dT%H:%M:%SZ','now','-70 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-24 minutes'),'moved'),
(3,3,'implement','demo','demo-3','implementer',strftime('%Y-%m-%dT%H:%M:%SZ','now','-80 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-41 minutes'),'asked'),
(4,4,'implement','demo','demo-4','implementer',strftime('%Y-%m-%dT%H:%M:%SZ','now','-2 hours'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-58 minutes'),'moved'),
(5,5,'implement','demo','demo-5','implementer',strftime('%Y-%m-%dT%H:%M:%SZ','now','-100 minutes'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-73 minutes'),'asked'),
(6,6,'implement','demo','demo-6','implementer',strftime('%Y-%m-%dT%H:%M:%SZ','now','-2 hours'),strftime('%Y-%m-%dT%H:%M:%SZ','now','-95 minutes'),'blocked');
INSERT INTO asks (id,task,step,kind,revision,question,options,recommendation,tradeoff,title,text,what_waits,next_action,created) VALUES
(1,1,'implement','agent',1,'Which retry policy should the webhook sender use?','["exponential, capped at 10 min","every 30 s, 5 tries","no retry, as today"]','exponential, capped at 10 min','A retried event can arrive up to 10 minutes late, so receivers must accept events out of order.','Pick the retry policy for webhooks',
'The sender gives up after one failed request, so a receiver that restarts loses its events. I replayed 10,000 deliveries against a receiver that drops 2% of requests:'||char(10)||char(10)||
'| Policy | Lost | Retried |'||char(10)||
'| --- | --- | --- |'||char(10)||
'| Exponential, capped at 10 min | 3 | 2.1% |'||char(10)||
'| Every 30 s, 5 tries | 41 | 9.8% |'||char(10)||
'| No retry, as today | 212 | 0% |'||char(10)||char(10)||
'The 3 lost events had all failed for more than an hour. They land in the dead letter table, where the support tool can replay them.'||char(10)||char(10)||
'A receiver that answers 429 gets its next try later, so a busy receiver is never flooded. The retry loop is about 60 lines, with a test of each policy''s timing.',
'The run waits on the policy.','The agent writes the retry loop and its tests, then opens the pull request.',strftime('%Y-%m-%dT%H:%M:%SZ','now','-9 minutes')),
(2,2,'approve-pr','step',1,'Open the pull request for ENG-305?','["open","stop"]','open','Totals now round per line, so an order can differ by a cent from the old total.','Open the pull request for ENG-305','Checks are green. Totals show in the customer''s currency at the rate of the order''s day, and 14 new tests cover the rounding.','The pull request waits on your answer.','Priory opens the pull request.',strftime('%Y-%m-%dT%H:%M:%SZ','now','-24 minutes')),
(3,3,'implement','agent',1,'Should the CSV export include archived orders?','["leave them out","include them"]','leave them out','Support asks for archived orders about once a month, and they double the file.','Archived orders in the export','The export streams one row per order. Archived orders are 48% of the table.','The run waits on your answer.','The agent finishes the export.',strftime('%Y-%m-%dT%H:%M:%SZ','now','-41 minutes')),
(4,4,'approve-pr','step',1,'Open the pull request for ENG-301?','["open","stop"]','open','A product edit shows in search after at most 60 seconds.','Open the pull request for ENG-301','Checks are green. The median search time falls from 180 ms to 12 ms in the load test.','The pull request waits on your answer.','Priory opens the pull request.',strftime('%Y-%m-%dT%H:%M:%SZ','now','-58 minutes')),
(5,5,'implement','agent',1,'Rename the cust_id column in this pull request, or in a follow-up?','["in this pull request","in a follow-up"]','in a follow-up','A follow-up keeps this pull request to the model code, and the migration ships on its own.','When to rename cust_id','The rename touches 31 queries and one migration.','The run waits on your answer.','The agent renames the model and leaves the column.',strftime('%Y-%m-%dT%H:%M:%SZ','now','-73 minutes'));
-- How sure each agent is: three pips in the row, the word in the reader, and no option filled at low or none.
UPDATE asks SET confidence = 'high', rationale = 'It lost 3 events of 10,000 in the replay, against 41 and 212.' WHERE id = 1;
UPDATE asks SET confidence = 'medium', rationale = 'Support asks for archived orders about once a month.' WHERE id = 3;
UPDATE asks SET confidence = 'low', rationale = 'Either works; the follow-up keeps this pull request small.' WHERE id = 5;
