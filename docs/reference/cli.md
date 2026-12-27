# `priory` commands

Every command of the `priory` binary, as `priory` with no arguments prints them, with what each
does and the page that describes it.

- `DIR` is the factory folder. Every command that takes `DIR` reads, in this order: `DIR`, then the
  folder `PRIORY_FACTORY` names when it is set and not empty, then the current folder. `screen`,
  `queue`, `memories` and `check --repo` skip the current folder and load no factory without the
  first two: `screen` then hides only the default secrets, and `queue` lists no schedule firing.
  `pools`, `pools off` and `pools on` skip the current folder too, and without the first two they
  fail with `name the factory folder, or set PRIORY_FACTORY`.
- When `priory` cannot read a command's arguments, it prints this usage and exits 2. A value it
  cannot parse, such as a time, prints its own error and exits 1.
- `--help` or `-h` after a command, before any `--`, prints that command's help, as
  `priory help COMMAND` does, and exits 0. So a free-text argument that is exactly `-h` prints help.
- An unknown command prints `unknown command`, the closest command when it is at most two edits
  away, and a line that points to `priory help`, then exits 2.
- Most commands read `PRIORY_DB`, the daemon's state file (see
  [the daemon](../daemon/overview.md#state)). A command that acts on a task, such as `priory resume 1`,
  sends the daemon a line on its socket instead.
- The tab-separated listings, `task`, `inbox --unrouted`, `report show` and `report list` write out
  each control character of the text they print, so stored text
  cannot recolor or retitle the terminal: a newline as `\n`, a tab as `\t`, and every other C0 or
  C1 control, DEL and bidirectional control as its code point, such as `\u{1b}` for ESC.
  `--json` prints the text unchanged.
- `--expected N` refuses the change once a revision differs from `N`. It is the state's revision
  for the task commands, the ask's revision for `answer` and `dismiss`, where `--revision N` is the
  same flag, the plan's revision for `batch edit`, and the report's revision for `report pick` and
  `report comment`.

## The factory

- `priory --version`: prints the version. `-V` is the same.
- `priory help [COMMAND]`: prints the commands grouped by job, one line each. With `COMMAND`, prints
  its usage lines, what it does and its flags, and ignores any words after it, so
  `priory help report put` prints `report`'s page. It exits 0, on stdout.
- `priory check [DIR] [--kit KIT] [--verbose] [--explain [--json]]`: checks the factory's files and prints each
  problem with its file and line. `--kit KIT` also loads the kit checked out in the folder `KIT`, a path
  from the current folder, as `[kit]` places its files, and fails when `KIT` is not a folder: a skill name neither holds is then an error, the kit's files count
  toward a Codex agent's limit, and each factory skill or memory that hides the kit's prints a
  warning. It needs `[kit]`. See [skills.md](../daemon/skills.md#checking-against-a-kit). A warning with a code prints as `warning[CODE]:`, and prints
  nothing once the file it is about acknowledges it. `--verbose` also prints each acknowledged
  warning with its reason, and each acknowledgement whose warning no longer fires, as stale. It
  refuses `--tokens`. See [keep-busy.md](keep-busy.md#zone-keys). `--explain` lists each irreversible step with what approves it, and the
  outcomes the daemon verifies. See [workflows.md](workflows.md#irreversible-steps-and-their-gates).
  A factory with a debate step gets a last table, each debate's worst case. See
  [workflows.md](workflows.md#debate-steps). A factory with `[sandboxes]` gets a table of each
  workflow with its sandbox, its kind and its `read`, `write` and `env`, or `-` for none. On a
  machine without `bwrap`, it refuses each workflow that turns a sandbox on. See
  [sandboxes.md](../daemon/sandboxes.md). A factory with `[secrets]` gets a table of each agent
  with its secrets and the variables it gets, or `the person's own credentials` for an agent with
  no `secrets`, and `credentials` in the JSON. See [secrets.md](../daemon/secrets.md).
- `priory check [DIR] --repo PATH [--json]`: scores what an unattended agent needs from the
  repository at `PATH`, and prints each criterion missing with its fix. It only reads. `DIR` adds the
  factory's `gate`. See [readiness.md](readiness.md).
- `priory check [DIR] --tokens`: asks GitHub, with each declared secret, what it may do in each
  repository it serves, and prints one line per pair: its verdict, scopes and expiry, never its
  value. It reads each value from the variable the secret's `env` names. It exits 1 when a value is
  unset or GitHub gives no answer within 15 seconds. Only a person runs it. See
  [secrets.md](../daemon/secrets.md#what-a-token-may-do).
- `priory draw [DIR] WORKFLOW`: prints a workflow as a Mermaid flowchart.
- `priory flows [DIR] --json [--kit KIT]`: prints every workflow as the Flows panels draw it, with
  the skills each step's runs get. `--kit KIT` adds the skills of the kit checked out in the folder
  `KIT`, a path from the current folder, and fails when it is not a folder. See
  [serve.md](serve.md#flows).
- `priory views [DIR] --json`: prints the resolved views. See [views.md](views.md).
- `priory links [DIR] [--json]`: prints the factory's link rules. See [factory.md](factory.md#links).
- `priory abbots [DIR] [--json]`: prints each abbot with what needs you, what it closed in the last
  7 days and its automations. See [abbots.md](abbots.md) and [serve.md](serve.md#abbots).
- `priory abbot [DIR] say ID TEXT`: publishes TEXT as a person's message to the abbot ID. A wake of
  its messages that is active hears it; else it starts a wake through the abbot's triage. See
  [abbots.md](abbots.md#messages).
- `priory abbot [DIR] retire ID` and `priory abbot [DIR] resume ID`: turn off every trigger of the
  abbot but its messages, its schedules included, or turn them back on. Every runner applies it as
  it reads the log. See [abbots.md](abbots.md#retiring).
- `priory schedules [DIR] [--json]`: prints each schedule trigger with its next and last firing. See
  [schedule.md](../intake/schedule.md#next-firing).
- `priory cloud setup-script [DIR] [--agent NAME]`: prints a bash script for a Claude cloud
  environment's setup script. It writes the factory's instructions and skills, the kit's first,
  under `~/.claude`, then runs each `[repos]` `cloud_setup` script. With `[cloud] gateway = true`,
  it also merges the gateway's `priory` server into `~/.claude.json` and `mcp__priory` into
  `permissions.allow` of `~/.claude/settings.json`, with `python3`. `--agent` keeps the skills that
  agent gets. It refuses a script over 64 KB. See [cloud.md](../daemon/cloud.md#instructions-and-skills).
- `priory log intake-role ROLE`: prints the SQL that creates the intake's Postgres role, `ROLE`,
  on a Postgres log. Pipe it into `psql` as the tables' owner, connected to the log's database
  with its `search_path` on the log's schema. Running it again brings a role an older version made
  to the current rights, and otherwise changes nothing. Run it again after an upgrade that adds a
  type the intake publishes, such as `factory.intake.polled`: until then, the log refuses that type
  and the intake prints the error and keeps polling. It sets no
  password: set one with `ALTER ROLE ROLE PASSWORD`. The role holds at most 3 connections.
  `ROLE` is lowercase letters, digits and
  underscores, at most 49 bytes, so the policy names stay under Postgres's 63. See [factory.md](factory.md#the-intakes-role).
- `priory log gateway-role ROLE`: prints the SQL that creates the diocese gateway's Postgres role,
  `ROLE`, as `priory log intake-role` does. The role reads every message, publishes only
  `priory.run.called`, moves only the `priory.gateway` cursor, never sets a message's `seq`, and
  holds at most 10 connections: one per write worker, its read of the log, and one spare. Set `PRIORY_LOG_RESTRICTED=1`
  for the gateway that connects as it. See
  [the diocese](../design/diocese.md#database-roles).
- `priory log copy [DIR] --from herdr-bus PATH [--dry-run]`: copies the herdr-bus file at `PATH`
  into the Postgres log the factory's `[log]` names, from its `url_env`, in one transaction. Each
  message keeps its seq, id, body and published time, and each consumer keeps its cursor, so the
  intake fires no schedule slot again and polls no baseline again. Later publishes get seqs past the
  last copied one. It refuses a Postgres log that holds any message or cursor, and a failed copy
  writes nothing. It prints the messages per output and the cursor per consumer. It refuses a cursor
  past the last copied message, which a reader that acked during the copy leaves. It skips taps, the
  bus's id, its outputs' descriptions and its requests' replies, which Postgres has no place for.
  `--dry-run` prints the same counts and writes no message or cursor. Stop the intake and every
  daemon on the factory first.
- `priory log compact-role ROLE`: prints the SQL that creates the Postgres role that runs
  `priory log compact`, as `priory log intake-role` does. The role reads every message and cursor,
  deletes only `priory.journal.appended`, `priory.journal.put` and `priory.journal.pruned`
  messages, and publishes nothing. Set `PRIORY_LOG_RESTRICTED=1` for the compaction that connects
  as it. The intake's and the gateway's roles cannot delete.
- `priory log compact [DIR] [--dry-run]`: deletes the journal messages that every reader's cursor
  has passed and that no runner's journal keeps: entries that applied and that their trigger's
  `keep` dropped since, and every put of a document but its latest. It deletes no other message:
  never a refused write, a prune, or a trigger's last message that carried a keep. It replays the
  log through the daemon's routing with and without them, and deletes only those whose removal
  leaves the same journal tables, carried keeps and journal clock, so a runner that reads the log
  from the start folds the same journals. It refuses to run while a runner of the factory has no
  cursor on the log yet, and deletes nothing of a trigger whose task's Linear issue moved team. It
  deletes the longest run of candidates, in log order, that passes the check, so one early
  message whose removal would move the journal clock keeps every later candidate too. It prints the
  messages and bytes per trigger and type, and how many it kept because removing them would change
  the journal clock: a large `kept` count in a `--dry-run` shows that case. Each backend deletes in one
  transaction. `--dry-run` prints the same and deletes nothing. When one reader's cursor alone is the lowest and
  holds back messages it would delete, it names that reader and how many messages. A run's shell
  cannot run it. See
  [journals.md](../journals.md#compact-the-log).
- `priory log retire [DIR] CONSUMER [--output NAME]`: removes `CONSUMER`'s cursor on the log, so
  `priory log compact` no longer waits for a reader that will never return. `--output` names the
  output, `factory.intake` by default. It refuses a consumer the factory still configures (each
  runner's `priory.RUNNER`, or `priory` in a factory of one runner), `priory.intake` and
  `priory.gateway`, the consumer of a daemon running with this `PRIORY_HOME` (`priory.view.HOST` for
  `priory daemon --view-only`), a consumer with no cursor there, and a herdr-bus tap. A daemon with
  another `PRIORY_HOME` is not seen. While it runs, a daemon that starts with this `PRIORY_HOME`
  waits for it. It prints the cursor it removed and the lowest cursor left. A reader that comes back
  reads the log from its start, as a new runner does. On Postgres it needs the log's owner role: the
  compaction role cannot delete a cursor. A run's shell cannot run it. See
  [journals.md](../journals.md#retire-a-reader-that-holds-compaction-back).
- `priory gateway grant [DIR] --for DURATION`: makes a run grant that lasts `DURATION`, such as
  `30m`, from when the log takes it. It publishes `priory.run.granted` with the token's SHA-256, and
  prints `{ "grant", "token" }`. The token is printed once and reaches nothing else.
- `priory gateway revoke [DIR] GRANT`: publishes `priory.run.revoked`. The gateway refuses the
  grant from its next read of the log, within a second.

## The processes

- `priory gateway [DIR] [--listen ADDR]`: serves the diocese's MCP endpoint at `POST /mcp`, on
  `127.0.0.1:7429` unless `--listen` names another loopback address. It needs the cloud key in
  `PRIORY_CLOUD_KEY`. See [The gateway process](../daemon/cloud.md#the-gateway-process) and
  [Tools of the gateway](tools.md#tools-of-the-gateway).

- `priory intake [DIR] [--once]`: polls the sources and publishes events. `--once` polls once and
  exits. On a machine that is not [`[intake] host`](factory.md#intake), it refuses to start with
  `the factory runs the intake on <host> ([intake] host), and this machine is <name>: stop this
  machine's intake, such as its priory-intake unit`. See [the intake](../intake/README.md).
- `priory intake pre [DIR] TRIGGER < EVENT.json`: runs the trigger's `pre` script on one source
  event, read on stdin as the log holds it, and prints `{ "outcome", "failed", "message" }`:
  `published`, `asked` or `dropped`, how the script failed or null, and the message the intake would
  publish. It publishes nothing and posts no report. It fails for a trigger without `[pre]`, and
  for the `cli` trigger, whose requests' flags are not in their source events. See
  [pre.md](../intake/pre.md).
- `priory daemon [DIR] [--once]`: routes events to tasks and runs agents. `--once` routes what is
  pending, grades the tasks a `held` scorer is due to grade, posts the
  [attention notices](../daemon/trace.md#attention-notices) that are due, starts no run and exits. On a state of an
  older schema it takes the daemon's lock and migrates it, so it is refused while a daemon runs.
  Otherwise it runs beside a running daemon. Beside a running daemon of the same state file
  (`PRIORY_DB`), `--once` never writes that daemon's factory settings: its bands, lane weights,
  `[patterns] least`, the steps it records from each workflow, its embedder, its `runner` and
  `view_only` rows, and its runbook replay. It also publishes no pending section and reroutes no
  request. With a factory folder other than the running daemon's, it refuses before any write and
  names both folders and `PRIORY_DB`. See
  [the daemon](../daemon/overview.md) and [home.md](../daemon/home.md#socket-spool-and-lock).
- `priory daemon --view-only [--diocese] [DIR]`: on a machine with no runner file, mirrors every
  runner's asks and tasks, serves them and runs nothing. See
  [runners.md](../daemon/runners.md#a-machine-that-only-views). `--diocese` also publishes
  `priory.diocese.alive` once a minute, so no lease runs across a log outage. See
  [runners.md](../daemon/runners.md#a-log-outage-with-a-diocese).
- `priory serve [DIR] [--listen ADDR]`: runs the HTTP server on its own, without a daemon. It
  refuses a factory with no `[serve]` table. See
  [serve.md](../daemon/serve.md#where-it-runs).

Each of these processes, without `--once`, sends its own metrics when `[telemetry] metrics` names
a group. `PRIORY_METRICS` replaces that list for one process, such as `process,log,runs,intake,work` or `none`. See
[metrics.md](../daemon/metrics.md), and [the metrics reference](metrics.md) for every metric.

## Asking for work

- `priory add [DIR] [--workflow <name>] [--band <band>] [--lane <lane>] [--repo <owner/name>] [--intervention plan|hands-off] [--auto-answer high|medium] [--relates KIND:TASK]... [--label KEY=VALUE]... [--alongside] <text>`:
  asks for a task from one line of text and prints its key. When its text links an issue that an
  active task of another workflow holds, on any runner, it adds nothing and exits non-zero with a
  line that names that task, its workflow, step and runner; `--alongside` adds it anyway. It
  checks the text as given, before the `pre` script; the daemon checks what the script leaves. Runs the
  `pre` script of `triggers/cli.toml` first, if it has one. Inside a run, the daemon adds it, reads the run from
  the process tree, and runs the script on a thread of its own. Off Linux, where the daemon cannot
  read the process, it refuses an add from inside a run. In the pane of an abbot's wake, it starts the abbot's worker, labelled
  `abbot=<id>` ([abbots.md](abbots.md#wakes)). When no reply comes, it sends the add again with
  the same call id for up to 30 s, so the daemon adds it once. If it then gives up, it says how
  long it waited in all, that the add may already be stored, and to run `priory tasks` before you
  add it again. See [cli.md](../intake/cli.md).
- `priory request [DIR] --workflow <name> --key <key> [--band <band>] [--lane <lane>] [--repo <owner/name>] [--intervention plan|hands-off] [--auto-answer high|medium] [--relates KIND:TASK]... [--label KEY=VALUE]... [--issue <ID>] [--again] [--alongside] [--stack-on <task>] [--hold <reason> [CONDITION]...] <text>`:
  asks for a task with a key of your own, and every field as a flag. A request about an issue
  whose active task of the same workflow has another key joins that task, even while another
  workflow's task holds the issue. Otherwise, a request about an issue that an active task of
  another workflow holds, on any runner, publishes nothing and exits non-zero. It checks the
  request as given, before the `pre` script, and reads the state file only when it is there and
  current:

  ```text
  priory request: linear:ENG-7 is held by task 4 (cli:groom-7) of workflow groom, at step groom, on runner server, so nothing was requested; pass --alongside to start the implement task too
  ```

  `--alongside` starts the task anyway. A hold whose `--merge` names a repository that the
  state file says the intake cannot read is still requested, with a warning:

  ```text
  priory request: warning: the intake on server cannot read owner/repo since 2026-12-24T10:00:00Z: <error>; its merge cannot release the hold
  ```

  A second request with the
  key and text of an earlier one starts nothing, and `--again` sends it anew. Runs the `pre` script of
  `triggers/cli.toml` first, if it has one. See [cli.md](../intake/cli.md).
  Inside a run, on a Postgres log whose `url_env` the run lacks, the daemon checks and publishes
  the request for the run's task, on the daemon's own factory only (see
  [runs.md](../daemon/runs.md#requesting-a-task-from-a-run)). Outside a run, with that variable
  unset, it fails with `[log] backend = "postgres" reads its connection string from
  $PRIORY_LOG_URL, which is not set`.
- `priory adopt [DIR] TRIGGER [PR...]`: parks a task on each open pull request of a comment or
  review trigger's `author` that no task owns in any state and whose head branch no active
  task owns, or on the ones named as `42`, `owner/name#42` or a URL. Prints `adopted <key>` or
  `<key>: task N owns it` per pull request.
  See [adopting-pull-requests.md](../adopting-pull-requests.md).
- `priory trigger try [DIR] NAME`: polls GitHub trigger `NAME`'s repository once, as the intake
  would, and publishes a trial copy of the oldest new event the trigger matches, then a task request
  with `staged` set. It prints `requested <key>, staged`, or `no new event matched trigger NAME`.
  It moves no stream position, so the intake still publishes that event for every trigger. It
  refuses a trigger of another source, or a review request trigger. A running daemon runs the task.
  See [Staged tasks](../daemon/tools.md#staged-tasks).
- `priory batch add [DIR] ISSUE... [--repo <owner/name>] [--entries <workflow>] [--band <band>] [--lane <lane>]`:
  hands several issues to a planning task that orders them under one ask. See
  [batches.md](../daemon/batches.md).
- `priory batch show [BATCH] [--json]`: prints each batch, or one batch with its entries.
- `priory batch edit BATCH --expected REVISION (--drop ENTRY [--with-successors] | --move ENTRY (--top | --before OTHER | --after OTHER) | --moment ENTRY OTHER MOMENT)`:
  drops or moves an entry of a plan, or changes when an entry starts, before the go.
- `priory runbook show RUNBOOK [--json]`: prints a runbook, one row per step in order: its number,
  id, kind, environment, status, title and the steps it waits on. `RUNBOOK` is a batch key, such as
  `batch:2026-11-21-1`, a batch id here, or a runbook that belongs to no batch, as
  `runbook:invoice-review` or `invoice-review`. A closed standalone runbook still shows, and
  without `--json` a line on stderr says when it closed, by whom and why. On a machine
  that does not hold the batch, it lists only the operational steps. When this machine holds batches and none has that key, it also
  warns that the key matches no batch here: `priory batch show` lists the batches. `--json` prints
  the runbook as [`/api/runbooks`](serve.md#runbooks) shows it, with its notes.
- `priory runbook new [DIR] --title TEXT [--key SLUG] [--issue KEY] [--repo OWNER/NAME] [--by NAME] [LINE...]`:
  opens a runbook that belongs to no batch and prints its key, such as `runbook:invoice-review`.
  Its first steps come from each `LINE`, or, with no `LINE` and stdin not a terminal, from the lines
  on stdin, read only for a new key. It waits until stdin ends, so a script or a `while read` loop
  that runs it with no list gives it `</dev/null`. A blank line makes no step. A line that starts with a pull request makes a
  `pull_request` step, with the rest of the line as its title: `https://github.com/owner/name/pull/12`,
  `owner/name#12`, or `#12` in the repository `--repo` names. A line that starts with `$ ` makes a
  `command` step whose command and title are the rest. Any other line makes a `command` step titled
  with it. A line that names a pull request again, `#12` without `--repo`, a title over 200 bytes or
  a list of more than 500 steps is refused, and the error names the line. `DIR` is a folder with a
  `factory.toml`; any other first word is a line. The slug comes from
  `--key`, or else from the title, with `-2`, `-3` and on when it is taken here. A slug is lowercase
  letters, digits and hyphens, starts with a letter, and is at most 64 bytes. `--issue` names the
  issue it works on, such as `linear:ENG-412`. A key this machine knows that is open takes the new
  title, and one that is closed reopens with its steps; either refuses lines, since `priory runbook
  add` adds a step. Any other key opens a new runbook. It prints
  the key before the daemon folds the open, so it cannot say whether the open held: when two `new`
  pick one key before either folds, the later one is `refused` on the log, its runbook is not
  opened, and `priory runbook show KEY` shows the first one's title and issue. A run cannot use it:
  it is a person verb, as `close` is.
- `priory runbook close [DIR] RUNBOOK [--reason TEXT] [--by NAME]`: closes a runbook that belongs to
  no batch. It leaves [`/api/runbooks`](serve.md#runbooks), and every write to it but `new` is
  refused. A batch's runbook ends with its batch. A run cannot use it: it is a person verb.
- `priory runbook add [DIR] RUNBOOK --title TEXT [--kind KIND] [--env TAG] [--command TEXT] [--top | --after STEP] [--by NAME]`:
  adds an operational step, last unless `--top` or `--after` says otherwise, and prints its id,
  such as `s3f9a1c`. The id comes from the message's own id, so two adds never share one. `KIND` is `command` (the default), `apply`, `migration`, `flag`, `deploy` or
  `watch`.
- `priory runbook edit [DIR] RUNBOOK STEP [--title TEXT] [--kind KIND] [--env TAG] [--command TEXT] [--by NAME]`:
  changes the fields it names of an operational step, which keeps its place. `--env ''` or
  `--command ''` clears that field.
- `priory runbook remove [DIR] RUNBOOK STEP [--by NAME]`: removes an operational step and its gates.
- `priory runbook move [DIR] RUNBOOK STEP (--top | --before OTHER | --after OTHER) [--by NAME]`: moves
  a step of either kind. Each runner places the one move in the order it holds, so a move made at
  the same time elsewhere keeps its place too.
- `priory runbook gate [DIR] RUNBOOK STEP --after OTHER [--merge | --remove] [--by NAME]`: makes
  `STEP` wait on `OTHER`, at its start, or at its merge with `--merge`. `--remove` removes the gate.
  A gate that closes a loop is refused.
- `priory runbook done [DIR] RUNBOOK STEP [--version VERSION | --undo] [--by NAME]`: marks an
  operational step done, with the version a deploy shipped. `--undo` unmarks a step marked done by
  mistake, so it is to do again.
- `priory runbook note [DIR] RUNBOOK (TEXT | --remove NOTE) [--by NAME]`: writes a note under the
  steps and prints its id, such as `n7c20e4`, or removes one.

  Each write but `show` is checked against this machine's state, then published on the log as a
  [`priory.runbook.*` message](events.md#runbooks), and every runner applies it as it reads the log.
  `--by` names who wrote it, `$USER` by default. A stack step's id is its bottom entry's, such as
  `e1`: it can move and take gates, but its pull requests say when it is done.
- `priory post [--title TITLE] SOURCE LINE`: stores one report line on the inbox for a person to
  read. The desk row shows `TITLE`, one line of at most 80 characters, or the line's first sentence
  without one, cut at a word. Only
  Priory itself posts as `autopilot`, `cli`, `factory`, `github`, `intake`, `keep-busy`, `linear`,
  `notify`, `priory`, `schedule`, `slack`, `stall` or `upgrade`, so the command refuses those sources.
  `SOURCE` is 1 to 32 lowercase letters, digits or hyphens, and `LINE` is one line of at most 4,000
  characters: a longer one is refused. It prints the line's inbox seq. See [desk.md](../daemon/desk.md#reports).

## The desk and its asks

- `priory desk [--all] [--json]`: lists what waits on a person. See
  [desk.md](../daemon/desk.md).
- `priory seen [--person NAME] [--at TIME] [--task ID]`: records a person's visit to the desk, which
  each task's changed mark counts from, or with `--task` to one task, which clears its changed mark.
  An `--at` no later than the stored visit changes nothing, and one later than now counts as now. It
  counts as a look with a person behind it, which moves History's line. See
  [desk.md](../daemon/desk.md#visits-and-changed-marks).
- `priory asks [--all] [--band <band>[,<band>...]]... [--risk <risk>[,<risk>...]]... [--json]`:
  prints the open asks, and with `--json` the closed ones too. See
  [waits.md](../daemon/waits.md#asks-and-answers).
- `priory answer [--revision N | --expected N] [--run] [--comment FILE:LINES TEXT]... [--] [DIR] [RUNNER:]ASK OPTION-OR-TEXT`:
  answers an ask. `--run` confirms an answer that runs the ask's command. Each `--comment` stores a
  comment on lines `N` or `N-M` of a part of the plan the ask shows, such as
  `--comment .priory/plan.md:14-15 'Why a new table?'`, or of the result's summary with `summary:N`.
  The comments ride the answer, and a comment on lines the plan lacks refuses the whole answer (see
  [Comments on a plan](../daemon/asks.md#comments-on-a-plan)). An option matches with
  case and surrounding spaces ignored. Text that is no option is a written answer: a human step's
  ask and a `plan` task's approval send it back to a model step, and a score gate's ask sends each
  task it holds back to its gated step (see [waits.md](../daemon/waits.md#asks-and-answers)).
  `RUNNER:ASK` answers another runner's ask. Without a revision (`--revision N` or `--expected N`),
  it says the ask needs the one `priory asks` prints, and exits 2. While this machine holds the ask
  open, the error ends with the command to run, the current revision filled in:
  `; run: priory answer --revision 1 smoke.1 ok`. See [waits.md](../daemon/waits.md#asks-and-answers),
  [tools.md](tools.md#commands-an-answer-runs) and
  [runners.md](../daemon/runners.md#answering-another-runners-ask). It shows no plan: see
  [The plan an ask approves](../daemon/asks.md#the-plan-an-ask-approves). The daemon refuses it,
  as every person's write, from a run's process (see
  [who calls a person's tool](../daemon/tools.md#who-calls-a-persons-tool)).
- `priory overturn ASK TEXT`: says the auto answer to this machine's ask `ASK` was wrong. It
  appends `factory.ask.overturned` to the trace and sends `TEXT` to the ask's task as `priory say`
  does. The stored answer stays. It refuses an open ask, an ask anyone but `auto` answered, and an
  ask already overturned. See [waits.md](../daemon/waits.md#answered-by-auto).
- `priory dismiss [--revision N | --expected N] [DIR] [RUNNER:]ASK`: closes an ask with no answer.
  `RUNNER:ASK` needs a revision too, and exits 2 without it, as `answer` does, with the command to
  run when this machine's mirror holds the ask open. The daemon refuses it from a run's process, as
  it refuses `answer`.
- `priory handover [--revision N] ASK [--person NAME]`: hands this machine's open ask to the lead
  its task's trigger names, which answers it in the person's place. `--person NAME` names who
  handed it over, `me` by default. It refuses an ask that the `hands-off` rules keep for a person,
  naming the rule, such as a review ask or an ask that recommends `I closed #8`. See [tools.md](../daemon/tools.md#hand-an-ask-to-the-lead).
- `priory deliver ASK (--retry | --clear)`: sends a failed answer delivery again, or clears it from
  the desk. See [asks.md](../daemon/asks.md).
- `priory ask ID JSON [--link TITLE=URL]... [--plan FILE]...`: stores an ask from a session Priory
  did not start. Each `--link` adds a link after the ones `links` in `JSON` lists, split at the
  first `=`, its kind inferred. Each `--plan` attaches a Markdown file beneath the command's folder,
  at most 2, after the ones `plans` lists (see
  [Plans an asker attaches](../daemon/asks.md#plans-an-asker-attaches)). When the ask names a local
  Markdown file and attaches none, stderr says so and names the flag. It checks the links only against the secrets of the factory its own `PRIORY_FACTORY`
  names, and warns on stderr when that names no factory that loads. See
  [tools.md](tools.md#asks-from-outside-priory) and [Links](tools.md#links).
- `priory consult [DIR] [--repo OWNER/NAME] AGENT QUESTION`: asks the investigator `AGENT` one
  question, waits for its report, and prints it. It exits 0 with the report, and 1 with the line
  that says why no report came. The investigator works in an empty folder of its own. Its task
  takes `--repo`, else `triggers/cli.toml`'s `repo`, when one is set, and gets that repository's
  secrets. Any agent with `investigator = true` answers a person, and
  `[consult] deadline` and `cap` bound it. It exits 2 in a run's shell: where `PRIORY_SESSION`
  is set, under a process that sets it, or inside the agents slice, whatever its arguments. It
  reads the real `/proc`, so `PRIORY_PROC` or `PRIORY_SLICE` cannot hide a run. `--help` or `-h`
  prints its help, as `priory help consult` does, and exits 0 outside a run. A run consults with its
  `consult` tool, and the `priory-outside` guard denies the command to it. See
  [tools.md](../daemon/tools.md#a-consult-from-a-person).
- `priory snooze (ask | blocked | failed | prompt) ID (--for DURATION | --until TIME | --clear)`:
  hides a desk item until then, or brings it back. An ask's `ID` is the id `priory asks` lists, a
  number or an outside ask's name. See [desk.md](../daemon/desk.md#snooze).
- `priory ack KIND ID [--person NAME]`: records that `NAME`, `me` by default, saw a desk alarm or
  warning, without resolving it. `ID` is the id the desk lists. It refuses an item the desk does
  not list, a caution or an info item, and another runner's ask. See [desk.md](../daemon/desk.md#acknowledge).
- `priory quiet --for DURATION`: sends no notification and no repeat for `DURATION`, such as `1h`,
  at most 7 days, and acknowledges nothing. A second quiet replaces the end. `priory quiet --off`
  ends it now. Only a person runs it: it refuses inside a run. It refuses any other argument. See
  [desk.md](../daemon/desk.md#quiet).
- `priory todo add TEXT [--band B] [--due TIME]`, `priory todo done ID`, `priory todo list [--json]`:
  adds a to-do of your own to the desk, marks it done, or lists them. See
  [desk.md](../daemon/desk.md#to-dos).
- `priory memories [DIR] [--all] [--json]`: lists the memories agents saved that wait for a person.
  See [skills.md](../daemon/skills.md#memories-agents-write).
- `priory memories (accept | drop) [DIR] CANDIDATE`: accepts or drops one. `drop` of an accepted one retires it.
- `priory wait --since REV [--timeout D]`: prints the state's revision once it differs from `REV`,
  or the same revision after the timeout, 25 seconds by default. See [serve.md](../daemon/serve.md#waiting-for-a-change).

## Tasks

- `priory tasks [--all] [--lane <lane>] [--grade red|yellow|green] [--label KEY=VALUE]... [--json]`:
  lists tasks in start order. A task parked by `priory adopt` shows only with `--all`.
- `priory tasks --graph [TASK] [--mermaid]`: draws how tasks relate, as a tree or a Mermaid
  flowchart. See [relations.md](../daemon/relations.md).
- `priory task TASK [--json]`: `TASK` is a task's number, its key, or `RUNNER:KEY`.
  `RUNNER:KEY` reads as its key's current owner once another runner claimed it. A task
  another runner owns prints what the log knows of it: its owner and `last_seen`, workflow, step,
  state, hold and hold reason, and the runner to run `priory task KEY` on for its events and runs.
  With `--json`, it prints the task as `/api/tasks/<runner>:<key>` serves it. A task of this
  machine prints one task with the events routed to it, after a line for each
  time the daemon stopped its [kept process](../daemon/sessions.md#when-a-kept-process-stops) and
  why. `--json` adds its
  brief, plan, pull request, runs, asks, consults and debates, with each debate's positions as
  they arrive. See [routing.md](../daemon/routing.md#the-tasks-inbox) and
  [serve.md](serve.md#task-in-detail).
- `priory queue [DIR] [--json]`: prints the waiting tasks in start order, then the held ones. See
  [runs.md](../daemon/runs.md#queue).
- `priory pools [DIR] [--json]`: prints each pool's items in pick order, with each item's zone
  and why the picker passes over it, then `green: picked as green whoever set its label` when
  `[zones.green]` has `trust = "any"`, then the item it takes next. `--json` adds `picked_as`, the
  zone a green item is picked in once the picker read who set it, `green`, the `[zones.green]`
  `trust` or null, and per pool `off` and `down`,
  the reason the picker skips it while the intake fails to poll its source for longer than
  `[intake] alarm_after`, or null. See
  [runs.md](../daemon/runs.md#keep-busy).
- `priory pools skip KEY [--until TIME]`: keeps the item of `KEY` out of the local runner's walk,
  for good or until `TIME`, an RFC 3339 time. A second skip replaces the time. See
  [runs.md](../daemon/runs.md#keep-busy).
- `priory pools unskip KEY`: lets the local runner's picker take the item of `KEY` again after a
  person skipped it or dropped its task. See [runs.md](../daemon/runs.md#keep-busy).
- `priory pools off NAME [DIR]` and `priory pools on NAME [DIR]`: stop and restart the picker's
  walk of pool `NAME` on the local runner. The pool keeps filling while it is off. Both fail for a
  name `keep-busy.toml` lacks, and for a pool another runner picks: run them on that runner. On a
  shared pool they act on the local runner only, and the other runners keep picking it. See
  [runs.md](../daemon/runs.md#keep-busy).
- `priory runners [DIR] [--json]`: prints one row per runner file: when this machine last read its
  alive message, the features its build names, its room and what it cannot start. The room comes
  from its newest want, with the want's age. Ages count from log time, the newest alive message this
  machine read, while its daemon runs and reaches the log, and from now while the daemon is stopped
  or cut off from the log. A runner whose want is 3 minutes old or older shows `no room: its want
  is 4m old`, and one with no want `no room: no want`.
  On a view-only machine and in a factory of one runner, every room shows as `unknown`, since that
  machine keeps no wants. `--json` gives `unknown`, its reason or null, and each runner `alive`,
  `alive_age_seconds`, `features`, `room`, true only for a live want and null when unknown, and
  `want` with `age_seconds`, `live`, `room`, `full` and `clones`, or null. See
  [runners.md](../daemon/runners.md#room-on-the-log).
- `priory move TASK [--band <band>] [--top | --before TASK | --after TASK] [--expected REVISION]`:
  moves a task to another band or place in the queue.
- `priory hold TASK --reason TEXT [--until TIME] [--after TASK-OR-ISSUE]... [--after-merge TASK]... [--merge PR]... [--if-closed release|drop|ask] [--blockers] [--deployed REF --environment ENV [--then DELAY] [--give-up-days N]] [--now] [--expected REVISION]`:
  holds a task back until a time, another task's end, the merge of another task's pull requests,
  a merge, its last open blocker or a deploy. `--deployed` takes `owner/name@<sha>` or
  `owner/name#<number>`, and `--then` takes `30m`, `24h`, `2d` or `full_utc_day`. A running task
  is held at the end of its turn, or at once with `--now`. See [runs.md](../daemon/runs.md#holds)
  and [Waiting for a deploy](../daemon/runs.md#waiting-for-a-deploy).
- `priory release TASK [--expected REVISION]`: lets a held task go, or keeps a running task from
  being held after its turn. While priory is paused, a released task waits for the pause to end,
  at `priory unpause` or at its `--until` or `--for` end.
- `priory move --lane LANE [--band <band>] [--top] [--expected REVISION]`,
  `priory hold --lane LANE --reason TEXT [--until TIME] [--expected REVISION]` and
  `priory release --lane LANE [--expected REVISION]`: move or hold every `queued` or `ready` task of
  a lane, or release every task that `hold --lane` held, in one change. A task held another way
  stays held. A running task is left as it is. See
  [runs.md](../daemon/runs.md#a-lanes-tasks-at-once).
- `priory resume TASK`: resumes a blocked task. See [desk.md](../daemon/desk.md#resume).
- `priory say [--generation N] TASK TEXT`: sends a task's agent a message, and wakes it if it sleeps. It
  reopens a done task whose pull request is open, and refuses any other ended task. A task done in
  the last 10 minutes whose pull request no event named yet keeps TEXT until one does. A TEXT it
  accepts reaches the current run, or the first prompt of the task's next generation. A task that
  has not started keeps it for its first run. See [desk.md](../daemon/desk.md#say).
- `priory unsay TASK PROMPT`: takes back the say PROMPT that the task keeps for its next run, before
  that run reads it. See [desk.md](../daemon/desk.md#say).
- `priory unsay [DIR] (KEY | RUNNER:KEY) SAY`: takes back the say SAY, named `RUNNER:PROMPT` after
  the runner that first kept it, or `RUNNER:late/N` for a say kept for a done task, on whichever
  runner holds KEY now. See
  [runners.md](../daemon/runners.md#a-say-moves-with-its-task).
- `priory cancel TASK [--expected REVISION]`: drops an active task and ends its run.
- `priory revive TASK [--step STEP]`: restarts a failed or dropped task as a new generation. While
  priory is paused, the task waits for the pause to end, and the reply names that end when the
  pause has one. See [desk.md](../daemon/desk.md#revive).
- `priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`,
  `priory say [--generation N] [DIR] (KEY | RUNNER:KEY) TEXT`: sends the action to another runner's task.
  See [runners.md](../daemon/runners.md#acting-on-another-runners-task). `say` also takes a task's
  `KEY` alone, on whichever runner holds it, and a key wins over `RUNNER:KEY`. For another
  runner's task, it waits up to 15 seconds for that runner's outcome, and fails with its reason
  when it refuses. It answers at once when that runner is not alive. For this runner's task,
  `--generation N` fails with `task <n> is at generation <now>, not <N>` when the task moved on.
  See [runners.md](../daemon/runners.md#saying-to-a-task-by-its-key).
- `priory cancel [DIR] KEY`: drops the requests of a key that no runner claimed. A key that waits here
  wins over `RUNNER:KEY`, when a runner is named like the key's first part. See
  [runners.md](../daemon/runners.md#placing-tasks-with-filters).
- `priory claim [DIR] KEY [--for DURATION] [--by NAME]`, `priory claim --release [DIR] KEY`: holds
  a task key for a person on every runner, through the log. While the claim holds, keep-busy passes
  over the key, and a task of it that has not started waits with the reason
  `a person holds KEY until <time>`. `DURATION` is a span such as `2h` or `1d`, 4 hours by default
  and at most 7 days. `NAME` is who holds it, `$USER` by default. Claiming the key again renews
  it, and the claim lapses at its time. A claim never stops a task that started: the reply names
  each one and the `priory cancel` line that stops it. `priory tasks` lists each claim with the
  state `claimed`, and the desk lists it. See
  [runs.md](../daemon/runs.md#a-persons-claim).
- `priory give [DIR] KEY RUNNER [--force]`: moves a task to another runner, once its runner's lease
  ended or with `--force`. A held task stays held there, with its unmet conditions. See
  [runners.md](../daemon/runners.md#giving-a-task-to-another-runner).
- `priory pause [REASON] [--until TIME | --for DURATION]`, `priory unpause`: stops new, revived,
  released and reopened tasks from starting, then lets them start again. With `--until` or
  `--for`, the pause also ends by itself. `TIME` is the next `HH:MM` on this machine's clock or an
  RFC 3339 instant, and `DURATION` a span such as `2h`. The end must be in the future and at most
  7 days away, and `pause` refuses both flags together. See [desk.md](../daemon/desk.md#pause).
- `priory budget [DIR] [--json]`: prints one line per [usage cap](factory.md#capsusagewindow): its
  reading, today's ceiling, whether new runs wait, and which source took the reading and when,
  such as `seven_day: 41% used of today's ceiling of 40%; new runs wait; read by a run at Thu
  21:50`. With no fresh reading, a cap with `stale = "start"` says why new runs start, such as
  `new runs start, since stale = "start" counts the last reading, 64%, which is below the
  ceiling`. It adds a reset the probe saw, such as `a reset was seen at Thu 21:48, from 64% to 0%`,
  each reading that waits for a probe, or their count and range when several wait, such as `9
  numbers from 3% to 53% wait for a probe`, and a failing probe, such as `the probe fails since Thu
  21:52: it gave no rate_limit_event (exit status: 1)`. `--json` prints each cap as an object, with the fields of
  `/api/queue`'s [`usage_caps`](serve.md#queue). It fails for a factory with no usage cap.
- `priory budget set [DIR] PERCENT [--window five_hour|seven_day]`: sets today's ceiling of the
  window's usage cap, `seven_day` without `--window`, until the next budget day starts at the cap's
  `day_starts`. Then the cap's own `ceiling` applies again. `PERCENT` is 1 to 100. It works while
  the daemon is stopped, and the daemon reads it at its next admission pass, so held tasks start
  with no other command. A budget hold and [`priory pause`](../daemon/desk.md#pause) are apart: neither lifts the
  other. See [spend.md](../daemon/spend.md#usage-caps).
- `priory autopilot on [DIR] [--until TIME | --for DURATION] [--level high|medium] [--lane LANE]...`:
  lets the daemon answer eligible asks with their recommendation until it ends by itself. `TIME` is
  the next `HH:MM` in [`[autopilot] timezone`](factory.md#autopilot), or an RFC 3339 instant. Without
  an end, it ends at the next 08:00. The longest is 7 days, and the default level is `high`. `LANE`
  reads `<team>/<theme>`, and a task, done or not, a trigger or `lanes.toml` uses it: a rule, a
  `[lane]` table, or the fallback for any team. Any other is refused. It is refused too when an `off`
  was made after it, or the stored `off` is later than this machine's clock. On a view-only machine,
  a failed publish changes nothing there. See [waits.md](../daemon/waits.md#autopilot).
- `priory autopilot off [DIR]`: ends it here first, whatever the daemon, the factory or the log do.
  It then tells the other runners, and exits nonzero when it cannot: the factory does not load, this
  machine has no role in it, or a view-only machine's publish fails.
- `priory autopilot [status [--json]]`: prints whether it is on, until when, and its counts.
- `priory autopilot report [WINDOW] [--json]`: prints what a window, the latest by default, answered
  and left, why, and how to reverse each answer.
- `priory subscribe TASK RESOURCE [--expected REVISION]`, `priory unsubscribe TASK RESOURCE`: routes
  a pull request's, Linear issue's or Slack thread's events to a task, or stops routing them. See
  [tools.md](tools.md#subscribeon-and-unsubscribeon).
- `priory relate TASK builds-on|fixes|takes-up|relates OTHER [--remove]`: records how a task relates
  to another, or removes the relation. See [relations.md](../daemon/relations.md).
- `priory search QUERY [--state STATE[,STATE...]] [--limit N]`: finds tasks by what they are about.
  See [search.md](../daemon/search.md).
- `priory tldr TASK TEXT`: sets a task's summary by hand.
- `priory progress TASK JSON`: sets a task's progress fields, as the `progress` tool does. See
  [tools.md](tools.md#progressgoal-acceptancecriteria-latestchange-nextaction).
- `priory attach (TASK | --run RUN) [--read-only] [--print]`: attaches your terminal to a task's
  agent, or prints the command that would. It wakes an asleep task first. With `--read-only`, it
  fails on an asleep task and names the command that wakes it. On a kept run, it attaches only with
  `--read-only`, and wakes nothing. Only a person runs it without `--read-only`: the guard refuses
  it in a run's shell, and the daemon records no attach from a run's process. See
  [Attaching to a run](../daemon/sessions.md#attaching-to-a-run) and [Kept runs](../daemon/sessions.md#kept-runs).
- `priory attach TASK --read-only --follow [--print]`: attaches read-only to each of the task's runs
  in turn, and prints what the task waits on between them. It exits 0 when the task ends or when
  you detach. It needs `--read-only`, and takes no `--run`. See
  [sessions.md](../daemon/sessions.md#following-a-task-across-its-runs).
- `priory screen [DIR] (TASK | --run RUN) [--history N] [--json]`: prints what a task's agent shows
  now, with secrets hidden.

## Listings of the state

The tables print one row per item, tab-separated after a header line, with `-` for an empty cell.
See [Columns](#columns).

- `priory inbox [--unrouted] [--since SEQ] [--json]`: prints the inbox, or the events that reached
  no task. See [routing.md](../daemon/routing.md#events-that-reach-no-task).
- `priory inbox read SEQ`: marks a report line read, so it leaves the desk. On a runner of several,
  a note of its own leaves the desks of view-only machines too. On a view-only machine, the read
  goes through its daemon, and another runner's note leaves that runner's desk and every other
  view-only machine's.
- `priory runs [--json]`: prints every run.
- `priory outbox`: prints every prompt. See [outbox.md](../daemon/outbox.md).
- `priory waits`: prints each open wait. See [waits.md](../daemon/waits.md#waits).
- `priory evidence TASK [--json]`: prints the task's evidence items, oldest first. `--json`
  prints `{"evidence": [...]}`, each item as [the API](serve.md#evidence) gives it. See
  [evidence.md](../daemon/evidence.md).
- `priory actions`: prints each code step's and each answer's action, with its status, error and
  output, one action per line. It writes a line break in a field as `\n` and a backslash as `\\`.
  Read it when a code step failed, or to read what a `staged` action would have done. See
  [tools.md](../daemon/tools.md#code-steps).
- `priory trace`: prints every trace record, one JSON object per line. See
  [trace.md](../daemon/trace.md).
- `priory recap [--since <instant-or-duration>] [--max-bytes N] [--outcome]`: prints, oldest first,
  what the window's tasks concluded and what people answered and said, redacted and at most `N`
  bytes, for a nightly dream to read. `--since` is `24h` and `--max-bytes` is `200000` by default.
  `--outcome` prints one line instead, `empty` or `day`, for the code step before a dream. See
  [memories.md](memories.md#priory-recap).

## Reports and measures

- `priory report put TASK FILE|- [--link TITLE=URL]...`, `priory report show [TASK] [--json]`,
  `priory report list [--json]`: stores a report a workflow wrote, prints the last one, or lists
  them. They include every runner's reports, and `TASK` is `<runner>:<number>` for another
  runner's. Each `--link` adds a link to the report's `links`, checked and warned on as
  `priory ask` does (see [Links](tools.md#links)). See [reports.md](../daemon/reports.md).
- `priory report pick PICK OPTION --expected REVISION [--task TASK]`,
  `priory report comment ROW --expected REVISION TEXT [--task TASK]`,
  `priory report (reply COMMENT TEXT | resolve COMMENT | reopen COMMENT) [--task TASK]`: picks an
  option of a report, comments on a row, or answers, resolves or reopens a comment. `--task` names
  the report: a number for this machine's, `<runner>:<number>` for another runner's. It is needed
  when reports of more than one machine hold the pick or row. On another runner's report,
  `COMMENT` is `<runner>:<id>`, and the write goes to that runner through the log of the factory
  that `PRIORY_FACTORY` or the current folder holds. A run cannot write on another runner's
  report. See
  [runners.md](../daemon/runners.md#picking-and-commenting-on-another-runners-report).
- `priory report [DIR] --workflow <name> [--since <instant-or-duration>] [--cost] [--by lane]`:
  prints outcome counts and rates per step, then the results the pre-review sent back, or tokens
  and cost. See
  [trace.md](../daemon/trace.md#reports).
- `priory report risk [DIR] [--workflow <name>] [--since <instant-or-duration>] [--by lane] [--json]`:
  prints, for each irreversible step, the share of tasks through it that were judged wrong. See
  [trace.md](../daemon/trace.md#risk).
- `priory report attention [--since <instant-or-duration>] [--by workflow|lane|kind] [--json]`:
  prints the person-minutes per merged pull request, how long asks waited, and the share of
  ended tasks per trigger that were no-ops. See [trace.md](../daemon/trace.md#attention).
- `priory report asks [--since <instant-or-duration>] [--json]`: prints, per trigger and
  `auto_answer` level, the share of auto answers a person overturned and the share of audit samples
  a person answered otherwise. See [trace.md](../daemon/trace.md#asks).
- `priory report intake [--since <instant-or-duration>] [--json]`: prints, per trigger, the
  events it matched and how many of their requests its `pre` script dropped, changed or failed on,
  each beside its share. See [trace.md](../daemon/trace.md#intake).
- `priory report consults [--since <instant-or-duration>] [--json]`: prints, per investigator, the
  consults that ended, the share it could not answer beside its counts, their mean time, their
  cost and the reports it reused with no run, then the count per workflow step that asked. See
  [trace.md](../daemon/trace.md#consults).
- `priory report debates [DIR] [--since <instant-or-duration>] [--json]`: prints, per workflow
  step, the debates that ended, the shares that agreed at the opening, agreed later or went to a
  person, and their cost. See [debates.md](../daemon/debates.md#measuring-debates).
- `priory costs [DIR] [--since <instant-or-duration>] [--by workflow|agent|model|machine|repo|lane] [--json]`:
  prints the cost and the work merged per day, the cost split by one dimension, then each spend cap
  with what it spent. See
  [trace.md](../daemon/trace.md#costs) and [spend.md](../daemon/spend.md).
- `priory grades [--since <instant-or-duration>] [--by lane] [--json]`: prints how each grade's
  tasks turned out. See [trace.md](../daemon/trace.md#grades).
- `priory label [DIR] TASK wrong (--evidence URL [--happened DATE] | --clear)`: marks a task's work
  wrong for the risk report, or withdraws the mark. See [label.md](label.md).
- `priory patterns [--all] [--json]`, `priory patterns find [DIR] [--since <instant-or-duration>]`,
  `priory patterns show ID [--json]`: lists the failure patterns on the desk, or every one, groups
  the window's failed, blocked, repaired and marked-wrong tasks into patterns, or shows one pattern
  with its tasks. See [patterns.md](../daemon/patterns.md).
- `priory patterns (close | dismiss) [DIR] ID`, `priory patterns capture [DIR] ID --into FOLDER`:
  closes a pattern as fixed or dismisses it as no pattern, or captures each of its tasks as a
  benchmark case.
- `priory score [DIR] TASK [--scorer NAME] [--budget USD] [--json]`: grades a task's finished runs
  with the factory's scorers. See [score.md](../daemon/score.md).
- `priory score [DIR] --trigger NAME [--scorer NAME] [--budget USD] [--limit N] [--json]`: grades
  each task of the trigger whose current generation ended, skipping the runs each scorer already
  graded. It stops after `N` tasks that call a model, 10 by default, and prints how many tasks are
  left. Each row names its `task`. See [score.md](../daemon/score.md#every-ended-task-of-a-trigger).
- `priory score [DIR] --calibrate SCORER [--budget USD] [--json]`: measures a judge, an intent
  scorer or a decision scorer against a person's labels. A judge needs `--budget`. See
  [score.md](../daemon/score.md#calibration) and, for a decision scorer,
  [score.md](../daemon/score.md#calibrating-a-decision-scorer).
- `priory calibrate triage [DIR] [--json]`: measures the triage decision model against a person's
  labeled cases. See [decisions.md](../daemon/decisions.md#calibration).
- `priory calibrate intake [DIR] [--json]`: measures the intake decision model against a person's
  labeled requests. See [decisions.md](../daemon/decisions.md#calibrating-intake).
- `priory calibrate asks [DIR] [--json]`: measures the asks decision model against a person's
  labeled asks. See [decisions.md](../daemon/decisions.md#calibrating-asks).
- `priory bench capture [DIR] TASK --into FOLDER`, `priory bench replay [DIR] CASE --budget USD [--turn-timeout DURATION]`:
  turns a past task into a benchmark case, or plays one case. See
  [bench.md](../daemon/bench.md).
- `priory bench FILE --base REF --head REF --budget USD [--runs N] [--case NAME] [--turn-timeout DURATION] [--post OWNER/NAME#N]`:
  compares two commits of the factory on a benchmark.
- `priory eval FILE --budget USD [--case NAME] [--runs N] [--model MODEL]`: runs a prompt evaluation
  file against a real model. See [prompt-evals.md](prompt-evals.md).

## Commands a run calls

An agent's settings and its shell call these. A person rarely does.

- `priory mcp --session ID [--debate] [--gives-up] [--consult | --investigator]`: the MCP server of
  one run, on stdio. `--gives-up` tells the agent what to do when the memory gate gives up. `--debate` adds the `position` tool, for a debate turn's run. `--consult` adds the
  `consult` tool; `--investigator` serves `result`, `memory` and `search` alone. See
  [tools.md](../daemon/tools.md#the-mcp-server).
- `priory mcp --eval LOG [--describe TOOL TEXT]`: the fake MCP server of `priory eval`. See
  [prompt-evals.md](prompt-evals.md#priory-mcp---eval).
- `priory hook EVENT`: sends one of the harness's hook signals to the daemon. See
  [signals.md](../daemon/signals.md).
- `priory hook StatusLine`: the status line command of a Claude run. It sends the `rate_limits` of
  its input to the daemon as a usage cap's reading of the run in `PRIORY_SESSION`, and sends
  nothing without one. It prints nothing and always exits 0. See
  [spend.md](../daemon/spend.md#where-the-reading-comes-from).
- `priory mcp --outside`: the MCP server of a person's own session, which Priory did not start, on
  stdio. It serves `desk`, `asks`, `task`, `ask`, `add`, `claim`, `answer` and `dismiss`. `answer` and
  `dismiss` decide only an ask a lead could answer, recorded as the session's decision. It exits 2
  when `PRIORY_SESSION` is set, or when `PRIORY_HOME` or `PRIORY_DB` is unset or empty. The
  daemon refuses `claim`, `answer` and `dismiss` from a run's process, even one that writes the line
  to the socket itself. See [tools.md](../daemon/tools.md#the-outside-server) and
  [who calls a person's tool](../daemon/tools.md#who-calls-a-persons-tool).
- `priory hook PreToolUse --outside`: the `PreToolUse` hook of a person's own session. It denies a
  shell call that runs a verb only a person runs, and asks no daemon. See
  [tools.md](../daemon/tools.md#the-outside-hook).
- `priory hook SessionEnd --outside`: the `SessionEnd` hook of a person's own session. It asks the
  daemon to release the keys the session claimed with the `claim` tool, prints nothing and always
  exits 0. Without a daemon, the claims lapse at their time. In a run, where `PRIORY_SESSION` is
  set, it does nothing, and the `priory-person` guard refuses it in a run's shell. The daemon
  refuses the release from a run's process too.
- `priory upgrade PATH`: stages the build at `PATH`, which no attestation proves, and returns. The
  daemon installs it at its next quiet moment, as an automatic upgrade, even without `[upgrade]`.
  It refuses a version older than its own, and exits 1 when no daemon answers. See
  [upgrades.md](../daemon/upgrades.md#a-persons-upgrade).
- `priory upgrade --release VERSION`: downloads and verifies the release `VERSION` of any channel,
  as the daemon does, then stages it as `priory upgrade PATH` does.
- `priory upgrade --rollback [--yes]`: says which binary and backups the last upgrade to this version
  kept, and exits 1. With `--yes`, the upgrade's helper puts them back, refuses this version from then
  on, and the command waits until it ended.
- `priory upgrade retry VERSION`: forgets that an automatic upgrade to the version was refused or put
  off, so the daemon tries it again. It exits 1 for a version that is neither. Only a person runs
  `priory upgrade`.
- `priory upgrade resume`: the helper of an automatic upgrade, which the daemon starts. It takes the
  upgrade in progress to its end, and does nothing without one. See
  [upgrades.md](../daemon/upgrades.md).
- `priory upgrade probe DIR`: migrates the state and opens the log, on the copies an upgrade's
  rehearsal makes.
- `priory upgrade startable DIR [ADDR]`: exits 1 when a daemon could not start in this environment:
  the factory does not load, `PRIORY_DB` is unset, a token or a webhook secret is unset, or the
  `[serve]` address is taken. `ADDR` is the address the running daemon holds, which counts as
  free.
- `priory gate`: runs the factory's `gate` in the run's worktree, copies its output to the pane, and
  records its exit code and first error line for the branch's head. A second failure in a row with
  the same exit code and line asks a person. See [tools.md](../daemon/tools.md#proofs).
- `priory evidence add FILE --caption TEXT [--viewport WxH] [--scheme light|dark] [--replaces ID]`:
  adds an asciicast v2 recording inside the run's worktree to the run's result, once it passes the
  admission checks. It refuses an image or a video. `--viewport`, `--scheme` and `--replaces` give
  the item its [shot](../daemon/evidence.md#what-an-item-was-made-at): the screen it was made on,
  its colour scheme and the id of the task's item of the same kind it replaces. See
  [evidence.md](../daemon/evidence.md#a-cast-the-agent-adds).
- `priory journal append --kind KIND [--trigger NAME] [BODY]`: appends an entry to the journal of the run's task's
  trigger, as `journal_append` does, from the pane where `PRIORY_SESSION` is set. It reads the body
  from stdin when `BODY` is absent. A body that does not parse as JSON is Markdown text. With
  `--trigger NAME`, a person appends to trigger `NAME`'s journal from their own shell, as a
  one-entry `journal import --again` does: the message carries `$USER` and no task, and the command
  checks the size limits and the credential screen before it publishes. It loads the factory from
  `PRIORY_FACTORY` or the current folder. A run's shell refuses `--trigger`.
- `priory journal read [--last N] [--since TIME] [--kind KIND] [--json] [--trigger NAME | --from NAME]`: prints the
  entries, one line each with its time, kind and body, as `journal_read` returns them. `--json`
  prints the reply as JSON. `--from NAME` reads trigger `NAME`'s journal through the daemon, which
  refuses it unless the run's trigger lists `NAME` in [`[journal] reads`](triggers.md#journal). A
  person reads any trigger's journal from the state file with `--trigger`, which a run's pane,
  where `PRIORY_SESSION` is set, refuses.
- `priory journal put NAME [--trigger NAME] < BODY`: replaces the document `NAME` with stdin, as
  `journal_put` does. `--trigger` writes trigger `NAME`'s journal as a person, as for `append`.
- `priory journal get [NAME] [--json] [--trigger NAME | --from NAME]`: prints the document `NAME` as it was put,
  or each document's name, size and time without it, as `journal_get` returns them. `--from` and
  `--trigger` read another journal as for `read`. `--from` refuses `append` and `put`. See
  [tools.md](tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger).
- `priory journal import [DIR] TRIGGER [--entries FILE [--kind KIND] [--skip N]] [--document NAME FILE]... [--again]`:
  a person moves an automation's files onto trigger `TRIGGER`'s journal. With `--kind`, each
  non-blank line of `--entries` is one JSON object and becomes an entry of kind `KIND`; without it,
  each line is `{"kind": KIND, "body": BODY}`, as `journal export` writes it. Each `--document` puts
  file `FILE` as document `NAME`. `--again` writes to a journal that already holds entries or a
  named document, and `--skip N` leaves out the file's first `N` entries. A run's shell, where
  `PRIORY_SESSION` is set, even to an empty value, refuses it. See
  [How to move an automation's files onto its journal](../journals.md#2-import-the-files).
- `priory journal prune [DIR] --trigger NAME`: a person applies trigger `NAME`'s
  [`keep`](triggers.md#journal) from the factory on every runner at once, such as after shortening
  it. It publishes `priory.journal.pruned` with that keep, and for a duration the time now minus
  it, before which entries go. A run's shell refuses it.
- `priory journal export TRIGGER --into FOLDER`: a person writes trigger `TRIGGER`'s journal in the
  shape `journal import` reads. It writes the applied entries, oldest first, to
  `FOLDER/entries.jsonl`, one `{"kind", "body"}` line each, and each document to
  `FOLDER/documents/N`, numbered by name order. It prints the `priory journal import` command that
  puts them back, with each document's name. It reads this runner's tables, refuses a file that
  exists, and fails on a journal with no entry and no document. A run's shell refuses it.
- `priory memory [(acquire | lease) [--gb N] [--timeout D] -- COMMAND...]`: runs a heavy command once
  the machine has the memory for it, or prints the grants. `acquire` exits 75 when its wait passes
  the factory's `[memory] give_up_after`. See [room.md](../daemon/room.md#memory-gate).

## Columns

`priory inbox` prints each entry, oldest first: seq, type, subject, task, outcome and line.

`priory tasks` prints each task in start order: id, key, workflow, step, state, band, lane, reason,
position, generation, the retirement time of a retired task (see
[sweep.md](../daemon/sweep.md#retiring-asleep-tasks)), grade and the grade's reason. In a factory of
several runners, three more follow: runner, hold and when that runner was last alive. The position
is the task's queue place, from 1, when it is `queued` or `ready`. `--lane L` prints only the tasks
in lane `L`. `--label KEY=VALUE` prints only the tasks that carry that label, another runner's tasks
included unless `--lane` or `--grade` is given. Repeated, it prints the tasks that carry every one,
so `priory tasks --label focus=2026-12-04` lists the day's focus (see
[keep-busy.md](../design/keep-busy.md#focus)).

`priory runs` prints each run: id, task, step, tmux session, harness session (a Codex run's
thread), started, ended, how it ended, the hash and kit commit of the factory's skills,
instructions and memories it got, the commit of the memories repository it got (see
[skills.md](../daemon/skills.md#what-a-run-records)), and the sandbox its agent started in, or `-`
(see [sandboxes.md](../daemon/sandboxes.md)).
`priory runs --json` prints every run as `/api/runs?all=1` serves it, with its task, outcome, model,
tokens and `usage`. `usage` holds what the run used: `cpu_usec`, `user_usec` and `system_usec` (CPU
time in microseconds), `memory_peak`, `io_read`, `io_write` and `disk` (bytes). A value Priory did
not measure is `null`, never 0: a run outside a scope has `null` for all but `disk`. See
[room.md](../daemon/room.md#what-each-run-used). `priory task TASK --json` shows
the same `usage` on each of its runs, and the task's own `usage`: CPU and IO summed over its runs,
the highest `memory_peak`, and the `disk` of its last run that measured one.

`priory outbox` prints each prompt: id, task, run, state and text, with newlines shown as `\n`.

`priory queue` prints the waiting tasks in start order, then the held ones: position, position in
the band, id, key, workflow, step, state, band, the band `[queue] age` moved it up to or `-`, lane
and reason. When a task is asleep, a blank
line and an `asleep` table follow: id, key, since when it sleeps, and what each open wait waits on
and since when, or `an ask`. `priory queue DIR` reads the factory in `DIR` too, so its up next
includes schedule firings. After a blank line, it prints one line for each lane with a
`max_running`, such as `lane OSS/priory: 2 of 2 running; max_running 2 mon-fri 08:00-18:00, no
cap outside`. Outside the window, the line reads `3 running, no cap now` or `3 of 6 running`.

`priory abbots [DIR]` prints each abbot: its id, name, lane, state, spend today (`$1.20 of $4.00`
with a `day` cap), how many of its items need you, how many it closed in the last 7 days, and its
triggers, a schedule's with its next firing. When no rate prices a percent cap, it ends with `caps:
no rate, percent caps hold nothing`. With `--json`, each abbot carries its `state` and `spend`,
with `spend.unpriced` true in that case ([serve.md](serve.md#abbots)).

`priory schedules [DIR]` prints each schedule trigger: its name, next firing, last firing and its
outcome, key, task and workflow.

`priory desk`, `inbox`, `asks`, `tasks` and `queue` take `--json`, and then print on one line the
fields that the HTTP server returns for the same listing. [serve.md](serve.md) lists them.
`priory tasks --json` prints every task, where `/api/tasks` leaves out the tasks that ended more
than a week ago.

`priory evidence TASK` prints each item, oldest first: id, run, kind, caption, commit, bytes,
SHA-256, created, and `yes` when the task's latest approval covers it, else `-`.
