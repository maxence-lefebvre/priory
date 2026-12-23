# Benchmark cases

`priory bench capture` turns a past task into a benchmark case: a folder that a replay plays
again under another configuration. `priory bench replay` plays one case under one configuration.
`priory bench FILE --base REF --head REF` compares two commits of the factory on a benchmark's
cases. [cli.md](../reference/cli.md#reports-and-measures) lists the flags,
[cases.md](../reference/cases.md) a case's files and gaps, and
[benchmarks.md](../reference/benchmarks.md) a benchmark file's keys.

A benchmark joins two halves: the fake world of the factory's end-to-end test, and a real model. A
replay ends before the first irreversible step, because that is as far as a recorded world can
answer honestly: what checks or a review would say about a new change was never recorded.

## Capture

`priory bench capture [DIR] TASK --into FOLDER` refuses a `FOLDER` that exists: a case is captured
once, and a person reads it before it is committed. It reads the state and the transcripts on
this machine, never GitHub, whose issue may have changed since the task ran:

- **The start.** The task's `base_sha`, the commit its worktree was created from.
- **The end.** The first step the task reached whose effect is `irreversible`, or the step it sits
  at now when that step is irreversible. A `failed` or `blocked` task that reached none ends at the
  step it stopped at, so a failure can be replayed under a fix. Only runs and answers from before
  the end go into the case.
- **The request.** The first event the inbox routed to the task.
- **`gh` answers.** Each Bash call of each run before the end, from its Claude Code transcript.
  Runs that share a session keep their own calls, cut where each run stopped reading. A call is
  kept when it is one `gh` command alone, with no pipe, list, redirection, substitution or
  variable, and the transcript holds its whole output.
- **Answers.** The answers to the task's human steps. An ask the agent raised itself is left out:
  a replay ends there.
- **The reference and the spending.** The steps the task finished, its outcome labels, and the
  model, minutes and tokens of each model step before the end, which a replay's estimate prices.

Each call or transcript it cannot keep is a gap, and a case with a gap is `partial`. A person fills
the gap by hand or leaves it. A Codex run is always a gap: the capture reads only Claude Code's
transcripts.

The capture refuses a task with no `base_sha`, and a task that reached no irreversible step and is
neither `failed` nor `blocked`, since a replay of it would have no end.

## Replay

`priory bench replay [DIR] CASE --budget USD [--turn-timeout DURATION]` runs the case under the
factory in `DIR`. `--budget` is required. A turn may run for `--turn-timeout`, `30m` by default, or
for the step's `timeout` when that is shorter. The replay never starts a run for a step whose
effect is `irreversible`: the task ends just before it.

### The estimate

Before it starts, the replay prints an estimate:

```text
estimate: $0.4100 of a $5.0000 budget, plus at most $0.9000 if it ends inside a turn of 30m
```

It prices each model step the case recorded with `prices.toml` of `DIR`, for the model of that
step's agent in `DIR`, or the model the case recorded when the agent sets none. The second figure
is the most one turn could cost past the budget: the case's costliest minute times the turn
timeout. The replay refuses to start when the estimate is over the budget, and names the budget
that fits. It also refuses when `prices.toml` lacks one of the models, since a cap in dollars needs
every price.

### What runs

The replay makes a scratch folder in `$TMPDIR` and prints its path. It holds:

- A copy of `DIR` without `.git` and `runners/`, so the replay runs as a factory of one runner.
  Its `factory.toml` leaves out `log`, `telemetry`, `notify`, `serve`, `webhooks`, `slack`,
  `asks`, `handler`, `search` and `sweep`. Each name in `[asks.targets]` stays, pointing at an
  empty folder, so a workflow whose step names it still checks. A `kit` or `memories` repository
  given as a relative path is made absolute.
- A bare origin whose `main` is the case's start commit, taken from Priory's clone in
  `$PRIORY_HOME/repos/<owner>/<name>`. So one task in that repository must have run on this
  machine. Git's `insteadOf` serves it for `https://github.com/<owner>/<name>.git`, so a push lands
  there.
- A fake `gh`, first on `PATH`. It answers a call whose arguments match one of the case's `gh/`
  files with that file's `output`. Any other call fails with `gh: not recorded in this case`, and
  the replay counts it.
- A state, a log, a Priory home and a tmux server of its own, and this build's `priory daemon`.

The daemon gets a cleared environment that keeps the basic shell variables, the harness's sign-in
(`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`, `CLAUDE_CONFIG_DIR`, `OPENAI_API_KEY`,
`CODEX_HOME`), `PRIORY_EXE` and `PRIORY_PROC`. Every other variable, such as `GH_TOKEN`, is
dropped. The replay publishes the case's request to the scratch log, and the daemon runs the task
with the real harness. A human step takes the case's answers for that step, in order.

The replay is not a sandbox. The agent runs with your harness's sign-in, and a script it writes can
reach the network. Replay only cases from repositories and requests you trust.

### Endings

| Ending | When |
| ------ | ---- |
| `reached <step>` | The task got to the irreversible step, which never ran |
| `stopped` | The workflow reached `stop` or `done` before an irreversible step |
| `asked` | The agent asked, or a human step had no recorded answer left |
| `waited` | The task waited on anything but a time, or on a time longer than the turn timeout |
| `timed out` | A turn ran past the turn timeout |
| `over budget` | What the replay spent passed the budget |
| `agent error: <why>` | The task failed or was blocked, the daemon exited, or the task never started within the turn timeout |
| `cost unknown: <why>` | A model step ended with no tokens, or with a model `prices.toml` does not price |

The replay checks what it spent, from the scratch daemon's step tokens, as each turn ends. So it
can pass its budget by the cost of the turn in progress. On `timed out`, `over budget`,
`cost unknown`, `asked` and `waited` it cancels the task. Then it stops the daemon and the tmux
server, and removes the task's worktree and the scratch folder, each by its exact path. A replay
stopped with a signal cleans up nothing itself. Its daemon holds a pipe from the replay as its
stdin, and the pipe closes even on `SIGKILL`. Then the daemon stops its tmux server, which ends
the agents, and exits. The next replay removes the folder. It keeps a folder while its replay or
its daemon still runs.

It prints the ending, the spending against the budget and each `gh` call not recorded. On
`over budget` and `cost unknown`, a line `Incomplete` comes first: the replay stopped short, so its
spending and its ending do not measure the configuration.

### Replay errors

Besides the estimate's refusals, a replay stops before it starts when:

| Error | Cause |
| ----- | ----- |
| `step <step> names no model, so no price applies: set its agent's model` | Neither the agent nor the case names the step's model |
| `the case records no model step's tokens, so nothing can be estimated: capture it again` | The case has no `spent` |
| `the case holds no tokens for step <step>, so nothing can be estimated: fill them in case.toml` | A `spent` entry has no `tokens` |
| `the configuration has no workflow <name>, which the case ran` | `DIR` lacks the case's workflow |
| `the case names no repository: set repo in case.toml` | `case.toml` has no `repo` |
| `the case holds no request: fill [request] in case.toml` | `case.toml` has no `request` |
| `no clone of <repo> in <path>: run one task in <repo> on this machine first` | Priory has not cloned the repository here |
| `the clone <path> lacks the case's start commit <sha>: fetch it there` | The clone does not hold the start commit |

## Compare

`priory bench FILE --base REF --head REF --budget USD` compares two commits of the factory's Git
repository on the benchmark `FILE`, `benchmarks/<name>.toml`. `--runs` sets the pairs per case, 3
by default, and `--case` keeps one case. Only the factory's files differ between the two sides: the
benchmark file, its cases and its scorers come from `--head` for both.

### What it does

1. It writes the files of each commit into a scratch folder in `$TMPDIR`, and refuses a commit
   whose factory fails `priory check`.
2. It reads each `judge` scorer's calibration from this machine's trace, as `priory score` does
   ([score.md](score.md#judges)). A judge that is not calibrated is left out on both sides, and
   the table names it. A primary scorer that is such a judge stops the comparison. It reads each
   `decision` scorer's calibration and today's calls the same way. A decision scorer that is not
   calibrated stays in and gives no score on both sides, and the header says why. Its calls in a
   comparison count toward its `daily_calls` there, but no record of them reaches this machine's
   trace.
3. It prints an estimate: each case's recorded steps priced for each side's models, plus one judge
   call per recorded model step at what a call cost when the judge was calibrated, times `--runs`.
   It refuses to start when the estimate is over the budget, and names the `--runs` that fits.
4. Each `command` scorer runs once on each case's untouched start commit. A case where one errors
   is dropped on both sides, and the table names it. So an `error` during the comparison points at
   the change.
5. It replays each case in pairs, one replay of each side, as [Replay](#replay) describes. The side
   that goes first alternates from pair to pair, so a warm cache or a drifting model service
   favours neither side.
6. Once a replay ends, before its scratch folder goes, the benchmark's scorers grade it. A `result`
   or `diff` scorer grades the replay's last finished run. An `ask` scorer takes the worst of its
   verdicts on the runs that asked: an error, then a fail, then a pass. A judge's calls count
   toward the budget.
7. It prints the table, and appends a `factory.bench.compared` record to this machine's trace
   ([the trace schema](../trace-schema.md#factorybenchcompared)).

Once the budget is spent, no later pair starts. A pair whose replay ends `over budget` or
`cost unknown`, or where a judge ran out of budget, is dropped whole, and no later pair starts.
Either way the comparison is incomplete.

### The table

```text
benchmark implement-november, base 999daf0, head 4c1e2b7, comparison 1 of these commits
12 cases, 3 pairs each, 0 pairs dropped, $31.20 of $40

scorer        base   errors  head   errors  mean diff  won  tied  lost  verdict
gate          26/36  1       33/36  0       +19.4      6    6     0     better
passed        30/36  0       33/36  0       +8.3       3    8     1
short-ask     1/2    0       2/2    0       +50.0      1    1     0

side  reached open-pr  stopped  asked  timed out  median cost  median time
base  30               3        2      1          $0.41        11 min
head  33               1        2      0          $0.47        12 min
```

The first scorer is the benchmark's `primary`. Each side shows its passes over the replays that
count, and its errors. For a `result` or `diff` scorer every replay counts, and a replay with no
result, such as `asked`, is not passed, so a change cannot raise its share by asking more. For an
`ask` scorer only the replays that asked count.

Each case gives one difference per scorer: the head's share of passed replays less the base's.
`mean diff` is their mean, in points. `won`, `tied` and `lost` count the cases where it is above,
at or below zero. A case where a side has no replay that counts is left out. The second table
counts each side's [endings](#endings).

### The verdict

Only the primary scorer gets a verdict, from an exact two-sided sign test on the cases it did not
tie:

| Verdict | When |
| ------- | ---- |
| `better` | The probability is under 0.05, and the head won more cases |
| `worse` | The same, and the head lost more cases |
| `no clear difference` | The probability is 0.05 or more |
| `too few cases` | Fewer than 6 cases did not tie, so no split can reach 0.05 |

A tie carries no information for the sign test, so a change that helps a little on every case can
read `no clear difference`. The mean difference shows it. The table gives no verdict when the
comparison is `Incomplete`, or when it is a repeat: an earlier complete comparison of the same two
commits and benchmark on this machine gave the verdict, and running again until a `better` shows
up would find one by chance.

The header also says when the diff between the two commits touches `scorers/` or `benchmarks/`,
since the change then moved the ruler too, and names the cases whose capture left gaps. Each judge
gets one line above the table with its agreement, or why it was left out. Each decision scorer gets
one too: `decision <name>: <model>, agreed on <n>/<m> labeled cases`, or
`no score on both sides: <name>: <why>`.

The case is the unit, since runs of one case share its difficulty and are not independent. The
sign test is exact, needs no dependency, and a person can check it on paper. The other scorers get
counts and no verdict: a test per scorer would let a `better` appear by chance among them.

What the verdict assumes, so a person can disagree:

1. The cases stand for the tasks the factory will get. They are past tasks a person chose, so they
   lean toward merged, well-described work.
2. Cases are independent of each other. Two cases cut from one batch of issues are not.
3. A tie carries no information, so a small gain on every case can read `no clear difference`.
4. The primary scorer was chosen before the comparison. It lives in the benchmark file, whose
   change shows in the header.
5. A replay measures the task up to its first irreversible step. A change that makes pull requests
   harder to review, or checks slower, shows nowhere.

### Compare errors

The replay errors stop the comparison too. Besides the estimate's refusals:

| Error | Cause |
| ----- | ----- |
| `<file> is not in a factory's benchmarks/ folder` | `FILE` is not `benchmarks/<name>.toml` |
| `<dir> is not in a Git repository` | The factory folder is not in a Git repository |
| `no commit <ref> in <repository>` | `--base` or `--head` names no commit |
| `the <side> commit <sha> fails priory check: <problem>` | The factory at that commit has a problem |
| `the head commit <sha> has no benchmark <name>` | The head commit lacks `FILE` |
| `the benchmark <name> has no case <case>` | `--case` names no case of the benchmark |
| `the case <path>: <why>` | A case folder is missing or does not load |
| `cannot fetch <ref> from the origin of <repository>: <why>` | With `--post`, the origin lacks the commit or cannot be reached |
| `<base> and <head> have no merge base` | With `--post`, the two commits share no history |
| `the comparison ran, but its comment was not posted: <why>` | `gh pr comment` failed. The table is printed and recorded |
| `the comparison ran, but its status was not set: <why>` | `gh api` failed. The comment is posted |

### Post to a pull request

With `--post OWNER/NAME#N`, the comparison is for pull request `N`:

1. It fetches `--base` and `--head` from the factory repository's `origin`, so a head this clone
   lacks is found. It compares from the merge base of the two, so what the base branch got since
   is not counted as the pull request's.
2. The header counts the comparisons of this pull request on this machine.
3. It posts the table as one comment with `gh pr comment`.
4. It sets the commit status `priory/benchmark` on the head commit with `gh api`: `failure` when
   the primary scorer reads `worse` or the comparison is incomplete, `success` otherwise, with a
   description such as `gate: better`. A repeat posts its comment and leaves the status as it is.

The status is bound to the head commit, so a push after the comparison leaves the new head with no
status. A repository that wants a comparison before every merge makes `priory/benchmark` a required
status. The comparison never merges, and its status never approves a pull request.

### Before a change merges

The starter [`examples/benchmark/`](../../examples/benchmark/README.md) compares a pull request on
the factory's own repository when someone adds the label `benchmark`. Its trigger starts a task on
`pull_request.labeled`. Its workflow is one human step, `compare`, whose ask names the pull request
and the head commit of the labeled event, with the options `run` and `skip`. The task has no branch
and no worktree, and no agent runs. Answering `run` with `priory answer --run` runs
`priory bench ... --head <commit> --post owner/factory#12` once, in the factory folder, bounded by
the step's `timeout`. A failed command, such as an estimate over the budget, asks the step again
with its exit.

A label is text a bot or an agent can add. The answer is a person's, so a label alone runs
nothing. The command takes the commit the ask named, so a push after the answer changes nothing of
what runs. A pull request from a fork, or one whose event does not name its head repository, is
dropped, since its prompts and scripts would run with your sign-in (see
[workflows.md](../reference/workflows.md#fields-of-the-tasks-event)). To compare again, remove the
label and add it again.

## Open questions

- **Other MCP servers.** A case holds no answer of Linear, Slack or a web search, so a replay
  starts none of them, and a task that leaned on one replays poorly. A proxy that records an MCP
  server's answers during the live task would fill this, and could replace the transcript as the
  source of `gh/`, which would end partial cases.
- **A container with no network.** It would turn "not a sandbox" into a real boundary, at the price
  of a container runtime and each repository's toolchain inside. Revisit before anyone shares cases
  between factories.
- **A paired bootstrap.** It would use the size of each case's difference and give an interval,
  but needs a seed to repeat and is unstable on a dozen cases. Revisit once benchmarks hold 30
  cases or more.
- **How many cases.** Under 6 untied cases there is no verdict, and 3 runs resolve a case's share
  only to thirds. Capture at least 12 cases per workflow, mixed between tasks that merged clean and
  tasks sent back, and spend budget on cases before runs.
- **The merged diff.** A case's `merged.patch`, the diff that really merged, is designed for scorers
  that need it, but `priory bench capture` does not write it yet.
