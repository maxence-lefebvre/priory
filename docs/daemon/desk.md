# Desk

The desk is what waits on a person: asks, blocked and failed tasks, reports and to-dos. It gathers
them in one list, oldest first, so a person sees every decision the factory needs from them without
reading each task.

`priory desk` first prints the lines that hold work back: the pause (see [Pause](#pause)),
[autopilot](waits.md#autopilot), each [spend cap](spend.md) reached, each abbot whose percent
[caps](../reference/abbots.md#caps) hold nothing for want of a rate, each
[review limit](runs.md#review-limit) and [rollout window](runs.md#rollout-window) that holds a
task, each lane or trigger at its [`max_running`](runs.md#at-most-so-many-running) that holds a
task, the [keep busy](runs.md#keep-busy)
lines while pooled items wait and the picker requests nothing, and one per pool that is skipped,
off or down, with the count of its items folded under it, and the
[intake banner](#intake-banner). A stalled queue is a `stall` row, not a line. Then it lists what waits on a person, oldest
first: since, [priority](#the-next-thing), kind, id, task, lane, what and the task's generation.
[serve.md](../reference/serve.md#desk) lists the fields of `priory desk --json`.

| Kind | Id | What | Since |
| ---- | -- | ---- | ----- |
| `ask` | the ask | its question, then its options; `routed to <lead>: ` first for an ask a lead answers, by `hands-off` or `priory handover` (see [tools.md](tools.md#hands-off)) | it was asked |
| `delivery` | the outside ask | `the answer did not reach <session> after <N> tries: <error>`, with `1 try` when N is 1 and N the tries that ran, until the ask is asked again, or `priory deliver` clears or retries it (see [asks.md](asks.md)) | its last try ended |
| `blocked` | the task | its reason | the task last changed state |
| `failed` | the task | its reason, then `revive: priory revive <task>` | the task last changed state |
| `prompt` | the outbox prompt | `a prompt was typed but never confirmed: <text>`, for an `uncertain` prompt. For the oldest queued prompt of a run whose prompts wait 30 seconds or more: `a dialog on the agent's pane holds this prompt back: <question>; answer it: priory attach <task>: <text>`, titled `task <key> <title>: a dialog asks: <question>`, or `tmux cannot read the agent's pane, so no prompt is typed: <text>` (see [outbox.md](outbox.md#typing-a-prompt)) | it was attempted, or the wait began |
| `command` | the answer's action | `Priory stopped while answer <answer> to ask <ask> ran <argv> in <dir>: check the target`, for an `uncertain` command (see [tools.md](../reference/tools.md#commands-an-answer-runs)) | it ended |
| `held` | the hold | the task's reason: why it is held, and until what. For a marked task with a live run, `holds after this turn: <reason>`, and for one that runs a command, sleeps or is blocked since, `holds once it is ready: <reason>` (see [runs.md](runs.md#holding-a-running-task)). A planned hold has no row of its own in `priory desk`: its chain's `planned` row stands for it (see [Planned holds](#planned-holds)) | it was held, or marked |
| `planned` | the chain's root | the chain's line, such as `5 tasks wait on cli:42`, then the command that releases one and the chain's tasks. One row per chain of planned holds, in place of their `held` rows, in `priory desk` only (see [Planned holds](#planned-holds)) | its oldest member was held |
| `aggregate` | `<workflow>/<step>`, such as `implement/approve-plan` | `` <n> plans wait at <step>: <id> <question>; <id> <question>; answer each with `priory answer` ``, each question cut to its first line and 60 characters, in place of the `ask` rows of its members. `priory desk` prints it; the JSON keeps the asks (see [Aggregates](#aggregates)) | its oldest member was asked |
| `batch` | the batch | its title and counts, then which entries start next: `Invoice exports: 1 merged, 3 started, 2 planned. Next: ENG-41 and ENG-42 start when ENG-40 merges.`, each task named by its key without the source. One row per going batch, in place of the `held` rows of its entries (see [Batches](#batches)) | the go |
| `memory` | the memory grant | `waits for <N> GB: <command>`, then `; grant <id> of task <task> holds <N> GB for <time>` for the longest held grant. A grant held past an hour while others wait has its own row: `holds <N> GB for <time> while <n> grants wait: <command>` (see [room.md](room.md#memory-gate)) | it was requested, or granted for the held row |
| `memories` | `memories` | `` <n> memory candidates wait for a person: <name>, <name>; see them with `priory memories` ``. One row while any candidate waits (see [Memory candidates](#memory-candidates)) | the oldest candidate was written |
| `stall` | the stall | `short of <resource> by <missing>; task <task> waits for room`, while the [queue is stalled](room.md). A `warning` for its first 5 minutes, then an `alarm` unless a person [acknowledged](#acknowledge) it | the queue stalled |
| `jam` | the jam | `The queue[ on <runner>] is full: <key> has waited <time> for <missing>; held by <holders>`, each holder a live run's promise or a held memory grant with its task's key and title and its start, largest first, once the [queue is jammed](room.md#jams). The item also carries `title`, the first sentence; `head`, the head's `name`, `key` and `title`; `next`, what happens next; `holders`, the list; and `runner`. An `alarm` unless a person [acknowledged](#acknowledge) it, and the room's turn | the head began to wait |
| `review` | the record's id | `<lane or batch> stayed at its review limit since <time>: its pull requests wait for a person and its new tasks wait to start`, without the new tasks for a batch whose every entry ended, once the count stayed at the limit for `[queue] review_limit_notice` (see [runs.md](runs.md#a-limit-held-too-long)) | the count reached the limit |
| `pattern` | the failure pattern's id | `` <workflow>/<step>: <n> tasks stopped for one reason: <text>; see it with `priory patterns show <id>` ``, for an open pattern of at least `[patterns] least` tasks, 2 by default (see [patterns.md](patterns.md)) | its latest task stopped |
| `base` | the repository and branch, such as `owner/repo@main` | `main of owner/repo is red: lint, test (test a::b panicked); 2 tasks wait on it: 12, 14`, each red check of the base's newest snapshot followed by its error line in parentheses when the intake read one, one row per base branch that the checks gates of active tasks wait on (see [waits.md](waits.md#a-red-base-branch)) | the first gate began to wait |
| `comment` | the inbox sequence number of the newest comment | `<owner/repo#N>: a comment, the newest by <login>, reached no agent: <reason>; <url>`, or `<n> comments`. One row per pull request whose comments, reviews or thread comments from a person reached no agent 15 minutes after they were written (see [Comments no agent read](#comments-no-agent-read)) | the newest comment was written |
| `claim` | the task | `its claim of <key> has not come back from the log since <time>: check its runners with priory runners, then drop it with priory cancel <task> or request it again`, once its task waited 15 minutes for its claim while the log answers (see [runners.md](runners.md#when-ownership-applies)) | the task began to wait |
| `queue` | the task's place in the queue | its band, then its reason when it has one | the task last changed state |
| `sweep` | the script's run | its command, then `running`, or its status and output: for the open stall, or for a scheduled run, with no task, while it runs or after it failed | it started |
| `report` | the report's inbox sequence number | `<source>: <line>`, for an unread report | it was posted |
| `todo` | the to-do | its text, then `, due <time>` when it has one (see [To-dos](#to-dos)) | it was added |
| `retired` | the task | `its worktree was removed to free disk; it resurrects from <branch> when its wait fires` | it retired |
| `worktree` | the worktree's path | why it stays, then its size (see [sweep.md](sweep.md)). Also each folder or file in the trash: see [The trash](sweep.md#the-trash) | `-` |

It lists only asks and prompts of active tasks. It lists no prompt whose run ended after the task
moved on, unless the prompt holds a person's `say` that neither it nor its copy confirmed. Then come the `queue` rows in start order, then one `worktree` row per worktree the sweep keeps
and per folder in the trash. `priory asks` prints every open ask. Both leave snoozed items out,
unless you pass `--all` (see [Snooze](#snooze)).

## Batches

A going batch shows as one `batch` row until it ends, with its planning task's `task` and `key`. A
held entry whose every open condition is a batch edge has no row of its own: the batch row stands
for it. An entry held on a condition with an open ask, such as the ask a failed predecessor raises,
keeps its own `held` row and its Release button. A `batch` row never ranks as the next thing, since
it asks for nothing. See [batches.md](batches.md#in-the-web-view).

## Planned holds

A planned hold is a held task whose every open condition ends without a person. The desk folds
planned holds into one line per chain, such as `4 tasks wait on cli:42`, so the holds that need a
person stay in sight. The line asks for nothing: it never ranks, is never `next`, and does not
count as waiting on a person.

| Condition | Planned while |
| --------- | ------------- |
| another task, by id or by another runner's key | that task has not ended |
| a batch edge (`merged`, `waiting`) | the task it waits on has not failed or been dropped |
| a pull request's merge | no close without a merge came in, and the intake can read its repository |
| a Linear issue, or its blockers | always: the issue closes as another task's work |
| a time | the time is still ahead |
| a person | never |

A hold keeps its own `held` row when any open condition is not planned, and when a condition has
an open ask, such as the ask a pull request closed without a merge raises.
A merge's repository is unreadable while the intake's last live poll failed it, no live poll read
it cleanly, and the intake's `github` report is open, which [`[intake]
alarm_after`](../reference/factory.md#intake) delays. The row then ends with `; the intake on <host>
cannot read <owner/name> since <time>: <error>`. The next clean poll of the repository folds the
hold back into its chain. A hold with no condition
waits on a person. A running task marked to hold keeps its row too: it does not wait yet.

A chain is the tasks that wait on the same root. A task waits on its first open condition. When
that condition is another planned hold, the task joins that hold's chain, so `ENG-8` held after
`ENG-7`, held in turn after the running `ENG-6`, both join the chain of `ENG-6`. A pull request, an
issue or a time is the root of its own chain, and every hold that waits only on a time joins one
`time` chain.

`priory desk` prints one `planned` row per chain in place of its `held` rows, with the tasks to
release: `priory release <task>` releases one as before. `priory desk --json` keeps each member in
`items` with `planned`, its chain's root, leaves it out of `ranked`, and adds `planned`, one entry
per chain (see [serve.md](../reference/serve.md#desk)). A reader that does not know `planned` lists
the members' `held` rows as before. The web Desk draws each chain as one line under Also waiting,
which opens to its `held` rows and their Release buttons.

A `task` condition is met once the task it names ends, failed or dropped included, so the waiting
task is released and leaves the desk. Until the daemon meets it, the hold keeps its own row.

## Aggregates

When two or more open asks wait at the same human step of the same workflow, `priory desk` prints
one `aggregate` row in place of their `ask` rows, such as `2 plans wait at approve-plan: 12 Approve
the cache plan?; 14 Approve the retry plan?`. Each member shows its id and its question, cut short,
so a person sees what each answer is about. A member is an ask of a step (`kind = step`) of a task
on this runner. Members group by their place among the warnings too.

An ask that only a person answers stays its own row, so its command and step stay in sight:

- an ask whose answer lets an irreversible step run;
- an ask that runs a command;
- an ask at a step that `approves` an irreversible step, or inside an irreversible step that is not
  `autonomous`. The daemon records these steps from the factory at start and on each reload, by the
  same rule that keeps such an ask from the lead.

A snoozed ask, an agent's ask, another runner's ask and an ask of a batch entry join none: the batch
row already stands for the entry.

Each member stays an ask of its own. `priory asks` lists it, `priory answer` answers it, and a
person acknowledges, snoozes or hands it to the lead alone. `priory desk --json` keeps every member
in `items` and `ranked`, and adds `aggregates`, so a view that does not draw aggregates lists the
asks as before. The web Desk draws each aggregate as one row in its band, and its page opens each
member.

A new member sends one push, as every new ask does, with the aggregate's title, its new count and
the member's task, such as `3 plans wait at approve-plan; task cli:42`, and opens that ask in its task's thread. The aggregate itself sends
nothing, and each member [repeats](serve.md#repeats) once as an ask does.

## Unrouted events

`priory desk` prints a count line before its rows for each of these, from the last 24 hours. None
is an alarm. `priory inbox --unrouted` shows them all. When any is counted, `ranked` ends with one
`unrouted` item, the person's turn, whose `what` counts the first three kinds, such as `3 events no trigger
took`. The web view's Desk shows it as one card with the acts that route them.

- Events about a resource some task owned or subscribed to that reached no task. Events no task
  ever owned are not counted. See [routing.md](routing.md#events-that-reach-no-task).
- Events a task kept while it was not running, at least 5 minutes old, that no agent read yet. See
  [routing.md](routing.md#events-no-agent-read).
- Requests a trigger's `pre` script dropped, whose key no task has since. They made no task, and
  their issues stay in their views with none. See [pre.md](../intake/pre.md#one-decision-per-event).
- Comments and reviews from someone outside the repository, whose outcome is `outsider`.

```text
3 events reached no task in the last 24 hours. See them with `priory inbox --unrouted`.
```

## Comments no agent read

A `comment` row shows a person's comment on a pull request that no agent read within 15 minutes.
It covers comments, reviews and review thread comments from the last 7 days. A comment counts when:

- someone with write access wrote it, so its outcome is not `outsider`;
- it is not a bot's and carries no agent marker. The factory's own login counts, since a person
  posts with it;
- Priory watches its pull request: a task owned it or subscribed to it, or a trigger requested a
  task for the comment;
- no agent read it: no confirmed prompt carries it. A run's first prompt carries the events its
  task kept, so a run that starts after the comment arrives reads it;
- its pull request did not close or merge after it;
- it is not the person's own comment on a task that ended `dropped`. A person who dropped the task
  stopped it on purpose. A teammate's comment there still shows, since no agent will read it.

A request another runner served (`elsewhere`) has no row here, since this runner cannot see whether
that task read it. The reason names the task that has the comment and why it did not read it:
`task <id> ended <state>`, `is held: <reason>`, `is in a turn since <time>`, `sleeps, and the
comment did not wake it`, `is blocked` or `waits in the queue`. With no task, it names the
trigger's request outcome. The row leaves the desk once an agent reads the comment or the pull
request closes, or when a person [acknowledges](#acknowledge) it. A new comment brings it back.

## The next thing

The desk ranks what waits on a person, so a client can show one next thing. `priory desk --json`
and `/api/desk` carry the ranked items as `ranked`, and the first one that can be next as `next`.

Each item carries a `priority`, one of `alarm`, `warning`, `caution` and `info`, from the model in
[desk-alerts.md](../design/desk-alerts.md#the-model). It names how much the item needs a person.
The desk ranks alarms first, then warnings, cautions and info. Inside each priority, the items no
one [acknowledged](#acknowledge) come first, then the acknowledged ones. Inside each of these two
parts, asks come first among the warnings, in three groups, then every other warning, and each
group lists its items oldest first.

| Priority | Items, in order | Can be `next` | `why` |
| -------- | --------------- | ------------- | ----- |
| `alarm` | `blocked`, `failed`, an `uncertain` `prompt` or `command`, a `delivery`: an answer that did not reach its session, a `base` row: a red base branch that tasks wait on, a `claim` row: a task whose claim did not come back from the log, an unread `intake` report: a source that fails to poll, an unread `landed wrong` report: a task's merge that is red on its base branch or was reverted, an unread `stall` report: a run that stalled or sat behind a Claude Code panel (see [health.md](health.md#stalls-and-the-handler)), an unacknowledged `stall` row that lasted 5 minutes: a queue that waits for room it lacks, and an unacknowledged `jam` row: a queue whose head waited for room past `[queue] jam_after` | yes | `work stopped and waits on a person` |
| `warning` | 1. Asks that open a door: an ask whose answer lets an irreversible step run (its risk is `irreversible`), and an ask of a task that reviews a pull request, whose key ends in `:review:<login>`. 2. Plans: another ask at a human step, such as `approve-plan`. 3. Every other ask, such as an agent's or an outside one. 4. A `pattern`, a `comment`, a `review` row, a `memory` row for a grant held past an hour while others wait, and a `stall` row in its first 5 minutes or acknowledged | yes | ``it runs `<argv[0]>` in <target>`` for an ask that runs a command (see [tools.md](../reference/tools.md#commands-an-answer-runs)), ``it lets step `<step>` run`` for another ask that approves an irreversible step, `it reviews a pull request`, `it approves a plan`, or `it waits on a person` |
| `caution` | `held`, except a planned hold, `retired`, and a `memory` row for a grant that waits for room | no | `it waits on a person` |
| `info` | `todo`, `memories`, every other `report`, and `sweep` | only a `todo` | `a to-do of yours` for a to-do, else `it waits on a person` |

A caution clears by itself, and an info item waits until a person chooses to read it, so neither is
ever `next` and neither notifies. A to-do is the one exception: a person wrote it to be done.

The queue, the worktrees that stay, a `batch` row, a [planned hold](#planned-holds) and a snoozed
item never rank, even with `--all`.
They carry the priority `info`. Each ranked item also carries `title`, the line a notification
carries (see [serve.md](serve.md#desktop-notifications)).

## To-dos

A to-do is an item a person owns on the desk, with no task or agent attached. `priory todo add`
adds one, with an optional band and due time, and `priory todo done` marks it done, so it leaves the
desk ([cli.md](../reference/cli.md)). Both go to the daemon over its socket, as `priory answer`
does. An open to-do ranks with the info items and sends no notification, but it can be the next
thing. The CLI and the JSON keep the due time in UTC; the web Desk shows it in the
viewer's local time, such as `due tomorrow 09:00`.

## Sign-in to-dos

A to-do named `Sign in to <connector>` asks a person to sign in to an MCP server that an
unattended run could not use (see [guard.md](guard.md#connector-sign-in)). There is one open item
per connector, however many runs were denied. It leaves the desk when a person marks it done, or
when a later run calls another tool of that connector and the guards allow the call. The daemon
gives each run the connectors with an open item in `PRIORY_CONNECTORS`, so the run's hook sees such
a call and tells the daemon, waiting one second at most. A run started before the item was added
does not clear it. If the connector still needs a sign-in, the next denial adds the item again.

## Memory candidates

While any memory candidate waits for a person, the desk shows one `memories` row for all of them,
so reviewing memories costs one look a day, not one per memory. In `priory desk --json` and
`/api/desk`, the item carries `candidates`, as [memories.md](../reference/memories.md) lists them.
It ranks as info and is never the next thing. A person accepts or drops each with `priory memories accept ID` or `drop
ID`, and the row leaves once none waits. See [skills.md](skills.md#memories-agents-write).

## Reports

`priory post [--title TITLE] SOURCE LINE` stores one report line on the inbox for a person to
read, and prints its sequence number. The daemon routes it to no task. `SOURCE` matches `[a-z0-9-]{1,32}`, and the
sources the intake and the daemon publish under, such as `github`, `intake`, `stall` or `attention`
([attention notices](trace.md#attention-notices)), are refused,
so a script cannot pass for an event. `LINE` is one line of at most 4,000 characters: a longer
one is refused. `TITLE` is one line of at most 80 characters. A report Priory posts itself, such as an intake error, is cut at 4,000 characters,
ending in `…`.

An unread report shows on the desk as a `report` row, under **Notes** with the notes agents send
with [`notify`](../reference/tools.md#notifytitle-text). The desk calls them notes, so they differ from
the structured reports under History's Reports filter. In Needs me on the web, Notes come right
after Asks, so the Needs me count is every row the view lists. A row shows one line: the title,
which is the note's or the report's own, or else the first sentence of its text, cut at a word to
80 characters. The desk listing gives each report row a `note` with that `title`, the whole `text`
with its line breaks, its `source`, and the `key` and `runner` of another runner's note. A click or
`Enter` on the row opens the whole text in a modal, one paragraph per block between blank lines,
with Read and Open task. `priory inbox read SEQ`, or the Desk's Read button, marks it read,
and it leaves the desk. A note's read goes to every machine that holds a copy (see
[runners.md](runners.md#a-machine-that-only-views)). The intake marks a `landed wrong` report of a
red merge read once the base branch recovers (see
[pull-requests.md](../intake/pull-requests.md#when-the-base-branch-recovers)). A revert's report
stays until a person marks it read.

A systemd unit can report its own failure with `OnFailure=` and a template unit whose `ExecStart`
runs `priory post systemd "%i failed"`, with `PRIORY_DB` set to the daemon's state file.

## Intake banner

The intake records each poll of each source, `github`, `linear` or `slack`, in the state, under its
host name. Two intakes that poll one source keep a row each, so the good polls of one never hide
the failures of the other. [`[intake] host`](../reference/factory.md#intake) names the one machine
that may run the intake. On a Postgres log, the intake also publishes each tick's outcomes as
[`factory.intake.polled`](../reference/events.md#factoryintakepolled), and each daemon that reads the
log records them in its own state. So the banner on every runner shows the health of the intake
that feeds it.

- When a source's poll fails, the banner reads `the intake on <host> retries <source> since <time>:
  <error>`. Nothing ranks as an alarm yet: a single failed poll, such as a GitHub 504, clears on the
  next good poll.
- When its polls have failed for [`[intake] alarm_after`](../reference/factory.md#intake), the
  intake posts one report from `intake`, `<source> on <host>: <error>`, and the banner reads `the
  intake on <host> fails to poll <source> since <time>: <error>`. It posts again only when the
  error's text changes. The source's next good poll marks the report read and clears the banner.
- When a source the triggers need cannot start, such as Linear without `LINEAR_API_KEY`, the
  intake posts its report at once, then exits, and systemd restarts it.
- When a `github` poll has more reviews to look up than
  [one poll reads](../intake/github-polling.md#calls-and-cost), it counts as failing until a poll
  looks them all up.
- When no source polled in the last 5 minutes, the banner is `the intake has not polled since
  <time>: waits on GitHub, Linear and Slack cannot fire`. A factory whose intake never ran shows no
  banner.
- A source last recorded more than 5 minutes before the newest one is one no intake polls any more.
  The banner leaves it out, and the next poll of another intake marks its report read.

A trigger's failing `pre` script posts an `intake` report too, which ranks as an alarm but adds no
banner (see [pre.md](../intake/pre.md#when-it-fails)).

### Waits on a failing source

A wait on a repository's events cannot fire while the intake fails to poll that repository, so the
daemon's checks gates time out and ask a person (see
[waits.md](waits.md#checks-that-stay-pending)). Such a `ci-timeout` or `red-base-timeout` ask folds
under the failing intake's unread `github` report when all of these hold:

- The intake's last poll failed to fetch the gate's own repository. An error that names no
  repository, such as a review poll's or the thread backlog, folds nothing.
- No other intake polled that repository cleanly in the 5 minutes before the newest poll.
- The repository was already failing when the gate's wait started: when the gate was made, or for a
  `red-base-timeout`, when it [parked](waits.md#a-red-base-branch) on its red base. A
  repository that began to fail later in the wait folds nothing, since its events could have come
  before the failure.

The report's line ends with `` ; it folds <n> timed-out waits; see them with `priory asks` ``, and
`priory desk --json` and `/api/desk` carry the asks as the report's `folded`. A folded ask does not
rank, is never the next thing, and sends no notification or repeat. `priory asks` still lists it,
and an answer to it works as before.

The daemon matches an ask to a repository by the ask's name and its gate's stored resource, such as
`github:owner/repo#7`, never by the row's text. It learns each repository's poll from the intake's
[`factory.intake.polled`](../reference/events.md#factoryintakepolled) `repos`. An intake before that
field folds nothing. Every other ask stays a row of its own.

Once the repository polls again, the report is read and each folded ask that is still open returns
as a row. It sends no notification at once: the daemon counts it as a new sighting, so it
[repeats](serve.md#repeats) once after `[desk] repeat`. An ask first raised while it
folds never gets its first push, so that repeat is the only notification it sends.

The banner also carries the daemon's own troubles, joined by `; `:

- `the log is unreachable since <time>: ...`, while the daemon cannot reach its log (see
  [runners.md](runners.md#a-runner-cut-off-from-the-log)), with what it folds (see
  [The log's fold](#the-logs-fold));
- `the kit fails to fetch since <time>: ...`, while the last fetch of the kit failed (see
  [skills.md](skills.md#a-kit-repository));
- `fetching <owner>/<name> fails since <time>: ...`, while the sweep cannot fetch a repository
  that still has worktrees, with the folders to remove when git says its remote is missing (see
  [sweep.md](sweep.md#a-clone-that-fails-to-fetch));
- for 24 hours, a restore of the agents slice's limits, or why the daemon left them alone (see
  [room.md](room.md#restoring-the-limits));
- `the daemon's unit <unit> has KillMode=<mode>, ...`, while a systemd user unit with
  `KillMode=control-group` or `mixed` runs the daemon, with a second line when the tmux server
  shares its cgroup. Each start checks again, and a start under `KillMode=process` clears it (see
  [running-as-services.md](../running-as-services.md#fix-the-daemons-unit-warnings));
- for 24 hours, a removal that left files elsewhere than it found them (see
  [sweep.md](sweep.md#off-the-tick));
- for 24 hours, a tick of the daemon's loop that took over 10 seconds (see
  [home.md](home.md#long-ticks)).

### The log's fold

While this runner cannot reach its log, the desk folds the `queue` row of each task whose reason is
`waits for its claim to reach the log` under the log's line. It matches each task's stored reason,
never the row's text. `priory desk` adds the count to the line, such as
`the log is unreachable since <time>: <error>; it folds 2 queued tasks`. `priory desk --json` and
`/api/desk` carry the rows as `log.folded`.

Nothing else folds. A run that started goes on during the cut and its hook events reach this
daemon (see [runners.md](runners.md#a-runner-cut-off-from-the-log)), so a `stall` report then is
almost always a real hang: it stays a ranked alarm and can be the next thing. An ask never folds,
and neither does another runner's row, even while that runner is quiet. The `stall` row of a
stalled queue waits for room, not for the log, so it stays.

Once the log answers again, each folded row shows as its own row again.

A source that starts failing, or recovers, moves the state's revision, so a client that waits on
`/api/events` redraws the banner at once. The stopped banner, and the lines read from Priory home,
come from time passing or files, which no revision records, so a client sees them at its next read.

## Resume

`priory resume <task>` makes a blocked task `ready`. It queues `A person resumed this task after:
<reason>. Check the worktree, then continue.` ahead of its other prompts, so its next run resumes
the step agent's session with it. When its latest run never reached `SessionStart`, the reason
concerns the launch, not the agent's work, so the prompt leaves it out. A task that has no run and
no queued prompt, as when its first clone failed, becomes `queued` instead, so its next run gets
the step's prompt as a new task does. A resume line that no run took yet is replaced, not repeated.

`priory cancel <task>` drops an active task with the reason `cancelled from the desk`, ends its
live run as `cancelled` and kills its tmux session. With `--expected REVISION`, a cancel on a stale
read is refused, as [runs.md](runs.md#queue) says. Both go to the daemon over its socket, and are
refused for a task in any other state. An answer to an ask of a done, failed or dropped task is
refused too. The daemon stores each refused answer with why, and every revision of each ask:
`priory asks --json` lists them as `refused` and `revisions`.

## Say

`priory say TASK TEXT` sends TEXT to the agent of a task at a model step. It goes to the daemon over
its socket and queues `A person says: TEXT` through the outbox, ahead of the task's other prompts.
The fixed words come first so that a TEXT starting with `/` never runs as a slash command. What
happens next depends on the task:

- A running task's agent gets TEXT once its run is idle. A local Claude Code run gets it sooner, on
  its next tool call, and then not again after the turn
  ([A person's say during a turn](routing.md#a-persons-say-during-a-turn)). When the agent ends that turn with an ask
  or a wait, its run stays live for TEXT instead of going to sleep, and the ask or wait stays open.
  When it ends that turn with a result whose next step no agent runs, such as `done`, a local run
  stays live for TEXT too, and the next `Stop` moves the task by that result. In that turn the
  tools that end a step are refused, since a result is final. A cloud run takes no other turn, so
  TEXT waits for the task's next agent run. A result whose next step is a model step carries TEXT
  into that step's first prompt.
- An asleep task becomes `ready`, and its next run resumes the agent's session with TEXT first. Its
  open asks and waits stay open. A task asleep on a gate's ask about its held result gets TEXT once
  the ask is answered; when the answer ends the task, TEXT stays queued for the next generation, and
  the daemon records [`factory.say.kept`](../trace-schema.md#factorysaykept).
- A `ready` or `blocked` task's next run gets TEXT.
- A task that has neither a run nor a queued prompt, such as a `queued` or `held` one that never
  started, keeps TEXT. Its first run gets each kept TEXT once, in the order said, after the step's
  prompt. Keeping TEXT neither starts nor releases the task. The reply names the kept prompt:
  `task <id> has not started: its first run reads it (prompt <n>; priory unsay <id> <n> takes it
  back)`. `priory task ID --json` lists it in `prompts` with the state `held`, and the task page
  shows it as `held for the next run`. It lives in the state file, so it survives a restart, a
  requeue and a start that failed before its run was recorded. A start that failed after that
  leaves it in the run's queued first prompt, which the task's next run types.
- A task that waits on a step's ask, at a human step or a plan's approval, runs no agent. TEXT is
  added to that ask as its next revision, `While this waited: A person says: TEXT`, so the person
  who answers reads it, and queued for the task's next agent run. An answer that moves the task to
  a model step wakes it there at once, so that run reads TEXT.
- A task in a [debate](debates.md) holds TEXT for the step after the debate, so no debater reads it.
- A `done` task whose pull request is open reopens as its next generation, with TEXT as the first
  prompt, as [feedback reopens a done task](routing.md#feedback-reopens-a-done-task). It reopens on
  the pull request the GitHub extension names, else on the first open one of its stack, the one it
  opened or waited on last, then those it subscribes to or waits on. It is refused when it has no
  open pull request, the one named is not its own or not open, another active task holds its key
  or a resource it owns, or no agent runs the step it would reopen at (set the workflow's
  `reopen` key). A pick or comment on a done task's report reopens nothing.
- A `done` task whose pull request no event named yet keeps TEXT, as when its agent opened the pull
  request a moment before its result and the intake has not polled since. The daemon keeps TEXT
  when the task owns no pull request, no pull request was named, and the task's newest result is
  under 10 minutes old and named a `commit` or came from a step that may push. The reply says
  `task <id> is done and no event named its pull request yet: the say is kept until <time>, and
  sent once one does`. Once an event makes the pull request the task's, TEXT reopens the task as
  above, or reaches it as any say does when red CI reopened it first. TEXT lives in the state
  file, so it survives a restart. When the wait ends with no pull request, when the pull request
  merged or closed meanwhile, or when the reopen is refused, the daemon drops TEXT and posts a note
  to the person, `Your say to task <id> was not sent: <reason>. You said: TEXT`, which sends one
  notification. A done task with an older result, or one that named no commit at a step that
  cannot push, is refused at once.

`say` refuses a `failed` or `dropped` task, whether or not it ever ran, and a task at a human or
code step with no open ask. Otherwise it replies with what happens, such as `task <id> will hear it`.

`priory unsay TASK PROMPT` takes back a person's say that the task keeps for its next run, before
that run reads it, and a say to a running task until a tool call showed it. `POST /api/tasks/{id}/unsay` with `{"prompt": <n>}` is its twin. It refuses a
prompt the run already read, one an agent's `message` sent, and another runner's task. A kept say
moves with its task to another runner, and `priory unsay KEY RUNNER:PROMPT` takes it back there, as
[runners.md](runners.md#a-say-moves-with-its-task) says. The endpoint has no such form yet.

A TEXT the daemon accepted is never dropped, except a done task's kept TEXT that its note
reports. When a task ends before its run read TEXT, TEXT stays
queued, and a reopen or a revive starts the next generation with TEXT in its first prompt. A task
that ends with TEXT unread names it in its reason, such as `done with a say no run read: TEXT`, the
only place it shows when its pull request merged ([runs.md](runs.md#a-persons-words-before-a-result)).

## Pause

`priory pause [REASON]` stops admissions: no `queued` task starts a run or its first code step
until `priory unpause`. With `--until TIME` or `--for DURATION`, the pause also ends by itself at
that time. Live runs keep working, and an answer, a wait's event, `say` and `resume`
still wake their tasks, whose new runs start as usual.

A pause also holds a task that a released hold, a revive or a reopen made `ready` again, until its
next run starts, with the reason `waits: priory is paused: <reason>`, or
`waits: priory is paused until <end>: <reason>` for a pause with an end. A hold or a revive that leaves
the task `asleep` holds nothing: the answer or event that wakes it later starts its run as usual. A
lead's or an investigator's task still starts: it answers a task that already ran (see
[runs.md](runs.md#work-already-running)).

While the pause holds, the desk folds the `queue` rows of the tasks it holds under its line: it
matches each task's stored reason, `waits: priory is paused`, and lists no row for it. `priory desk`
adds their count to the line, such as
``paused since <since>: budget; 2 queued tasks wait for it; see them with `priory queue` ``.
`priory desk --json` and `/api/desk` carry them as `pause.folded`. Once the pause ends, each task
still queued shows as its own row again. The pause folds no task whose reason names something else:
a task that waits on `max_running` keeps its row, and one that waits on a spend cap folds under
that cap's line (see [spend.md](spend.md#new-runs-wait)).

The pause lives in the state file, so it survives a daemon restart, and `pause` and `unpause` work
while the daemon is stopped. A second `pause` keeps the first one's start and takes the new reason
and the new end, or no end when it gives none.

Every reader compares the pause's end with the current time. Once the end has passed, the pause holds
nothing, so queued tasks start on the next admission with no `unpause`. The daemon then deletes the
row and logs `priory: the pause ended at <end>`. The desk's banner reads
`paused since <since> until <end>: <reason>` while such a pause holds.

## Revive

`priory revive <task> [--step <step>]` restarts a failed or dropped task as its next generation. It
goes to the daemon over its socket and, in one transaction:

1. Withdraws every open wait of the task with the reason `revived`, and marks its queued prompts
   `withdrawn`. Its asks closed when it ended.
2. Raises the task's generation by one.
3. Enters the step it ended on, or `<step>`, as a move into it would (see Moving on in
   [tools.md](tools.md)): a model step makes the task `ready` with its prompt queued, a human step
   asks again, and a code step makes it `ready`. A step's new ask shows each say the task kept
   for its next run as `While this waited: A person says: TEXT`, five at most and the rest
   counted, and no lead answers it.
4. At a model step, queues ahead of that prompt: `A person revived this task as generation <n>
   after it was <state>: <reason>. The asks and waits of its earlier generation are withdrawn. Check
   the worktree, then continue.`

It refuses a task in any other state, a step the task's workflow lacks, and a task whose key or
owned resource, such as a pull request, another active task holds, naming that task: the revived
task would take that resource's events from the other task.

The task keeps its id, key, branch, worktree and sessions. Its next run resumes the step's agent
session, so the agent keeps what it learned, and the revive prompt tells it that the asks and waits
it remembers are gone. A new session would lose that context, and the worktree already holds the
earlier generation's work. To start the next run in a new session, on an account with room, use
`priory fresh` ([sessions.md](sessions.md#starting-a-new-session-by-hand)). When the sweep removed the worktree, the next run, or a code step's
action, adds it back from the branch.

A withdrawn ask or wait counts as closed. An answer to it is refused, and an event for it fires
nothing: the task keeps the event, like any event that matches no wait. [Why an ask or wait was
withdrawn](waits.md#why-an-ask-or-wait-was-withdrawn) lists every reason.

## Snooze

`priory snooze KIND ID --for DURATION`, or `--until TIME`, hides an `ask` of a task, or a `blocked`,
`failed` or `prompt` item, from `priory desk` and `priory asks` until that time. `--clear` brings it
back at once. The daemon refuses a time that is not in the future, an item the desk does not list,
and a `--clear` for an item that is not snoozed. A second snooze replaces the first. Snoozing
changes only what a person sees: the task, its runs, asks and waits stay as they are.

`priory desk --json` lists the snoozed `blocked`, `failed` and `prompt` items in its `snoozed` array,
with their `snoozed_until`, so a view can show them and bring them back. A snoozed ask is in
`priory asks --all` instead.

The item comes back by itself at its time, or early when something meaningful changes:

| Item | Comes back early when | Reason |
| ---- | --------------------- | ------ |
| `ask` | the ask gets a new revision, as when its approval is asked again | `new revision` |
| `ask` | the task changes state while the ask stays open, as when a schedule wakes it | `task state changed` |
| `blocked`, `failed`, `prompt` | the task becomes blocked or failed | `new failure` |
| `blocked`, `failed`, `prompt` | the task changes to any other state | `task state changed` |

For a `blocked`, `failed` or `prompt` item, the latest change gives the reason. For an ask, a new
revision always does. A task's `blocked` and `failed` items share one snooze, so a blocked task that
fails keeps it.

At its next tick after a snooze ends, the daemon marks it ended. The mark raises the state's
revision, so a view waiting on it reads the item back (see
[serve.md](serve.md#waiting-for-a-change)). The trace records each snooze as
`factory.task.snoozed`, each `--clear` as `factory.task.unsnoozed`, and each end by time or by a
change as `factory.task.snooze_ended`. The desk's rows carry the snooze's fields
([serve.md](../reference/serve.md#snooze)).

## Acknowledge

`priory ack KIND ID` records that a person saw an alarm or a warning, without resolving it. `ID` is
the id the desk lists, a number or a name such as an outside ask's. `--person NAME` names who saw
it, `me` by default, the same person `priory seen` takes. `POST /api/ack` does the same
([serve-writes.md](../reference/serve-writes.md#writes)).

The item stays on the desk and keeps its priority, and an acknowledged `stall` row stays a `warning`
after 5 minutes and sends no push. The item sorts after the unacknowledged items of that
priority, so an item no one has seen comes first (see [The next thing](#the-next-thing)). Its rows
in `priory desk --json` and `/api/desk` carry `acknowledged_by` and `acknowledged_at`, and
`priory desk` prints the person in its `acknowledged_by` column.

Each acknowledgement holds one item at a time. The daemon refuses an item the desk does not list,
and a caution or an info item, which needs none. It also refuses another runner's ask, with an id
such as `server:7`: remote asks cannot be acknowledged yet. A second acknowledgement of the same
item changes nothing and says who acknowledged it first. The trace records each acknowledgement as
`factory.desk.acknowledged` ([trace-schema.md](../trace-schema.md#factorydeskacknowledged)).

An item that ends and comes back is unacknowledged again. The acknowledgement keeps the time the
item started waiting, its `since`, for an ask also its revision, and for a blocked or failed task
also how many times its state changed. It holds only while the desk lists the item with those same
values. So:

- a task that is revived and fails again has changed state twice more, even inside one second;
- an ask asked again, or given back by a lead, has a new revision;
- a blocked task that fails is a new `failed` item;
- a `pattern` with a new match, and a new failed `delivery`, have a new `since`.

The web view sends Seen with `hold_ms` and `call`, so the press can be undone. The daemon stores
it in `pending_acts` and applies it at its deadline, also after a restart, unless
`DELETE /api/ack/{call}` withdraws it first. Until then the item's `pending_seen` holds its `call`,
`person`, `due` and `left_ms`, so every device shows the undo. A Seen that the item can no longer
take at its deadline, such as one whose item left the desk, is refused and posts a report line
([serve-writes.md](../reference/serve-writes.md#held-seen-and-hand-over)). A held Seen keeps the item's `mark`, so an
alarm that came back as a new one before the deadline is refused too: the person never saw it.

## Returned from a fold

A cause folds the items it explains: a pause, a spend or usage cap, the log's cut and a failing
intake source (see [Intake banner](#intake-banner)). Each daemon pass records what each cause
folds. When a cause clears, each item it folded that is still waiting comes back with
`returned`, `{"cause", "at"}`, and the desk's `returned` lists each cause with its `line`, its `at`
and its `items`. An item that left the fold while its cause still held, such as a task that
started, did not come back and has no `returned`.

A return shows for 24 hours, until someone acknowledges its item, or until the item leaves the
desk. A cause id is `pause`, `log`, `cap:<cap>` or `intake:<report>`.

## Quiet

`priory quiet --for DURATION` stops every notification and [repeat](serve.md#repeats) for
`DURATION`, such as `1h`, at most 7 days. It acknowledges nothing and hides nothing: the desk
still lists and ranks each item. `priory desk` prints `notifications are quiet until TIME`, and
`priory desk --json` and `/api/desk` carry `quiet_until`. A second quiet replaces the end, and
`priory quiet --off` ends it now. Only a person runs `priory quiet`: an agent's run cannot silence
the desk.

When the quiet ends, each alarm still unacknowledged notifies again once, so an alarm raised in the
night is not lost.

## Visits and changed marks

`priory seen` records a person's visit to the desk, now or at `--at TIME`, for `--person NAME`, `me`
by default. A name is free text: Priory has no accounts. Each person keeps one visit, the latest:
a `seen` with an earlier or equal time changes nothing, so a client that slept cannot move it back.
A `seen` with a person behind it, 1 hour or more after the one before, starts a new visit, and keeps
the earlier time as the line History's Since I looked counts from (see
[serve.md](../reference/serve.md#history)). `priory seen` always has a person behind it; the web
Desk says so when it has just come into view or after a key or pointer input in the last 5 minutes.
A time later than now counts as now.
It writes the state file, so it works while the daemon is stopped.

Reading the desk records no visit, so a client calls `priory seen`, or `POST /api/seen`, once the
person has looked. Each sends the time its last desk read began, so a change that arrived during
that read still marks its task next time. The web Desk sends it while Up next is on screen in a
visible page: when it comes on screen, when the page turns visible, and after each desk read.

### Changed marks

`priory tasks --json`, `priory asks --json`, `/api/tasks` and `/api/asks` read the visit of `me`
too. Each task, and each ask by its task, carries `changed`: the time of the task's newest change
from the visit's second on, or null. A change is a new task, a new step, a new state, an event
routed to the task, or a new ask. An `ignored` event does not count, nor does a wake, a run or a
preemption that only moves the task among `asleep`, `ready` and `running`, so a timer's wake stays
quiet. Without a visit, every `changed` is null.

`priory seen --task ID`, or `POST /api/seen` with `task`, records the person's visit to one task.
That task's `changed` then counts from the later of the two visits, so opening a task clears its
mark until its next change, on every device of that person. Another runner's task or ask always has
a null `changed`.
