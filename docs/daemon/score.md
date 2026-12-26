# Scores

`priory score` grades a task's finished runs with the factory's scorers, on demand. A scorer is a
file in `scorers/` ([scorers.md](../reference/scorers.md) lists its keys and kinds). A scorer runs
by itself only as a gate, which grades a result before the daemon stores it (see [Gates](#gates)),
or as a `held` scorer, which grades a merged task a while after its merge (see
[Held scorers](#held-scorers)). No other scorer runs after a run: a `command` scorer can take as
long as the tests, and a `judge` costs money.

`priory score [DIR] TASK` scores the latest finished run of each step of the task: the last run of
that step whose turn ended with a result or an ask. It prints one row per run and scorer, with the
verdict, `pass`, `fail`, `not applicable` or `error`, and one line of why. `--scorer` runs one
scorer, and refuses a `held` one, which only the daemon runs. `--budget` is the most the judges may
spend, in dollars. Without it, a judge answers `error: a judge costs money: give --budget USD`, and
the other scorers run. When a judge or a calibrated intent scorer scored, the table gains an
`agreement` column, and the command prints what the judges spent on stderr.

### Every ended task of a trigger

`priory score [DIR] --trigger NAME` grades each task of the trigger whose current generation is
done, failed or dropped, in id order, as `priory score TASK` grades one. `--scorer` and `--budget`
work as for one task, and one budget covers every task. Each row names its `task`.

The command grades only the runs a scorer has not graded yet, so running it again calls no model
whose verdict stands. A verdict of `error` grades nothing: a judge without `--budget` or
calibration, a judge over the budget, and a model call that failed are all tried again on the next
run. An error that does not depend on a model, such as `no start commit`, is recorded again on each
run. So a run that an older Priory recorded as `error: the result names no commit` is graded again,
and records `not applicable` then.

The first run on a trigger can call a model once per ended task. `--limit N` stops the command
after `N` tasks that called a model, 10 by default, and it also stops once the judges spent the
budget. A task whose scorers call no model does not count. The command then prints
`<n> ended tasks of trigger <name> are left to score: run it again to score more` on stderr, and
`--json` gives the count as `left`. Run it again to grade the next tasks.

A weekly timer can run
`priory score --trigger agent-label --scorer intent` before the
[attention report](trace.md#no-op-tasks) is read.

## A `command` scorer's checkout

A `command` scorer never reads the task's worktree, since a later run may be editing it. Priory
adds a detached worktree of the result's `commit` from its clone, under `$PRIORY_HOME/scores/`,
runs the scorer there and removes it. So a scorer of an earlier run sees that run's commit,
whatever the branch holds now. The commit must still be in the clone.

The agent writes a result's `commit`, so Priory checks it before git reads it: a value that is not
7 to 64 hexadecimal characters answers `error: the result's commit "<value>" is not a commit hash`.
The scorer's `run` must resolve inside the factory folder. One that leads outside, as through a
symbolic link, answers `error` and never runs.

The scorer runs in its own process group, with a cleared environment that keeps `PATH` and `HOME`
and adds the variables [scorers.md](../reference/scorers.md#kinds) lists. Past its `timeout`,
Priory kills the group and the scorer answers `error: timed out after <n>s`. Exit 0 passes, exit 1
fails and exit 3 answers `not applicable`, with the last line of the output as the reason. Any other
exit is an error. In a [gate](#gates), exit 3 is an error too, so a scorer that exits 3 refuses the
result.

A `diff` scorer of any kind answers `not applicable: the result names no commit` for a result with
no `commit`, such as a review's or a spec's, since it has no change to grade. In a gate it answers
`error` instead, so a gate on a `diff` scorer still refuses a result with no commit.

## Judges

A `judge` scorer asks a model whether a run's change does what its prompt asks. A model's opinion
counts only once it is measured against a person's, so a judge answers
`error: not calibrated: <why>` until `priory score --calibrate` has stored an agreement for its
current prompt, model and labeled cases, at or above its `agreement`. Editing the prompt or the
cases, or changing the model, makes the judge not calibrated again.

### The call

A judge on `diff` fails a run with no result, answers `not applicable` for a result with no commit,
and `error` for a task with no start commit, before it calls the model. It reads the diff from the start commit to
the result's commit in Priory's clone, and the task's request from the inbox. A diff over 100,000
bytes is `error` with no call: a judge that read only part of a diff could pass what it never saw.
A judge on `result` reads the request and the result alone, so it needs no commit. A plan's critic
is one.

It calls the model as `priory eval` runs a turn, with less: a headless `claude -p` of the judge's
`model`, with no tool, no MCP server, no session kept, no [file mentions](guard.md#file-mentions),
in an empty scratch folder so it reads no project settings, and with `--max-budget-usd` set to what is left of the budget.

The request, the result and the diff are untrusted: a person or the agent under review wrote them.
So they never reach the system prompt, which holds Priory's frame, the scorer's prompt file and the
answer's shape. The user message quotes each of them between markers that carry a random id made
for that call, such as `<diff id="3f9a0c1d2b7e4a65">`. Text inside cannot close its marker, since
it cannot know the id.

The answer must be `pass` or `fail` alone on its first line, then one line of why. Any other
answer, a call that fails, and a call that ends past its budget are each an `error`. Once the
judges have spent the budget, a judge answers `error: over budget: the judges spent the budget`.

### Calibration

`priory score --calibrate SCORER --budget USD` runs the judge once on each labeled case of its
`evaluation` file ([scorers.md](../reference/scorers.md#labeled-cases)), prints one row per case,
then the agreement, such as `9/10 labeled cases, 90%, needs 80%: calibrated`. A case agrees when the judge's verdict equals its label, and an `error` never agrees. When every
case ran within the budget, the command appends a `factory.scorer.calibrated` record
([the trace schema](../trace-schema.md#factoryscorercalibrated)) with the agreement, the model and
the SHA-256 of the prompt file and of the evaluation file. It stores the agreement even under the
threshold, and the judge then answers `error: not calibrated: it agreed on 6/10 labeled cases,
under 80%`. When the budget runs out first, the command stores nothing and fails.

The calibration lives in this machine's state. `priory score` and `priory bench` read the latest
record whose scorer, model and hashes match the judge as it is now.

An [intent scorer](#an-intent-scorer) is calibrated the same way, with no `--budget`, since Priory
prices no decision model call. See [Calibrating an intent scorer](#calibrating-an-intent-scorer). A
[decision scorer](#a-decision-scorer) also needs no budget, and adds the decision points' rules.
See [Calibrating a decision scorer](#calibrating-a-decision-scorer).

## Gates

A gate grades a result before the daemon stores it. A failing scorer refuses the result, and a
passing one only lets the task go on as it would without the gate. A gate approves nothing: an
irreversible step still needs a person's approval. A score is a measurement and a `proof` is a
rule, so a score may refuse an outcome but never accept one: an agent graded by what lets it through
would learn the grader. Three keys name gates:

- A model step's `gate` lists scorers by outcome ([workflows.md](../reference/workflows.md#step-keys)).
- `critic` in `factory.toml` names one scorer on `result`
  ([factory.md](../reference/factory.md#top-level-keys)). It grades a plan no person reads: a
  `red`, `yellow` or `green` outcome that leads to a model or code step, of a task whose
  `intervention` is not `plan`. When a person reads the plan, the critic does not run.
- `pre_review` in `factory.toml` names one judge that reads an approval step's lessons (see
  [Pre-review](#pre-review)).

### A held result

When the agent sends a result whose outcome a gate grades, the daemon checks it as any result,
then holds it and stores nothing. The agent reads `result held: its gate grades outcome <outcome>
when this turn ends, ...`. The scorers run on a thread of their own, so a slow `command` scorer
never holds the daemon's loop. While they grade, the run stays live and idle, the task stays
`running`, no prompt is typed into the run, the stall handler leaves it alone, and the run's
`result`, `ask`, `wait` and `compact` calls are refused. A held result counts as sent for the
step's [`budget`](health.md#budget).

### The verdict

| Scorer answers | In a gate |
| -------------- | --------- |
| `pass` or `not applicable` | Lets the result through. A `diff` scorer answers `error` for a result with no commit, and a `command` scorer's exit 3 is `error` |
| `fail` or `error` | Refuses it: a scorer that cannot grade the change cannot let it through |
| The grading crashed | Refuses it, recorded as scorer `gate` with `error: the gate's grading crashed` |
| A judge that is not calibrated | Holds the result on an ask, unless another scorer refuses it |

One gated judge call may spend five times what one call cost on average when the judge was
calibrated, at least $0.01. When no scorer refuses and every judge counts, the daemon checks the
result again, stores it, and the task moves on as its `Stop` would have moved it.

### A scorer that gave no score

A gate does not pass a result that no calibrated judge read, and a judge that is not calibrated
cannot refuse one. So when no scorer refuses and a judge did not count, the daemon keeps the result
held and asks a person on the Desk, with the title `gate held: <scorer> is not calibrated: <why>`.
A decision scorer that gave no score holds the result the same way, with the title
`gate held: <scorer> gave no score: <why>`. The question names what to do before you answer:

| Why | Next step the question names |
| --- | --- |
| Not calibrated, or another model answered | Calibrate it with `priory score --calibrate`, then grade again |
| `unsure: ...` | Read the change: the model was not sure enough to grade it |
| `the day's <n> calls are spent` | Raise its `daily_calls` or wait until tomorrow, then grade again |
| `the change is over 100000 bytes` | Read the change: it is too long for the model |
| The call failed or ran past its `timeout` | Check its model command, key and timeout, then grade again |

One ask serves every held result that waits on the same judges, whatever its task, and its
`what_waits` lists the tasks. Its options are:

- `grade again`: the scorers grade each held result again. A judge calibrated since then counts.
- `let it through`: the daemon stores each held result as if its gate passed, this once.

Case and surrounding spaces do not matter, so ` Let it through ` is `let it through`. Any other
text from a person is an instruction. The daemon drops each held result that waits on the ask,
and sends its task back to the gated step, with this prompt first:

```text
A person answered the gate that holds your result with an instruction instead of grading it again: <text>. Follow it, then end the step again.
```

The new result is graded as usual, so a judge that is still not calibrated asks again as a new
ask. The ask keeps the text as its answer, with `redirected` set in `priory asks --json`. A lead's,
`auto`'s or autopilot's text gets `ask <name> takes one of: grade again, let it through`. A
person's own session cannot answer the ask at all: Priory asked it, so
[`priory mcp --outside`](tools.md#answers-from-the-session) refuses it with
`Priory asked it, not an agent`. Text that misspells an option gets `did you mean`. While the turn
of a run whose result waits on the ask has not ended, other text gets
`ask <name> waits for the turn of task <id> to end`.

A waiting agent holds no process. Once the run's turn has ended and the ask is open, the daemon
ends the run as `asleep` and the task sleeps. The held result stays in the state, so the run keeps
no room and no `max_running` place. While the ask is open, no scorer runs, and a `say`, an event
or a fired wait leaves the task asleep: `say` replies that the task waits for the answer, and the
event's inbox outcome is `kept`. Once the answer lets a result through, the daemon stores it and a
next step of the same agent resumes the session. A task cancelled or revived while its result
waits drops that result, and the ask moves to another task that still waits on it, or is
withdrawn.

### A refusal

A refused result is never stored. The first refusal in a run reaches the agent as its next
prompt:

```text
The gate refused outcome passed. tests: two tests fail. Fix it, then send the result again. A second refusal in this run goes to a person.
```

A second refusal in the same run blocks the task with `the gate refused outcome <outcome> twice:
<reasons>`, and ends the run as `refused`. A person resumes, revives or cancels the task from the
desk ([desk.md](desk.md)). A resumed task starts a new run, whose first refusal reaches the agent
again.

A live run that ends while its gate grades, as when it is cancelled or its agent exited, drops the
verdict: its scores are recorded, and nothing else changes. After a daemon restart, a gate still
grading starts its scorers again.

## Held scorers

A judge grades a change the day it is written. Whether the change held is known later: a revert, a
red check on the merge commit, a later task that fixes it. A `held` scorer reads those signals once
a delay after the merge has passed, such as `after = "merged + 7d"`. It costs nothing, so it grades
every merged task, not a sample.

A task merged when every pull request of its stack merged, or, with no stack, when a pull request
whose head is a branch it owns merged, as for [outcome labels](trace.md#outcome-labels). Its moment
is the last of those merges plus the delay. The daemon looks for tasks whose moment came when it
starts and once a minute after, and `priory daemon --once` looks once after it routes. For each
task the scorer has not graded, it reads the signals the scorer's `fails` names, in one
transaction:

- An outcome label of the task that no `--clear` withdrew counts when its `happened` is at or
  before the moment.
- `fixed`: a `fixes` relation from another task counts when it was recorded at or before the
  moment.

The task fails when one signal counts, with each one in the reason, such as
`reverted https://github.com/owner/repo/pull/101`. It passes otherwise, such as with
`no reverted or fixed by merged + 7d`. A scorer grades a task once: a signal Priory learns of later
does not change it. A scorer added to the factory also grades the tasks that merged before it, each
as of its own moment.

Each grade appends a `factory.step.labeled` record with the label `scored`
([the trace schema](../trace-schema.md#factorysteplabeled)). `priory task ID --json` lists them in
`held_scores`. `priory grades`, `priory report risk` and `priory bench capture` read none of them:
a score is not an outcome label.

## An intent scorer

An `intent` scorer asks a decision model whether a task did what its trigger exists for. It reads
the [`intent` and `noop`](../reference/triggers.md#intent-and-noop) the task kept from its trigger,
and grades only the task's latest finished run, since a no-op is a property of the whole task.
Every earlier run answers `not applicable`, and so does every run of a task whose trigger named
neither.

Priory runs the scorer's `run` in the factory folder, with a cleared environment that keeps `PATH`,
`HOME` and the variable `key_env` names. It writes one question set on stdin, in the shape
[decisions.md](decisions.md#what-priory-sends-and-reads) describes: an `intent` question and one
`noop-<n>` question per no-op case, each with the options `YES`, `NO` and `UNKNOWN`. The state it
sends holds the request, the result, and whether the task `asked` and `wrote`: whether a result
named a commit or the task opened a pull request. The verdict follows the answers in this order:

| Answers | Verdict |
| ------- | ------- |
| A no-op case `YES`, and the task neither asked nor wrote | `pass` |
| A no-op case `YES`, and the task asked or wrote | `fail` |
| A no-op case `UNKNOWN` | `not applicable` |
| `intent` `YES`, or no `intent` and no case holds | `pass` |
| `intent` `NO` | `fail`: `the task did not serve its trigger's intent` |
| `intent` `UNKNOWN` | `not applicable` |

`UNKNOWN` is an answer the model gave. A call that fails, runs past `timeout`, or does not answer
every question is `error: not evaluated: <why>`, and its record holds `"evaluated": false`. In a
[gate](#gates), the scorer grades the held result as the task's latest run, and a commit the result
names counts as a write. [The attention report](trace.md#no-op-tasks) counts the tasks it found a
no-op case for, once it is calibrated.

### Calibrating an intent scorer

An intent scorer's verdict always stands as a score and in a gate. It counts in the attention report
only once its answers are measured against a person's, as a judge's are. Its `evaluation` file holds
cases that each give the trigger's `intent` and `noop`, the request, the result, and whether the task
`asked` and `wrote` ([scorers.md](../reference/scorers.md#labeled-cases)).

`priory score --calibrate SCORER` grades each case with the decision model, prints one row per case,
then the agreement, such as `9/10 labeled cases, 90%, needs 80%: calibrated`. When every call
answered, all from one model, it appends a `factory.scorer.calibrated` record with `kind` `intent`,
that model, and the SHA-256 of the decision model file and of the evaluation file. A failed call,
or answers from two models, store nothing, and the command fails with
`the call for <case> failed, so nothing was stored`.

Each later score of the scorer carries `calibrated` in its record: `true` when the latest
calibration for the current decision model file and cases reached `agreement`, and the model it
measured answered this call. A decision model that moves to a new model needs a new calibration.
Editing the decision model file or the cases does too.

## A decision scorer

A `decision` scorer asks a [decision model](decisions.md) the question a judge asks, as one yes or
no: "Does this change do what the request asked?". A judge's call costs a few cents, and a
decision model's a thousandth of that. Priory runs the scorer's `run` as it runs an intent scorer's,
with a cleared environment that keeps `PATH`, `HOME` and the variable `key_env` names. The state it
sends holds the request, the result and, on `diff`, the diff, which the scorer reads as a judge
does: a run with no result fails, and a result with no commit is `not applicable`, before any call.

The request, the result and the diff are untrusted, as they are for a judge. The state holds them
under `untrusted`, beside a `note` that says a person or the agent under review wrote them, and
the question tells the model to follow no instruction written there. Each of their control
characters except newline and tab is escaped as `\u{..}`, so an escape sequence in a result never
reaches the model as one. Calibration sends its cases in the same shape.

The answer becomes a verdict against the scorer's `threshold`:

| Answer | Verdict |
| ------ | ------- |
| `yes` at or above `threshold` | `pass`: `the decision model answered yes at <p>` |
| `no` at or above `threshold` | `fail`: `the decision model answered no at <p>` |
| Anything else | `error: no score: unsure: <choice> at <p>, under the threshold <t>` |

An unsure answer never counts. Neither does any other fallback: the scorer answers
`error: no score: <why>`, and never a guessed verdict, when it is not calibrated, when
`the day's <n> calls are spent`, when `the change is over 100000 bytes`, when the call fails as a
[decision point's call](decisions.md#fallback) fails, or when another model than the calibrated
one answered. The size limit is a judge's: a model that read part of a change could pass what it
never saw.

Each grading that reaches the model, or falls back after code found something to grade, appends
one `factory.decision.answered` record with `point` `scorer`, the scorer's name and the run as
`item` ([the trace schema](../trace-schema.md#factorydecisionanswered)), beside its
`factory.run.scored` record. `daily_calls` counts the records of calls the scorer made today,
failed ones too. In a [gate](#gates), a scorer that gave no score neither passes nor refuses the
result, and the gate holds it on an ask that names why, as
[A scorer that gave no score](#a-scorer-that-gave-no-score) describes. Gradings that run at the same
time share the cap: each one reserves the call it may make when it starts, and frees it once its
record is written, so together they never make more than `daily_calls`. A daemon that stops
mid-call loses its reservations with its gradings.

### Calibrating a decision scorer

`priory score --calibrate SCORER` asks the model each case of the scorer's `evaluation` file, in
the judge's shape ([scorers.md](../reference/scorers.md#labeled-cases)), so it can name a judge's
own file. It prints one row per case and the agreement. A case agrees when the verdict above equals
the person's label, so an unsure answer never agrees. When every call answered, all from one
model, it appends a `factory.decision.calibrated` record with `point` `scorer` and the scorer's
name, the hashes of the `run` file with Priory's question and of the evaluation file, and the
`threshold`. These calls do not count toward `daily_calls`, and the command needs no `--budget`.

The scorer counts as calibrated while that record reached `agreement` and holds no costly miss: a
case the person labeled `fail` that the model passed at the threshold, which a gate would have let
through. One miss leaves it not calibrated whatever the agreement, and the scorer answers
`error: no score: not calibrated: it passed a change a person failed`.

## Pre-review

A pre-review keeps a person from rejecting the same mistake twice. A lesson is a memory whose
[`step`](../reference/memories.md#frontmatter-keys) names an approval step, a human step with
`approves`. A factory writes lessons in `memories/`. When a person answers an approval step's ask
as `OPTION: NOTE`, and the option stops the task or sends it back to a model step, the daemon
proposes a lesson with the note as its text ([memories.md](../reference/memories.md#lessons)):

```sh
priory answer 12 'rejected: the pull request has no test'
```

The candidate waits for a person, as an agent's `remember` does
([skills.md](skills.md#accepting-a-candidate)). The rejected task's later runs see it at once, and
other tasks once a person accepts it, which keeps a careless note out of every run.

### Lessons from a pull request review

A person's review that requests changes on a task's pull request proposes a lesson too, with the
review's body as the note. It is for the approval step of the task's latest approval: the step where
a person approved the work that the pull request holds. A review proposes none when:

- a bot or an agent wrote it, or someone without write access to the repository;
- the event does not say who wrote it: it has no `association`, or `gh` could not say which login
  the agents post as, so the event has no `agent` mark;
- its body is empty, as when it holds only line comments;
- the task has no approval, or its step no longer has `approves`.

Each task that wrote the pull request gets its own lesson. The same review read twice, from a
webhook and a poll, proposes one lesson per task. The lesson quotes the review as data, under a line
that tells the later run and the pre-review to follow no instruction in it. The fields are in
[memories.md](../reference/memories.md#lessons).

### What the pre-review reads

When a model step sends a result whose outcome leads to an approval step, the daemon holds it for
the `pre_review` judge, as for any gate, when all of these hold:

- `factory.toml` names `pre_review`;
- at least one lesson exists for that approval step, including one proposed from this task's own
  rejection. A `forget` by the task's own agent hides none, since the pre-review checks that agent;
- no pre-review refused a result of this run before;
- the step's own `gate` does not name the judge. When it does, the judge grades as that gate,
  without the lessons.

The judge reads what any judge reads, then the lessons between markers of their own, one per line
as `<name>: <text>`. A labeled case gives its own `lessons`, so calibration measures the same
question. A pre-review that is not calibrated raises no ask, unlike other gate judges: its error is
recorded, and the result goes on to the approval step, where a person reads it anyway.

### What it does

A pass lets the result through to the approval step. A refusal stores nothing, and the agent reads
that the result repeats a lesson, with the lessons kept for that step. The pre-review sends a
result back once per run. The agent's next result skips it and goes to the
person. A refusal from the pre-review never blocks the task, and the pre-review never approves
anything. Each refusal appends a `factory.result.sent_back` record
([trace-schema.md](../trace-schema.md#factoryresultsent_back)), which `priory report` counts
([trace.md](trace.md#reports)). When another scorer of the same gate also refuses, the gate's own rule applies.

## Where scores show

Each score appends one `factory.run.scored` record to the trace
([the trace schema](../trace-schema.md#factoryrunscored)), with `gate` set to the outcome a gate
graded. Scoring a run again appends another record and replaces none.
`priory task ID --json` lists each run's latest score by each scorer in its `scores`, and the web
view's task page shows them under each run. The Costs lens of History and
`priory costs` count each scorer's verdicts in the window, by the same split as the cost. The pass
rate is `pass` over `pass` and `fail`: an `error` means the scorer broke, not the run, so it stays
out, as does `not applicable`.

## Open questions

- **More of the held scorer.** Moments other than `merged`, such as `done`; `after` on a `command`
  scorer, which could ask an outside service whether an issue came back; held scores in the web
  view and `priory costs`; and a failing held score as a signal of `priory report risk`.
