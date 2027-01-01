# Several runners

A factory can span several machines, each a runner with its own file in `runners/`. Each task is
owned by one runner at a time, which places its runs. This page explains how the runners agree on
owners through the log, what happens while one is away, and how a person moves a task. The decision
and its alternatives are in
[ADR 0003](../adr/0003-runners-own-tasks-through-claims-and-leases-on-the-shared-log.md).

![Two runners, a and b, and the log between them. Both read a task request and claim its key, and the first claim in the log wins, so a owns the task. Runner a publishes an alive message once a minute, the hold waiting, then the hold kept, and starts the first run once it reads kept back. When a is cut off, its kept tasks go on and its waiting tasks stay unstarted. Its lease ends 30 minutes after its last alive message, and b claims its waiting tasks and runs them. Back on the log, a reads it before any run and drops each task that moved to b.](../images/diagrams/runners.svg)

Each runner has its own Priory home, so Claude's folder trust does not carry between machines. A
task that moves can stop on its new runner's trust dialog, unless the factory sets
`trust_worktrees` (see [sessions.md](sessions.md#trusting-the-worktrees-and-the-clone)).

## When ownership applies

Ownership applies when the factory has two or more runner files. A daemon is the runner named by
its machine's hostname, and refuses to start on a machine without a runner file, as
[runners.md](../reference/runners.md#several-runners) shows. With one runner file or none, the one
daemon owns every task.

A [lead task](tools.md#hands-off) stays on the runner of the ask it answers, and a consult task on
the runner of the consult it answers. Its source event exists only in that runner's state file, so
the runner claims no key for it and starts it at once.

A daemon claims the key of each active task of its own whose key it does not hold, such as one
that feedback reopened after another runner claimed its key. The task waits with the reason
`waits for its claim to reach the log` until the claim comes back. When the claim loses, the daemon
drops its copy with the reason `owned by runner <name>`. When a factory that had one runner gets a
second, start the first runner's daemon first, so its claims of its own keys land first.

A runner can hold two tasks of one key, such as an older task that a revive or a comment brings
back after a newer task of its key ended. At most one task of a key is active on a runner, and the
key's claim stands for it, else for the newest task. So the older task publishes its claim again
and starts once the log gives it back. When another runner holds the key, the claim loses and the
daemon drops the older task with the reason `owned by runner <name>`.

A claim that has not come back 15 minutes after its task began to wait is a `claim` alarm on the
[desk](desk.md), unless the log is unreachable: the log's own banner says so then.

## Every runner reads the whole log

Each runner reads `factory.intake` as its own consumer, `priory.<runner>`, so every runner sees every
message in the same order. Each keeps only its own tasks in its own state file, `PRIORY_DB`. A
source event of a task that another runner owns finds no task here and is recorded as `ignored`,
while the owner routes it as [routing.md](routing.md) says. The runners publish their claims, holds,
alive messages, ask posts and task actions on the same output, as
[events.md](../reference/events.md#runners) lists.

The daemon stores each claim, hold, alive, post and applied message in its state file before it
publishes it, so a crash between the two publishes it at the next start. The log keeps the first
message of each id, so a message published twice adds nothing.

A runner refuses an alive, hold, post, applied, answer, dismiss, task action, pool release or
runbook message, or a claim, that names a runner with no file in `runners/`. It records the message as
`refused`, so a runner name the factory lacks owns no task and shows nothing on any desk.

No runner checks who wrote a message. Write access to the log equals a person's approval on every
runner: whoever can publish on it can answer any runner's ask, act on or give away any task, or keep
a stopped runner's lease alive. Give the log's credentials only to the runners and the people who
may approve.

### Autopilot across runners

`priory.autopilot.set` turns [autopilot](waits.md#autopilot) on or off on every runner. A runner
applies its own setting at once and the others' as it reads the log, where the last one wins. A
runner ignores an `on` dated at or before the last `off` it read or applied, so a person's later
`off` wins over an `on` that a cut-off runner publishes late. Until a runner reads its own setting
back, it ignores the older settings it reads, except an `off` dated at or after its own. The dates
are each machine's own clock, so a wrong clock can let an earlier `on` through or drop a later one.
A runner cut off from the log keeps its window until it ends or a person turns it off there.

## Claims

A task request whose key no runner holds creates no task at once. Each runner that reads it
publishes a claim of the key and records the request as `claiming`. The first claim in log order
wins. The winner creates the task from the request it stored. The others record the owner, and a
later request for the key goes to it: `elsewhere` on the others' inboxes.

A key whose task ended (`done`, `failed` or `dropped`) is free again: a new request claims it afresh.
A claim of a request that came before the key's last winning claim never wins, so a runner that
reads the log late does not start a finished task over. Another request of the key that arrived
while the claim was pending goes to the winner's task.

A claim carries its request's `subjects`, the tracker items the task is about (see
[Subjects](../intake/task-requests.md#subjects)), and every runner records them with the key. While
a claim of one key holds a subject and its task has not ended, a request of another key about that
subject, in the same workflow, joins that task:

- the runner that holds the subject routes the request into its task, and says so on the log as
  it does for a request it serves itself;
- every other runner records it as `elsewhere`, with the reason
  `waiting: linear:ENG-7 is active as cli:ENG-7`;
- when the two requests' claims cross on the log, the later one loses. The runner with the first
  one's task routes the later request into it once, however many runners claimed it, and every
  other runner records it as waiting;
- while the intake model still decides the first request, the later one waits. The holder routes
  it into the first request's task as it creates that task.

A request that waits and that no runner joined, because the holder's task had just ended or the
intake model dropped the first request, goes back to the requests that wait for a claim once the
holding claim's hold is `ended`. Every runner then offers it again, as a fresh request.

A request about a subject that a claim of another workflow holds, while that claim's hold has not
ended, claims nothing. Every runner records it as `skipped`, with the reason
`skipped: linear:ENG-7 is held by cli:ENG-7 in workflow groom`, unless the request carries
`alongside: true` (see [Subjects](../intake/task-requests.md#subjects)). Every runner reads the
holding task from its claim, the holder's own runner too, so all record the same outcome. Once
the holding claim's hold is `ended` with the outcome `failed` or a drop, every runner offers the
request again, as a request that waited; after `done`, it stays skipped.

A claim without `subjects`, as an older build sends, never loses by subject. Upgrade every runner
together, or an older one can start a task a newer one refused.

A keep-busy pick names the runner that picked it, and only that runner claims its key. Before it
picks, the picker passes over an item whose subject another runner's claim of another key holds,
in any workflow, until that claim ends (see [runs.md](runs.md#keep-busy)). A pick of a key another
runner holds goes to that runner, as any request of the key does.
[runs.md](runs.md#several-runners-and-one-pool) explains how runners share a pool.

### Comments on pull requests

A [comment or review trigger](../reference/triggers.md#comments-and-reviews) keys its task request
to the pull request. A task that owns the pull request through a subscription or its branch has
another key, so no claim shows it. Each runner keeps the other runners' newest
[`priory.watch.posted`](../reference/events.md#priorywatchposted), which lists each task's
subscriptions and branches. Before it claims a comment's task request, a runner checks, in order:

1. A task of its own owns the pull request, more than by
   [waiting for its merge](waits.md#a-wait-claims-no-work): the request joins that task, and the
   runner claims nothing.
2. Another runner's posting, at most 7 days old, lists the pull request or its head branch, other
   than with `only_waits`: the request is `elsewhere`, and that runner's task gets it.
3. Otherwise it claims the key, as above, so a pull request no task owns gets one task.

A task's branch is in its runner's posting from its first run, so a pull request a task opened is
covered from its first comment. A task done for under 7 days keeps each pull request it waited on
in the posting, with no `only_waits`, since a comment there [reopens
it](routing.md#feedback-reopens-a-done-task): the other runners leave the comment to its runner.
An older runner reads that line as any other. A subscription is posted up to 30 seconds after the task makes it,
so a comment that reaches the log first can start a second task on another runner.

## Placing tasks with filters

A task can carry labels, such as `project=oss`, from its trigger's `labels` or from
`priory request --label`. Each runner file can list filters, each with an optional window, as
[runners.md](../reference/runners.md#filters) describes. A runner takes only the tasks that every
filter whose window is open accepts. Take a desktop whose filter `!project=oss` applies on weekdays
from 08:00 to 18:00, and a server with no filter: by day the server takes the oss tasks, and at
night either runner can.

Each runner checks its own filters twice, on its own clock:

1. When it reads a request whose key no runner holds. A runner whose filters refuse the request
   sends no claim, and records the request as `unaccepted`. The first claim in log order still
   wins, so filters only decide which runners send one.
2. Before the first run or code step of a task it owns, in a factory of one runner too. A task its
   filters refuse waits with the reason `runner desktop's filter !project=oss holds it until 18:00`.
   This check skips a task that ran any step, and lead, investigator and sweeper tasks.

A runner keeps a task it claimed when its window closes before the task's first run. The task stays
`waiting` on the log and runs when the window lifts; `priory give` moves it before then. Moving it
by itself would need a takeover that reads each runner's filter files, and two runners with
different copies of `runners/` could then both take the key. Keeping it changes no claim rule, so
[Why no task runs twice](#why-no-task-runs-twice) holds. A task that started never moves for a
filter. A takeover asks the filters too: a runner leaves a lapsed `waiting` task alone while its
filters refuse it. A filter does stop the idle process of a started task's
[kept run](sessions.md#when-a-kept-process-stops), and the task's next wake resumes it in a new
process on the same runner.

When no runner's filters accept a request, no runner claims it. Every machine lists it in
`priory tasks` and `priory desk` with no runner and the reason `no runner accepts it until 18:00`,
the first time a runner's filters lift, or `no runner accepts it` when no window ever lifts. Each
runner checks its unaccepted requests again at its own alive message, once a minute, and claims the
first request of each key its filters accept by then. Once a runner wins a key, or holds it again
after feedback reopened its task, every unaccepted request of that key goes to its task.

A runner can serve a request with no claim: it joins or coalesces the request into a task of its
own, or keeps it in a pool pinned to it. The other runners see no claim, and those whose filters
refuse the request would list it as waiting forever. So the runner that served it publishes
[`priory.request.settled`](../reference/events.md#prioryrequestsettled) with the request's id, and
every other machine records that request as `elsewhere`. A settle marks only requests still
`unaccepted` there: a request that machine claimed or dropped first keeps that outcome. The message
names request ids, never a key, so a later request of the same key still waits or is claimed as
usual. On a factory with several runners, every request joined or coalesced into a local task
costs one log message.

A runner that upgrades to a build with this message sends it once, on its first tick, for every
request it served before. Every machine also applies the settles its older build recorded as
`ignored`: a runner on that first tick, and a view-only machine on each start, where it sends
nothing. So every machine, runner or view-only, clears its waiting requests whatever order it
upgrades in.

`priory cancel [DIR] KEY` drops such a request on every machine through `priory.task.dropped`. The
close of the key's issue or pull request, the removal of a review request the reviewer did not
answer, and a Linear issue that leaves its view drop them too. A drop takes each machine's
`unaccepted` requests and the `claiming` ones whose claim it has not published yet. A drop never
decides who wins: a claim on the log when the drop is read still wins, and
`priory cancel RUNNER:KEY` then drops the task.

### Upgrading runners that use filters

Upgrade every runner of a factory in one go. A runner on a build without filters or drops claims
every request of a free key, including one that a person or a close dropped on the other machines.
The task then runs on that runner alone, because every machine accepts its claim. Runners on a
Postgres log are upgraded by hand, one after the other, with no gap.

## Holds and leases

The owner publishes each task's hold, with the task's generation, whenever either changes:

| Hold | The task | Can another runner take it |
| ---- | -------- | -------------------------- |
| `waiting` | queued or ready, and no run of it ever started | yes, once its runner's lease ends |
| `kept` | running, blocked, held, or asleep on an ask or a wait, or given by a person and not yet held by its new owner | only when a person gives it |
| `ended` | done, failed or dropped | no |

An `ended` hold also says how the task ended, in `outcome`: `done`, `failed`, `workflow` when its
workflow dropped it, `person` when a person dropped it with `priory cancel` or a hold's drop, or
`moved` when another runner took its key. Its `by` says who decided: `person`, or the workflow and
step. Every runner keeps the last outcome of each key, so a later pick of the same subject and
workflow settles on any runner (see [Subjects](../intake/task-requests.md#subjects)).

Each daemon publishes `priory.runner.alive` once a minute. A runner's lease ends 30 minutes after
its last alive message. Lease times compare message times in log order, never a reader's clock, so
every runner agrees on which lease ended at which message.

Leases live in their own table. The inbox keeps each alive and diocese heartbeat only for a day
after the newest one, so it does not grow by thousands of rows a day. Once an hour the daemon
deletes the older ones, at most 1,000 a pass, and goes on in the next pass until none is left.

On Postgres, an alive, claim or held message takes the time the database stored it, so the leases
compare one clock. On herdr-bus, each message keeps its sender's time, so a takeover compares two
machines' clocks. Keep the runners' clocks synchronized, with NTP, or a runner whose clock runs
ahead takes waiting tasks before their lease ends.

When a runner reads its own alive message, it claims each `waiting` key of another runner whose
lease ended before it. That takeover wins only if the old owner sent no alive message in between
and the key is still `waiting`. The new owner creates the task from its request.

A runner never starts the first run of a `waiting` task at once. It publishes `kept` first, and
starts the run only once it reads that back from the log. If a takeover lands before it, the
takeover wins and the runner drops the task. If `kept` lands first, the takeover loses. So no run of
a task that moved had started. A task that feedback reopens waits the same way, since the log still
says its key `ended`. A request that another runner claims before then wins the key, and the runner
drops its copy with the reason `claimed by runner <name>`.

A `kept` task never moves by itself. A runner cut off from the others keeps its started tasks
going, so a second runner that started them over would run them twice. A task asleep on an ask
keeps its ask and sessions on its runner, so an answer given elsewhere reaches it there.

### A say moves with its task

A person's say to a task that has not started is kept for its first run
([desk.md](desk.md#say)), whether `priory say` ran on the task's runner or came over the log. So is
a say to a done task whose pull request no event named yet. The owner lists the newest 20 kept says
in the task's [`priory.task.held`](../reference/events.md#priorytaskheld), in `says`, and publishes
it again when the list changes. Each say keeps one name on every runner, `<runner>:<prompt>` after
the runner that first kept it, or `<runner>:late/<id>` for a say to a done task.

A say belongs to the task it was said to. A task that is `done`, `failed` or `dropped` lists none of
its kept prompts, and they stay on its runner for a revive. A done task still lists its late says.

A runner that takes the task over, or is given it, keeps the says of the old owner's last held
message before the claim. The task's first run on the new runner reads them after its step's
prompt, as it would have on the old one. A say taken back over the log before the claim stays out, when the unsay named the generation of
that held message: the old owner refuses one at another generation.
A claim of a key whose task ended carries the says kept for that done task the same way.

Four rules keep a say the person's own and read once:

- Only a person's own say moves. The state records who spoke each kept prompt, and a message
  another task's agent sent with the `message` or `hand_over` tool, or with `priory add` to the
  task's key, stays on its runner. A run's add reaches the task as `Task <id> says:`, quoted as
  data.
- A runner keeps `says` only from the runner that owns the key in its claims. Another machine's
  held message cannot add one. A held message without `says`, from a release before them, clears
  the ones before it. The `kept` a runner sends before a first run, which has no `spec` either,
  clears nothing.
- A message carries only the person's words. The new runner adds `A person says: ` itself and
  marks the prompt as a person's say, so the words never stand as a bare prompt.
- The old owner drops its copy of the task when it reads the claim, and takes back each say it
  kept, so no run there reads one.

The old owner also compares all its kept says with that same held message. A say the log did not
carry gets a note to the person, such as one kept just before the runner stopped, one past the
newest 20 or one a revive queued: `Your say to task <id> was not sent: runner <name> took the task
over before this runner put the say on the log. You said: TEXT`. An agent's message gets a note on its sender's task instead:
`Task <id>'s message to task <id> was not sent`. The notes wait until the old owner runs again.

A runner names `carried-says` in its alive messages' `features`. An older runner ignores `says`
without failing, and takes a task over without its says, as before. The old owner then sends the
person the note above, ending `runner <name> took the task over, and its Priory carries no says`.
An older old owner sends no `says`, so a newer runner that takes its task carries nothing and
nobody is told.

`priory unsay [DIR] <key> <say>` takes a moved say back on whichever runner holds the
key, through [`priory.task.acted`](../reference/events.md#priorytaskacted) with `act` `unsay`.
`priory unsay <task> <prompt>` on the old runner, after the move, refuses and names that command.
A say taken back with `priory unsay` on its own runner just before that runner stopped can still
reach the new runner, when the last held message on the log lists it. One taken back over the log
cannot.

### A log outage with a diocese

When the log itself is down, no runner can publish an alive message. Once it is back, the first
runner to publish would see the others' last alive messages more than 30 minutes old, and take
their `waiting` tasks before their queued alive messages land.

The diocese prevents that. Its view daemon, `priory daemon --view-only --diocese`, publishes
`priory.diocese.alive` once a minute, stamped by the log like an alive message. Every runner reads
those heartbeats in log order:

- A pause of more than 3 minutes between two heartbeats is a gap: the log was down.
- No lease ends while the latest heartbeat is more than 3 minutes old.
- After a gap, every lease runs again for 30 minutes from the first heartbeat back.

While the heartbeats go on, leases end as they do without a diocese. A heartbeat proves only that
the log took a write: a runner whose own link to the log is cut loses its lease as without one.

When the diocese's daemon stops while the log stays up, every takeover waits. The silence counts
from the first runner alive message the log takes more than 3 minutes after the last heartbeat. An
hour later, the diocese counts as gone and leases run as without one, until its next heartbeat.
During that hour, `priory give` says the lease is frozen, and `--force` moves a task anyway.

## A runner cut off from the log

A daemon that cannot reach its log keeps running its own tasks:

- A run that started goes on, with its turns, results, local asks, answers and waits. A person
  answers a local ask with `priory answer` on that machine.
- No run of a `waiting` task starts, and no code step's action runs while the log says `waiting`.
  The task's reason is `waits for its claim to reach the log` until its `kept` comes back.
- Each claim, hold and alive message waits in the state file's queue, oldest first. Only the newest
  alive message is kept, since a lease runs from the last one.
- The daemon tries the log again 2 seconds after it fails, then twice as long after each failure,
  up to 1 minute.

The log is unreachable when the server cannot be reached, closes the connection, or does not answer
within the `[log]` [`timeout`](../reference/factory.md#log). Until a call that hung ends, each later
call gives up at once, so a hung link costs one timeout per try and leaves no stack of waiting
calls. A refused password or a bad statement is no lost link: the daemon stops with that error.

Meanwhile the desk shows the banner
`the log is unreachable since <time>: <error>; <n> messages wait to publish`, and folds this
runner's tasks that wait on the log under it (see [desk.md](desk.md#the-logs-fold)). On that
machine,
`priory give`, `priory cancel KEY` of an unclaimed request, a memory verdict, and every write to
`<runner>:<ask>` or `<runner>:<key>` refuse with
`the log is unreachable since <time>: try again when it is back`, since this runner's view of the
owners and asks is as old as its last read. `priory add` publishes to the log, so it fails too. The
daemon's [`log` metrics group](metrics.md#the-log-group) draws the cut over time.

## A runner back from away

A daemon reads the log before it starts any run and before it publishes what it queued. A task that
moved while it was away is dropped with the reason `moved to runner <name>: its lease ended`.
Answers given meanwhile on other runners apply in log order. Then it publishes its queue in order,
at most 100 messages and 1 MB of them to a call on the log, and always one. It starts no new call
after 1 second, and the next pass sends the rest. Each queued message keeps its id, so one
published twice adds nothing.

When the log refuses a call, the daemon sends that call's messages one at a time and stops at the
first one the log refuses. The messages before it leave the queue. It and the messages after it
stay, in order. An unreachable log or a locked state file leaves them for a later pass. Any other
error stops the daemon. `priory daemon --once` sends until the queue is empty or the log fails.

## Why no task runs twice

A task runs on two runners only if one runner takes over a task that runs on the other. A takeover
wins only when both hold:

- the owner's last alive message is 30 minutes or more before the takeover, in log order, and
- the task is still `waiting` at the takeover's place in the log.

A runner cut off from the log never starts a `waiting` task, since it cannot read its `kept` back.
So a task that runs there was `kept` on the log before the cut, and no takeover wins it, however
long the cut lasts. A task that was `waiting` stays unstarted on the cut-off runner, so the runner
that takes it over runs it first and alone. `priory give --force` is the one exception: a person
moves a task whose owner may still run it, on purpose.

## Every runner's asks

Each runner posts its asks on the log, as `priory.ask.posted`, each time any part of one that a view
shows changes. Every other runner keeps the latest post of each ask, so `priory asks`, `priory desk`
and the web view list every runner's asks. Another runner's ask has the id `<runner>:<ask>`, its
`runner`, and `last_seen`, when that runner was last alive. The views say when that runner was last
seen once it is quiet for over 3 minutes.

A post carries a `version`, apart from the question's `revision`. A refused answer changes the ask
without revising the question, and an answer closes it at the same revision, so only the version
orders posts. A runner keeps the post with the highest version, so a post read twice, or late,
changes nothing. A runner that is away keeps its asks listed, and they still take answers, which it
applies when it reads the log again.

## Every runner's tasks

Every runner stores each claim, hold and alive message it reads. So `priory tasks`, `/api/tasks` and
the web view's Work lists each task another runner holds, from its claim: its key, its runner, its hold,
`last_seen`, and the workflow, band, lane and title of its request. A task whose hold is `ended`
leaves the list.

A held task's hold message also carries its hold: its reason and the conditions that release it.
So `priory queue`, `priory tasks`, their JSON and the task's page show another runner's held task
with the same `reason` and `conditions` as a local one, such as
`held: later, until a person releases it`. A
`task` condition names the other task's key. A deploy hold shows its phase, as its owner's reason
says it, and its owner sends the hold again each time the phase changes. The reason has no release
note for an issue's blockers, and a runner on a build that sends no hold shows none.

The task's `id` stays null here, since its number is its runner's. Its row opens its page at
`/tasks/<runner>:<key>`, which `/api/tasks/<runner>:<key>` serves from what crosses the log:

- Each runner posts each of its tasks as `priory.task.posted` when a part its page shows changes:
  its state, step, band, lane, progress, reason, TL;DR, results, asks, or the newest event of
  its Linear issue or its pull request, or an active task's [stage](../reference/workflows.md#stages).
  It posts an active task, and a task it posted before once more when it ends. A task that ended
  before the runner first posted is never posted. An upgrade to a release that knows stages, or a
  reload that changes a step's stage, posts each active task whose stage changed once, 20 a tick.
  With 50 active tasks, that is 50 posts over 3 ticks.
- Each post carries the task's brief, plan, results, asks, steps, progress and pull request. Each
  text is cut at 4 KB, and a request or issue description at 20 KB. Each list keeps its newest 40
  items, and each result's attachments keep only their kind and caption. An ask's
  [pictures](asks.md#pictures-in-an-ask) stay on the runner. The ask's own post names each by its
  hash, and the page fetches the bytes as [asks.md](asks.md#another-runners-pictures) says.
- A post stays under 64 KB. Past that, it drops the oldest results, then asks, then steps, and
  counts each drop under `dropped`. The page then says the older ones are only on the runner.
  If the post is still too big, it drops the plan's and the brief result's `data`, then cuts
  their texts to 512 bytes, and names each loss under `dropped`.
- Between posts, a runner posts an active task's [`doing`](doing.md) alone, with no `task`, at
  most every 5 minutes and only when its sentence or time changed. Every other machine puts it on
  the task post it follows when it is newer, so another machine's sentence can lag by up to 5
  minutes.
- Every other machine keeps the post with the highest `version` per runner and key. No machine
  records a task post in its inbox: the version alone decides, so a post read again changes
  nothing.
- The page adds the claim's hold, `last_seen`, generation and submissions, and the runs that runner
  posted as `priory.run.posted`.

The terminal stays on its runner unless the factory sets `[log] task_screens`, as [Another
runner's screen](#another-runners-screen) says. Priory does not know where the owner's view is: a
runner file names no address, and each `priory serve` listens on loopback by default. So the page
says where the terminal runs. The page and the panels offer the actions of [Acting on another
runner's task](#acting-on-another-runners-task) that the hold allows, and show the newest
submission.

### A task's detail on request

With `[log] task_details = true`, another runner's task page also shows the parts its post leaves
out, as far as the web view draws them: the queued and held prompts, each run's scores and
compactions, and what it spent. The [design
note](../design/views-from-any-machine.md#a-tasks-whole-page-on-any-machine) weighs this against
copying them on every post.

1. A read of `/api/tasks/<runner>:<key>` publishes
   [`priory.task.detail.wanted`](../reference/events.md#priorytaskdetailwanted) when this machine
   holds no detail of the task, or one received a minute ago or more. One thread publishes the
   wants, as [asks.md](asks.md#another-runners-pictures) says of pictures, so no read waits on the
   log.
2. The runner that holds the task answers another runner's daemon or a view-only machine, and only
   a want under 2 minutes old: a want it reads late, after a cut-off, gets nothing. It reads the
   task's newest generation and sends
   [`priory.task.detail.sent`](../reference/events.md#priorytaskdetailsent), at most once a minute
   for each machine. Each string is cut at 4 KB, each list keeps its newest 40, and the detail
   stays under 64 KB, dropping the oldest prompts, then scores and compactions. Every string, at
   any depth, that holds one of the factory's secret values or a secret's shape, by the rules of
   [doing.md](doing.md), crosses as null with `withheld` on its item. The scan reads only the part
   that crosses, the first 4 KB and 512 bytes more, so a long prompt costs no more than a short one.
3. Only the machine that wanted it keeps the detail, the newest by `read`. It keeps only a detail
   of the shape above, with a `read` that parses, and drops a part of another shape. The page shows
   it over the post's fields, and `detail` says what it is: `kept` with `read`, `fetching` before
   the first reply, `away` when the runner is quiet past 3 minutes or was never seen alive, `older`
   when its alive message names no `task-details`, or `off` without the key. An `older` or `off`
   page shows no detail, so a runner that turned its key off leaves none in view. A read wants
   nothing from a runner that is `away` or `older`, so neither gets a want it cannot answer.
4. The daemon's hourly pass, on a view-only machine too, deletes the details of tasks no runner
   posts any more, and those received over a week ago.

Each runner names `task-details` in its alive message's `features` while its factory sets the key.
An older runner never names it, so it gets no want, and its page shows the post alone. An older
machine records each detail message it reads as an `ignored` inbox row, as it does a picture's
want.

An older release refuses a factory that sets either key, since it does not know the key. Set
`task_details` and `task_screens` once every machine of the factory runs this release.

### Another runner's screen

With `[log] task_screens = true`, another runner's task page shows its live run's screen. The page
reads `/api/runs/<runner>:<run>/screen` as it reads a local run's. That read answers with the
screen this machine received last and `taken`, when the runner read it, and publishes
[`priory.run.screen.wanted`](../reference/events.md#prioryrunscreenwanted) once that screen is 10
seconds old. Until the first screen comes, it answers `503` with `Fetching the screen from
<runner>`. While the runner sends a reason instead of a screen, it answers `503` with that reason
and `refused`. It answers `404` for a run that ended and with `[serve] terminal = "off"`, and
`404` with `unshared` for a runner whose alive message names no `run-screens` and without the key.
The page says each case in its own words.

The runner that holds the run notes each want under a minute old, and its daemon reads up to 4
wanted screens a pass, outside any transaction, as [serve.md](serve.md) reads one: with no
scrollback, the factory's secret values and secret shapes replaced with `[redacted]`, and no screen
at all when a secret stays visible after redaction. It sends
[`priory.run.screen.sent`](../reference/events.md#prioryrunscreensent) to that machine, with its
top rows cut to keep 48 KB. Before it sends one, it looks for a secret an application broke across
rows itself, and sends its reason instead of the screen when it finds one:

- It strips each row's colours, and at both ends its box borders and the spaces beside them. It
  joins the rows with no space between them and checks them as the detail's strings are checked.
- A row that ends in `[redacted]` before a row that starts with a token's characters counts as a
  token cut in two: redaction hid its first half, so the joined rows no longer show it whole.

A screen the same as the last one sent to that machine goes as its hash alone. The machine that wanted it keeps only a screen whose rows are strings, under
48 KB.

Redaction is best effort. It misses a token in a shape it does not know, a value under 8 bytes, a
secret in a variable the factory does not name, and a password in plain words. Of the secrets broken
across rows, it misses one whose parts sit in two columns side by side, as in a split pane, and one
with other text between its parts. Neither check hides
what is no secret but still private: a prompt or a screen can name a file path, a machine, another
task or a person. The log keeps each screen and detail it carries as it keeps every message, and
`priory log compact` never removes them, since it deletes journal messages only. So every reader of
the log may read what got through, for as long as the log keeps it. So both keys are off by default,
and a factory whose log must not hold them leaves them unset. The machine that wanted a screen
shows only the newest of each run for 10 minutes, and its daemon's hourly pass deletes older
ones, on a view-only machine too.

The task's detail follows the same checks text by text: a text that holds a secret value or a
secret's shape crosses as `withheld`, with no text. The same misses apply: a password in plain
words in a prompt or a score's reason crosses.

## Every runner's reports

A [report](reports.md) lives in its writer's state file. Each runner posts it on the log as
[`priory.report.posted`](../reference/events.md#prioryreportposted) each time its revision moves:
a write by its agent, a pick, or a comment verb. Every other machine, runner or view-only, keeps the
post with the highest revision of each runner's task. So `priory report list|show`,
`/api/reports`, `/api/reports/latest` and `/api/reports/{task}` answer the same on every machine.

- Another runner's report has the task `<runner>:<number>`, with its number on that runner, its
  `runner` and its task's `key`. Each of its comments has the id `<runner>:<id>`.
- `/api/reports/latest` takes the report written last on any runner. A report of this machine wins
  a tie.
- A post stays under 64 KB, as a task post does. A report over 60 KB travels in numbered parts:
  posts of the same revision with `part`, `parts` and `body`, a piece of the report's JSON text.
  Another machine keeps the parts and shows the revision once it has all of them. Until then it
  shows the older revision. It drops a part over 60 KB, and every part of a revision whose parts
  pass 512 KB in all. It drops the parts of a revision that waited an hour, or once a part of a
  newer revision comes.
- A report over 512 KB travels in one post, with no sections and with `cut`, its size in bytes.
  Every other machine then says its sections are only on its runner.
- A post carries the report's `writer`, `series`, `picks` and `comments_open`, outside its
  sections, so a report too big for its sections keeps them. A post from a release before them
  has no writer. Its series is `trigger/<name>` when its key is a schedule's firing,
  `schedule:<name>@<time>`, and null otherwise.
- The inbox keeps no report post, so a post read twice changes nothing.

A runner that upgrades to a build with report posts treats every report its agent wrote before
then as history. It posts the 30 newest of the last 30 days, newest first, 3 a minute, so the log
and older machines' inboxes take them slowly. Every other report of its history stays on its
runner. A report written after the upgrade posts at once, and a report it posted once posts again
at each new revision, however old. A restart posts nothing new, since the runner keeps the
revision it last posted of each report.

A machine on an older build records each report post as `ignored`. Once it upgrades, it mirrors
those posts once: a runner on its first tick, and a view-only machine on each start. A writer on an
older build posts nothing, so its reports show on its own machine only until it upgrades.

### Picking and commenting on another runner's report

`priory report pick`, `comment`, `reply`, `resolve` and `reopen`, and their
[endpoints](../reference/serve-writes.md#writes), act on the report they name, with `--task TASK` or
the endpoint's `report`. Unnamed, they act on this machine's report when only it holds the pick or
row, else on the newest report of the one runner that holds it. Pick ids and row keys are unique
on one machine only, so when reports of more than one machine hold it, the write is refused and
asks to name the report. A reply, resolve or reopen names another runner's comment as
`<runner>:<id>`. A comment with an anchor on a part other than a row names its report
always ([reports.md](reports.md#what-names-a-part)).

The machine first checks its copy of the report with the checks of the local verb, and with the
same sentences, such as `task 7's report is at revision 5, not 4`. A write that copy refuses is
refused at once, and nothing is published. Otherwise the machine publishes
[`priory.report.picked`](../reference/events.md#prioryreportpicked) or
[`priory.report.commented`](../reference/events.md#prioryreportcommented) for that runner. Only
that runner applies it, through the checks of the same local verb, so its check decides. When the
copy here was older than the runner's report, the runner refuses it with its own sentence. A
comment on a row by its id or key travels as it did before anchors. A comment on any other part
travels with `comment` set to `anchor`: a runner on a release before anchors refuses it as a
malformed comment and stores nothing, so the person sees why, and no thread lands on a row.
Several comments sent at once travel as one message with `comment` set to `several`, which such a
runner refuses whole in the same way ([reports.md](reports.md#on-another-runners-report)).

The runner publishes [`priory.report.applied`](../reference/events.md#prioryreportapplied) with
the outcome, and then posts the report's new revision, so every view converges. The CLI command
waits up to 15 seconds for the outcome, and prints what the local verb would. When none comes by
then, or that runner is not alive, it says the write applies when the runner reads the log. The
endpoint answers `202` at once, so no write waits on a slow runner, and the view shows the write
once the report's new revision comes. The CLI reads the log from the factory that
`PRIORY_FACTORY` names, else from the current folder, as `priory answer RUNNER:ASK` does.

A run's comment or reply stays on its own runner: it comments only on its own task's report, or an
abbot's run replies on a report that abbot wrote. So an abbot whose message wake runs on another
runner than its report cannot reply in that report's threads
([reports.md](reports.md#the-abbots-reply)). A
process inside a run cannot write on another runner's report, or answer or dismiss another
runner's ask, even with `PRIORY_SESSION` unset. The CLI refuses it with the sentence the daemon
gives a run's person-only line, as `priory add` checks it.

## Every runner's abbots

An [abbot](abbots.md)'s caps, breaker and wakes live in the state file of the runner that runs its
wakes. That runner posts what the abbot's panel shows of them on the log as
[`priory.abbot.status`](../reference/events.md#prioryabbotstatus): its state, when the state
started and ends, its breaker's ask, its spend, at most 20 workers and its last 10 wakes, with
each cost already priced. So `priory abbots` and `/api/abbots/{id}` answer on every machine.

- A runner posts for each abbot with a task on it. It reads each one again every 30 seconds, and
  posts when what it read changed, so an abbot posts at most twice a minute. It posts each one
  once as it starts, and again 5 minutes after its last post, changed or not. So a post more
  than 10 minutes old means its runner stopped.
- A worker's or wake's id in the post is `<runner>:<key>`, which opens that runner's task, and
  the breaker's ask is `<runner>:<ask>`.
- Every other machine, runner or view-only, keeps the post with the highest `epoch`, then
  `version`, per runner and abbot. The epoch is when that runner's state file first posted the
  abbot, so a recreated state file that starts again at version 1 replaces the older posts. The
  inbox keeps none, so a post read twice changes nothing.
- A machine drops a post whose fields have the wrong type, whose version or epoch is out of range,
  or whose `at`, state start or wake times are more than 5 minutes ahead of its clock. It logs one
  line naming the runner and abbot.
- When several runners posted for one abbot, a machine serves the one whose newest wake started
  last. A runner that posts the abbot itself always serves its own state of it. Another runner
  serves its own state unless a post has newer wakes. When it serves a post, the panel names the
  runner and says when it read it, as `from`.
- The abbot's page says "From desktop, 2 min ago" under the state line. Past 10 minutes, that line
  turns to `--warn-text` with an alert icon, so a stale post reads as stale.
- A view-only machine that holds no post yet shows no state line and no meter, and one line in
  place of Workers and Wakes.

No write travels this way. A person's resume, retire and breaker answer keep their paths:
`priory.abbot.set`, and the breaker's ask, answered on its runner as
[Answering another runner's ask](#answering-another-runners-ask) describes.

A machine on an older build records each status post as `ignored`. Once it upgrades, it mirrors
those posts once: a runner on its first tick, and a view-only machine on each start. A runner on an
older build posts nothing, so its abbots' state shows on its own machine only until it upgrades.

## A machine that only views

`priory daemon --view-only [--diocese] [DIR]` serves every runner's asks and tasks on a machine with
no runner file, such as a laptop. It needs the factory, its log, and a state file of its own. It
reads `factory.intake` as the consumer `priory.view.<hostname>`, and records each runner's claims,
holds, alive messages, posts, reports, abbot statuses, outcomes and memory candidates as a runner does. With `[serve]`, it
serves them as [serve.md](serve.md#several-runners) describes.

A view-only machine can list every runner's asks and tasks, answer or dismiss an ask as
`<runner>:<ask>`, act on a task as `<runner>:<key>`, give a task with `priory give`, drop an
unclaimed request with `priory cancel`, accept or drop [memory candidates](skills.md), record
`priory seen`, mark a report read with `priory inbox read` or the Desk's Read, pick and comment on
every runner's [reports](#every-runners-reports), and notify a browser of every runner's asks. Each write it sends names the runner
that applies it, or names none, as a memory verdict or a request drop does.

A task added from its web view, or with the `add` tool of `priory mcp --outside`, goes to the log
as `priory add` sends it, and the runner whose filters accept it claims and runs it. The machine
first checks every runner's filters: when none ever accepts the request, it refuses it and
publishes nothing. When none accepts it yet, the reply's `reason` says until when. It checks
`relates` against its own state, which holds no task, so it refuses a request with `relates` as
`no task <id>`. Add that request on the runner that holds the related task.

A read of another runner's note goes to the log as
[`priory.notify.read`](../reference/events.md#priorynotifyread). That runner marks its own note
read, and each view-only machine marks its copy read, so every desk agrees. The view-only machine
marks its own copy read first. When the log refuses the read, the reply says the note is read there
only, and reading it again sends it again. A note posted by an older
runner names no seq, so a read marks only this machine's copy. A runner that reads one of its own
notes sends the same message, so the copies on view-only machines leave their desks too.

Its Desk, Queue, Tasks, Runs and History pages count every runner's work, as each runner's own do. A
runner says each task's state in its held message, posts each run as it starts and ends, and says
each merge of a pull request its task owned
([events.md](../reference/events.md#prioryrunposted)). Every other machine lists those tasks in
their state, ended tasks among the last day's, live and recent runs with their runner, and counts
those merges. The attention report counts the person's answers and dismissals on every runner's
asks from the asks it mirrors. A runner on an older build sends none of these, so its tasks show
with no state, and its runs and merges show on its own machine only.

It claims no task, starts no run and publishes no alive, hold, claim or post message, so no lease
depends on it. It records a task request as `unaccepted` until a runner's claim wins its key, then
as `elsewhere`. Its socket refuses every other write, such as `priory resume` or a snooze, with
`this machine is view-only: it runs no task and changes none here. ...`.

It refuses to start on a machine that has a runner file, and in a factory of fewer than two runners,
which posts no ask. It takes no `--once`. Give each view-only machine its own hostname: two that
share one read the log as one consumer and each miss what the other read.

## Answering another runner's ask

`priory answer <runner>:<ask>`, `priory dismiss <runner>:<ask>` and their
[endpoints](../reference/serve-writes.md#writes) publish the write on the log instead of sending it to this
machine's daemon. Each first checks this runner's copy of the ask: one that copy shows closed, or at
another revision, is refused at once, and nothing is published. Only the named runner applies the
write, through the same check as a local one: the first answer to a revision stands, and a later
one is refused. A runner that is away applies it when its daemon starts again.

Each write is a submission, named by its message's id. The runner publishes `priory.ask.applied`
with the submission and its outcome, `answered`, `dismissed` or `refused` with the reason, so a
person sees what became of an answer on any machine.

A [comment on the plan](asks.md#comments-on-a-plan) of another runner's ask, and its removal, go
the same way, as `priory.ask.commented` and `priory.ask.uncommented`. The machine that sends one
also checks the comment's quote against the posted plan. Its outcome is `commented`, `uncommented`
or `refused`, and the comment shows on every machine once the runner posts the ask again. Each
machine keeps every comment and removal it reads in the ask's `comment_submissions`, so a refusal
shows on the machine that sent it. A resend with the same call id is the same message, which the
log holds once. An answer
sent with `--comment` carries its comments inside `priory.ask.answered`.

An answer that runs the ask's [command](../reference/tools.md#commands-an-answer-runs) runs it on the
ask's runner, and needs `--run` (or `run: true`), or is refused with `Runs on <runner>`. An ask of
this machine whose name is `<runner>:<ask>` is answered here first.

## Acting on another runner's task

`priory resume`, `cancel`, `release`, `revive` and `say` with `<runner>:<key>`, and their
[endpoints](../reference/serve-writes.md#writes), publish the action on the log for that runner to apply.
Each names the task by its key and its generation, never by its number, which only its runner
knows. Without `--generation`, the command sends the generation this runner last read for the key.

The generation tells the task the person saw from its revived or reopened self: a cancel that waits
in the log could otherwise apply after a revive. So two checks refuse an action when the key or the
generation moved:

1. Here, from this runner's copy of the claims: `no runner holds <key>`,
   `runner <owner> holds <key>, not <runner>`, or
   `task <runner>:<key> is at generation <now>, not <sent>`. Nothing is published.
2. At the named runner, when it reads the action. It refuses it when another runner holds the key
   now, or its newest task of the key is at another generation. Otherwise it applies the action
   through the same checks as the local command. Only this check decides.

Each action is a submission. The runner publishes `priory.task.applied` with its outcome, `applied`
or `refused` with the reason, and every runner lists each task's submissions until then. A runner
that is away applies the actions sent to it when its daemon starts again, in log order. An ended
task leaves the list, but this runner still holds the key's claim and generation, so a revive needs
no `--generation`. A hold has no remote form: hold the task on its runner.

A key's newer task starts at generation 1 again, so an action sent to the old task and read after
the new one started can apply to the new one.

### Saying to a task by its key

`priory say [DIR] <key> <text>` sends a say to the task of `<key>` on whichever runner holds it,
done tasks included. A key wins over the `<runner>:<key>` form, since a key's source, such as `cli`,
can be a runner's name too. A task this runner holds gets a local say, and its `--generation` is
checked against the task's generation now.

For another runner's task, when the owner's lease is over, the command prints the submission at once
with `runner a is not alive (last seen <time>); the say applies when it starts again`. Otherwise it
waits up to 15 seconds for the outcome: `say of task a:<key> applied by a`, the runner's refusal, or
the submission line when no outcome came yet, since the say still applies later. A key no runner
holds fails with `no task has key <key> on any runner, and no runner is named <source>`, or with
`no task has key <key> on any runner` when the key has no source.

## Giving a task to another runner

`priory give [DIR] <key> <runner> [--force]` publishes a claim of the key for `<runner>`, from the
runner that owns it, whatever the hold. Use it to move a started task off a runner that will not
come back.

While the owner's lease is live, `priory give` refuses with
`runner <owner>'s lease lasts until <time>, and <owner> may still run <key>: give it then, or pass --force`.
A runner cut off from the log goes on running its started tasks, so a task given then runs on two
runners until the old one reads the claim. Pass `--force` when the owner is down for good or you
accept the overlap.

Each runner acts when it reads the claim. A given key is `kept` from the claim on, until its new
owner publishes its own hold, so the old owner never takes it back. A task given to a runner that
never comes back stays there until a person gives it again. The new owner starts the task over from
its request. The old owner ends its live run and drops its copy with the reason
`given to runner <runner>`.

A held task stays held. Its owner publishes the task's open hold in each
[`priory.task.held`](../reference/events.md#priorytaskheld), so every runner reads it before the
claim. The new owner holds the task with the same reason and the conditions not met yet. A task the
hold waits on is named by its key, and the condition is met once the log says that key ended. A key
the new owner knows nothing of keeps the task held. A held batch entry's wait on another entry stays
on the old runner, so on the new runner a hold left with no other condition waits for a person.
A [deploy hold](runs.md#waiting-for-a-deploy) keeps its commit or pull request, environment, delay
and give-up time, so the task still releases itself after the deploy. The new owner judges it on
its own deployment events, and the delay counts from GitHub's success time, so it ends when it
would have on the old owner.

`priory give` reads this machine's state file to find the owner. It refuses a key no runner holds or
whose task ended, a runner without a runner file, and a lead or consult task, which stays on the
runner of the ask or consult it answers. A runner this machine saw alive whose runner file is gone
gets `runner <runner> left the factory: its runner file is gone`.

The web view gives a task through
[`POST /api/tasks/{runner}:{key}/give`](../reference/serve-writes.md#giving-another-runners-task). It
never forces a give, and it also refuses a runner whose filters refuse the task now. The claim
records `by`: `cli` or `serve`.

## Room on the log

Each runner measures its room on its own machine, so another runner cannot tell whether it has
room. A runner says so on the log with
[`priory.runner.wanted`](../reference/events.md#prioryrunnerwanted), a want. The
[runner moves design](../design/runner-moves.md) uses wants to move waiting tasks and place picks.
An offer answers a want, as [Moving a task to a runner with room](#moving-a-task-to-a-runner-with-room)
describes.

A runner sends a want when it could start one more task now. Its queue's last pass started
nothing, no queued task waits for room, and its machine has room for an agent's default `memory`
(see [room.md](room.md)). No pause, usage cap or factory spend cap holds either. The want carries
its free memory and disk past its floors in whole GB, its load and load ceiling to a tenth, and the
lanes, triggers and batches it cannot start: those at `max_running`, at the review limit or rollout
window, or at a spend cap. It names a batch by its key, since a batch's id is each machine's own.
It also names the repositories it has a clone of. While the checks still pass, it sends the next
want 2 minutes after the last. After a check fails, the runner checks again 30 seconds later, not
on every tick. A runner that is full, paused or stopping sends none, and neither does a factory of
one runner file. A runner cut off from the log queues its wants, and once back it publishes only
the newest, and none when that one is 3 minutes old or older.

Every other runner keeps only each runner's newest want, in one row that each later want replaces.
It writes no inbox row for a want, and no want reaches a task, a trigger or an agent. A view-only
machine drops wants. A build older than wants records each one as an `ignored` inbox row, which its
prune never deletes. Once a runner upgrades, its hourly prune deletes them. A view-only machine
does not prune them, so its old rows stay.

A want counts while it is less than 3 minutes old in log time, which is the newest alive message
this machine read. The life is longer than the 2 minutes between wants, so a runner whose room holds
never reads as full in between. An older want, or none, reads as no room: a silent runner never
reads as one with room. On Postgres, a want takes the time the database stored it, as an alive
message does, so wants compare one clock. On herdr-bus, a want keeps its sender's time, so clock
skew only lengthens or shortens its life.

An alive message may name `features`, what its build knows beyond older builds, such as
`carried-says` ([A say moves with its task](#a-say-moves-with-its-task)) or `report-abbot-comments`
([reports.md](reports.md#another-runners-report)). A message without the list
names none.

`priory runners` shows each runner's last alive message, its features, its room from its newest
want, and the want's age, in tab-separated columns. Ages count from log time while this machine's
daemon runs and reaches the log, and from now while the daemon is stopped or cut off, since log
time stops moving then. A view-only machine and a factory of one runner keep no wants, so they show
every room as `unknown`. A listing looks like this:

```text
runner  alive  features  room  full
desktop  0s ago  -  21 GB memory, 140 GB disk, load 3.2 under 19.8; want 60s old  lanes owner/name
laptop  30s ago  -  no room: its want is 4m old  -
```

## Moving a task to a runner with room

With [`[moves]`](../reference/factory.md#moves), a task that waits for room on a busy runner goes
to a runner that has room, and starts there once. Without the table no runner offers a task, and
its alive messages stay as before.

A runner keeps since when each of its queued tasks waits for room: its reason says `waits for room`,
or that it waits behind a task that does. A task that stops waiting, even for one pass, starts over.
Once a task waited `offer_after`, 10 minutes by default, its runner offers it to another runner's
live want with [`priory.task.offered`](../reference/events.md#priorytaskoffered). It offers its
tasks in start order, one per want. With `prefer_clones`, a want from a runner with a clone of the
task's repository goes first.

A runner never offers a task that cannot run elsewhere or must stay:

- a task with a run or an action, or one its runner published as `kept`;
- a task a person gave to its runner, or a pick of a pool that names its runner;
- a task stacked on another task, whose base stays on its runner;
- a task with an ask, since its answer stays on its runner, as a `pre` script's answered question
  does;
- a lead's, an investigator's, a sweeper's or a jam's task, or a task of a batch;
- a task whose labels the other runner's filters refuse now, or whose lane or trigger its want
  lists as full;
- a task that other runner declined in the last hour.

No runner offers while a runner whose last alive message names no `offers` feature has a runner
file: an older build would read the move as the task's end. A runner sends no `offers` either
when its own copy of the factory has no `[moves]`. A runner whose lease ended holds moves off too,
since it may wake with that build and read the log since. The desk then says `moves are off:
runner laptop does not read offers`. Delete the runner file of a machine that will not come back
before moves can work. A runner file with no alive message does not hold moves off. A view-only
machine sends no alive message, so the gate cannot see its build: run the release with moves on
every view-only machine before you set `[moves]`, or it reads a move as the task's end and does not
show the task on its new runner. Once `[moves]` is gone from a runner's factory, it forgets the
desk's line and every wait for room, so that a later `[moves]` starts each wait over.

The first offer of a want that a runner reads takes the want, so no other task is offered to it.
The runner the offer names checks it on its own state. It answers each want once, its want must
still be live, no pause, usage cap or factory spend cap may hold, and no task of its own may wait
for room. Its own filters must accept the task, and
it must have the task's workflow and the variable of each secret the workflow's steps and agents
name. It then claims the key with a claim that names the offer. Otherwise it sends
[`priory.task.declined`](../reference/events.md#priorytaskdeclined) with its reason. A decline
because another offer took the want, `want taken`, does not block the task's next offer to that
runner.

The claim alone moves nothing. Its owner reads it and consents, if its task still waits and never
started, and nothing of the key waits in its queue to go out. It drops its task and publishes an
`ended` hold with outcome `moved`, `to` and `offer`, with the task's hold, says, band, place and
age at that moment. Every runner moves the key to the claimant at that hold, while the owner still
holds the key: it finds the offer and the claim that answered it by their ids, so a hold or another
offer of the owner that landed in between changes nothing. The new owner creates the task from its
request, without asking the intake's model again. It runs a shared pool's pick that named the old
owner, as any runner that holds the key of a pick does after a takeover. It then publishes `kept` and starts it on read-back, as any first start does. Until its
first hold, every runner records the says and hold the move carried as the new owner's, so a
takeover of it carries them on.

Until the claim, any hold of the key or any other claim of it voids the offer, so a `kept` that
lands first keeps the task on its runner. A new task request of the key does not void it. After the
claim, only a hold from the owner voids it: that is the owner keeping the task. A claim that answers
an offer and wins a takeover, because the owner's lease ended, takes the key as any takeover does.
A takeover or a person's give that lands before the owner's consent takes the key, and the consent
then passes nothing. The old owner tells the person of each say its consent carried that the
winning claim does not carry.

The task keeps what a person put on it: its band and hold, its says, its place among the tasks a
person ordered, and its age in the queue, so it starts before the tasks that queued after it there.
Its approved plan, its answers and its pictures travel as they do for a takeover. The old task's
reason says `moved to runner laptop: no room on desktop for 12 minutes`. The new task's events
list the owner's `moved` hold, and its `moved` field says `moved from runner desktop: no room there
for 12 minutes`. `priory desk` lists each move of the last 24 hours, as `moved
github:acme/widgets#42 to laptop after 12 minutes waiting for room on desktop`.

[claims-model.md](claims-model.md) checks the exchange with TLA+.

## Limits

- On herdr-bus, the runners share the log as one file. On Postgres (see
  [ADR 0002](../adr/0002-a-factory-chooses-herdr-bus-or-postgres-for-its-event-log.md)), it travels
  between machines, and a runner cut off from it keeps going as above.
- A task that moves starts over at its workflow's start. Its old worktree, branch and sessions stay
  on the old runner.
- Each ask change, each report revision and each runner's alive message, one a minute, adds a
  message to `factory.intake`. A runner with room adds a want every 2 minutes, so it sends 90
  heartbeat messages an hour and a full one 60.
- Snoozes stay on their machine: another runner's ask cannot be snoozed here.
- When tasks on two runners own one pull request and one of them ends, the other runner's posting
  still lists it, and the first runner can claim a comment's request and start a new task.
- A task its runner claimed waits there while that runner's filter holds it, even when another
  runner would accept it.
