# Self-improving workflows

This page explains how a factory could improve its own workflows with no person in the loop. A
scheduled task reads what went wrong, proposes one small edit to the factory, proves it on replayed
tasks, and merges it. It starts with the factory that builds Priory itself. It builds nothing. It
holds what exists, the model, the rails for an automatic merge, the failure modes, the open
questions with a recommendation for each, and the slices.

Status: slices 1 to 3 are on main, as [verdicts.md](../daemon/verdicts.md) explains: comment
verdicts, edge rates on `priory draw`, and the evidence step. Graph engineering slice 1 is the same
edge rates. The later slices are not built. The failure patterns, benchmarks and scorers it builds
on are, as [patterns.md](../daemon/patterns.md) and [bench.md](../daemon/bench.md) describe.

Where the built slices differ from this note:

- Comment verdicts need `[patterns] comments = true`, so a factory that sets no new key sees no
  change.
- A comment with no `commit` judges the step whose result named its pull request's head. When no
  result named the commit, it judges the last step that named one before the comment, not an
  ancestor that git would find.
- A `persons-call` is a verdict when the first result after the person's answer names another
  commit than the comment's.
- The evidence step is a `run` code step that calls `priory improve evidence`, not a new built-in
  action, so a runner without it fails the step rather than blocking the task. It reports the
  step's labels, edges and patterns. Lessons, cost and time to merge are not in it yet.

Two ideas shape it.

- **Warp's improver.** Warp's public page "How Warp builds self-improving agents on Claude"
  (2026-08-26) describes a base skill that runs per task. People leave feedback where they already
  work, in pull request and issue comments, with the reason. A scheduled improver agent reads that
  feedback, compares what the agent did with how people responded, and opens a small, focused edit
  of the base skill as a pull request. Skills change deliberately, memories are written at run
  time, and the two stay apart. Verification comes first: a harness, then deterministic evals, then
  expert feedback. System metrics, such as time to merge and cost, feed the improver too.
- **Graph engineering.** "Explicitly designing how AI agents and tools work together, using nodes
  for tasks, edges for routing, and shared state to carry information." A Priory workflow is
  already such a graph: its steps are nodes, and each step's `next` outcomes are edges. So the
  improver must be able to change the graph, not only prompts.

The owner decided that the improver's pull requests merge with no person's approval, on the rails
below. Principle 4 of the [PRD](../prd.md#principles) still holds: the merge step is irreversible,
and it runs without an approval only through `autonomous = "<reason>"`, a sentence a person wrote
in the workflow file.

## What existed when this note was written

### Memories, written at run time

- An agent proposes a memory with `remember`, a person accepts it, and the next runs get it
  ([skills.md](../daemon/skills.md#which-run-gets-which-candidate)).
- The nightly dream turns a day of runs into memory candidates, which wait for the same accept
  ([dreaming.md](dreaming.md)). The `open-memories-pr` code action then commits the accepted ones to
  the kit or the memories repository, as a pull request a person merges.
- `[kit]` names a git repository whose skills, instructions and memories every run gets
  ([factory.md](../reference/factory.md#kit)).

So run-time memory exists and is kept apart from skills, as Warp asks. Nothing edits a skill, an
agent or a workflow from evidence.

### Failure patterns

- `priory patterns find` groups failed, blocked, repaired and marked-wrong tasks by workflow, step
  and signature into patterns, each a run of `factory.pattern.matched` trace records
  ([patterns.md](../daemon/patterns.md)). The `dreaming` starter runs it each night.
- `priory patterns close`, `dismiss` and `capture` are person verbs. The `priory-person` guard
  refuses them inside a run, and a run's shell exits 2.
- Later slice 1 of [failure-patterns.md](failure-patterns.md) is the improver in its smallest form:
  a model step that reads a pattern's matches and opens a factory pull request labeled `benchmark`.
  It is not built.

### Benchmarks and scorers

- `priory bench capture` turns a past task into a case, and `priory bench replay` plays one case.
  `priory bench FILE --base REF --head REF --budget USD` compares two commits of the factory on a
  benchmark ([bench.md](../daemon/bench.md)).
- The primary scorer gives the only verdict: `better`, `worse`, `no clear difference`, or
  `too few cases` with fewer than 6 cases that did not tie. The other scorers are shown, not tested.
- `--post` sets the commit status `priory/benchmark` on the head: `success` when the comparison is
  complete and the primary scorer does not read `worse`. So `too few cases` and `no clear
  difference` pass today, and a secondary scorer that got worse does not count.
- The comparison runs only after a person answers a human step. `bench` is in the `priory-person`
  guard, so no run starts one.

### Judgements of a step

- The daemon appends a `factory.step.labeled` record when an event judges a task: `approved-clean`,
  `changes-requested`, `approval-rejected`, `closed-unmerged`, `red-after-merge` and `reverted`
  ([trace.md](../daemon/trace.md#outcome-labels)). `priory label TASK wrong --evidence URL` adds
  `marked-wrong` ([label.md](../reference/label.md)).
- R10.6, `priory report risk`, turns those labels into the share of tasks through each irreversible
  step that were judged wrong ([trace.md](../daemon/trace.md#risk)). That page forbids the estimate
  as an automatic approval, a reason for `autonomous`, or text in an agent's prompt.
- `priory report --workflow W` prints outcome counts and rates per step, and `--cost` prints tokens
  and cost ([trace.md](../daemon/trace.md#reports)).
- R10.9 lessons: a person's `OPTION: NOTE` answer at an approval step proposes a lesson for that
  step. It waits for a person's accept, and a `pre_review` judge reads accepted lessons before the
  next approval ask ([pre-review.md](pre-review.md)). Lessons from a pull request review are a
  later slice there.

### The pull request feedback the intake already reads

- The intake publishes `github.pull_request_review.submitted`, `github.pull_request.comment` and
  `github.pull_request_review_comment`, each with `author`, `actor`, `association`, `bot` and
  `commit` ([pull-requests.md](../intake/pull-requests.md#events)).
- A comment is `own` when the login `gh` runs as wrote it, and `agent` when it is `own` and holds
  the `<!-- agent-comment -->` marker ([routing.md](../daemon/routing.md#an-agents-own-comments)).
- A task owns the pull requests it opened, and their comments reach it
  ([routing.md](../daemon/routing.md#resources-what-a-task-owns)). The task's agent sorts each item
  of review feedback as `trivial`, `nothing-to-do` or `persons-call` in its result's `feedback`
  ([tools.md](../reference/tools.md#review-feedback)).

### Checks, drawing and irreversible steps

- `priory check` runs every rule on the factory, and the daemon runs the same rules before it
  accepts a reload ([reload.md](../daemon/reload.md)). `priory check --explain` lists each
  irreversible step with what approves it.
- `priory draw DIR WORKFLOW` prints a workflow as a Mermaid flowchart ([cli.md](../reference/cli.md#priory-draw)).
- `autonomous = "<reason>"` lets an irreversible step run without an approval
  ([workflows.md](../reference/workflows.md#irreversible-steps-and-their-gates)).
- The built-in code actions are `open-pr`, `open-issue`, `open-memories-pr`, `run` and
  `start-batch`. None merges a pull request. The tool guard refuses `gh-pr-merge` and
  `gh-pr-approve` to an `autonomous` step, and `priory check` refuses them in an `autonomous`
  step's `guard.allow` and in a workflow's ([guard.md](../daemon/guard.md)). So today no path
  merges a pull request without a person.

### How steps share state

Steps share state through four carriers, none of them declared on the graph:

- the task's worktree and branch, which every model step of the task works in;
- the brief: the task's request and event, which each step's prompt can name;
- the diff, which a gate scorer or a `pre_review` judge reads;
- the session, which a later step of the same agent resumes.

A step's result carries an outcome, a summary and evidence. The next step reads them as text. No
workflow declares typed fields that one step writes and another reads.

## The model

### The improver workflow

The improver is an ordinary workflow of the factory, started by a schedule trigger. It works on one
open pattern per task.

```toml
# triggers/improve.toml
source = "schedule"
repo = "owner/factory"
at = "03:30"
workflow = "improve"
```

```toml
# workflows/improve.toml
start = "evidence"

[[steps]]
id = "evidence"
decides = "code"
action = "improver-evidence"      # new: writes evidence.json, and chooses one pattern
effect = "read"
next = { found = "capture", nothing = "done" }

[[steps]]
id = "capture"
decides = "code"
action = "capture-pattern"        # new: captures the chosen pattern's tasks as cases
effect = "reversible"
next = { captured = "propose", too-few = "done" }

[[steps]]
id = "propose"
decides = "model"
agent = "improver"
prompt = "Read evidence.json. Commit one small edit that would end the pattern, or say none."
effect = "reversible"
gate = { proposed = ["one-change", "protected-paths"] }
next = { proposed = "open-pr", none = "done" }

[[steps]]
id = "open-pr"
decides = "code"
action = "open-pr"
effect = "irreversible"
autonomous = "it opens a pull request on the factory, which merges only on a bench verdict"
next = { opened = "bench", failed = "stop" }

[[steps]]
id = "bench"
decides = "code"
action = "bench-pattern"          # new: compares base and head on the pattern's corpus
effect = "reversible"
next = { passed = "merge", failed = "stop" }

[[steps]]
id = "merge"
decides = "code"
action = "merge-pr"               # new
effect = "irreversible"
autonomous = "it merges one factory edit whose bench verdict is bound to the merged commit"
next = { merged = "watch", refused = "stop" }

[[steps]]
id = "watch"
after = "merged"
decides = "code"
action = "improver-watch"         # new: reverts or closes at the end of the window
effect = "irreversible"
autonomous = "it only reverts the improver's own merge, or closes its pattern"
next = { kept = "done", reverted = "done" }
```

1. **Evidence**, a code step. It picks the open pattern with the most tasks that no improver task
   holds, and writes `evidence.json` in the worktree:
   - the pattern's matches, with each task's reason, result summary and evidence links;
   - the step's comment verdicts (see [Feedback with no extra effort](#feedback-with-no-extra-effort));
   - the step's lessons, accepted and pending;
   - the step's labels and outcome rates over 30 days, and its median cost, time to merge and
     tokens, from the same records as `priory report` and `priory report --cost`;
   - the improver's own record on this step: past edits, their pattern and whether it reopened
     (see [Measuring the improver](#measuring-the-improver)).

   It never writes the R10.6 estimate there, which [trace.md](../daemon/trace.md#what-the-estimate-must-never-do) keeps out
   of every prompt. It costs no model.
2. **Capture**, a code step: the pattern's tasks become cases (see [A narrow path for the person
   verbs](#a-narrow-path-for-the-person-verbs)).
3. **Propose**, a model step. The `improver` agent reads `evidence.json` and the factory's files,
   and commits one edit on a branch. Its result names the edit's kind and the pattern it targets.
   `none` ends the task when no edit is clearly better than nothing.
4. **Open**: the existing `open-pr` action, on the factory's repository, labeled `improver`.
5. **Bench**, a code step: the comparison on the pattern's corpus, as a scorer gate on the merge.
6. **Merge**: the new `merge-pr` action (see [The merge](#the-merge)).
7. **Watch**, a step after the merge: the task stays through the revert window, then reverts or
   closes (see [Automatic revert](#automatic-revert)).

### Edits it may propose

| Kind | What changes | Example |
| ---- | ------------ | ------- |
| `skill` | One skill's `SKILL.md` or a file beside it | add a check the agent kept missing |
| `agent` | One agent's `agent.md` body | reword the instruction a pattern points at |
| `prompt` | One step's prompt | name the file the step must read first |
| `gate` | Add an existing scorer to a step's `gate`, or insert a human step with no `approves` | the `tests` scorer before `passed` |
| `split` | Split one step into two, with an outcome between them | plan, then implement |
| `route` | Send one outcome to another step | `blocked` goes to `repair` instead of `stop` |
| `model` | Change one step's agent model or effort | `high` effort on `review` |

Every edit must pass `priory check`, which the `protected-paths` gate runs on the head. A graph edit
carries only the routing edits it needs: a split adds one step and its edges, and moves no other
outcome.

### A narrow path for the person verbs

The improver needs to capture cases, run a comparison and close a pattern. All three are person
verbs today, and a comparison waits for a person's answer. Opening them to the improver's agent
would open them to every agent that can reach a shell.

So the improver never calls them. Three new code actions run them, and the daemon is their caller,
not a model:

| Action | What it runs | Bound to |
| ------ | ------------ | -------- |
| `capture-pattern` | `priory patterns capture` into the daemon's state folder, outside every branch, and stores the corpus's digest on the task | the pattern id that the `evidence` step chose, stored on the task |
| `bench-pattern` | `priory bench` on the pattern's corpus, `--base` the target branch's tip, `--head` the pull request's head once it contains that tip, `--post` | the task's pull request, its head commit, the base commit, the corpus digest, and the budget in the workflow file |
| `close-pattern`, inside `improver-watch` | `priory patterns close` | the pattern the merged edit targeted, after the revert window |

`priory check` accepts these actions only in a workflow that `[improver]` in `factory.toml` names.
The `priory-person` guard stays as it is: no agent's call can run them, and `priory patterns`
inside a run's shell still exits 2. Each action's trace record names the task, so a person sees
which improver task closed which pattern.

```toml
# factory.toml
[improver]
workflow = "improve"
repo = "owner/factory"        # the only repository merge-pr may merge in
merges_per_day = 2
comparisons_per_day = 2
revert_window = "7d"
min_cases = 6
budget = 20                   # dollars per comparison
```

## Feedback with no extra effort

A person who reviews a pull request that a Priory task opened already says what was wrong, with the
reason. This section turns that comment into a judgement of the step that produced the change.

### Which comments count

A comment, review or review thread comment counts when all of these hold:

- its pull request belongs to a task, as [routing.md](../daemon/routing.md#resources-what-a-task-owns)
  defines;
- it is not `agent` and not `bot`;
- its `association` is `OWNER`, `MEMBER` or `COLLABORATOR`, the same write-access rule the comment
  triggers use.

An `own` comment without the marker counts: it is the person's direction.

### Verdict or discussion

Code decides, from what the task already records, so it costs nothing and is the same tomorrow:

| The comment | Class |
| ----------- | ----- |
| A review that requests changes | verdict: the step's work was wrong. `changes-requested` already labels it |
| An item the agent sorted as `trivial` and fixed | verdict: the person corrected the work |
| An item sorted as `persons-call`, whose ask the person answered with an option that changes the work | verdict |
| An item sorted as `nothing-to-do`, or a `persons-call` answered with no change | discussion |
| A comment no run sorted, such as one on a merged pull request | discussion, unless it is a review that requests changes |

A verdict appends a `factory.step.labeled` record with label `commented-wrong`, `evidence` the
comment's URL, `happened` the comment's time, and a new field `reason`, the comment's first 500
characters. A model classifier would catch more, but it moves with the model and costs a call per
comment (see open question 2).

### Which step it judges

1. The comment's `commit` names the head it was written on.
2. The label judges the last model step of the task whose result named that commit, or one of its
   ancestors on the branch.
3. Without a `commit`, it judges the step that graded the task, as the other labels do.

So a comment on the code judges `implement`, and a comment on the plan's text in the pull request
body judges the step that wrote that body, when its result named the commit.

### Into patterns

`priory patterns find` reads `commented-wrong` as it reads `marked-wrong`. Its signature is the
fixed text `commented wrong by a person`, since free text would make each comment its own pattern.
So a step that drew corrective comments on 3 tasks is one pattern of 3, and the improver reads each
comment's `reason` in the evidence.

### Into lessons

A lesson belongs to an approval step and needs a person's accept. A verdict comment proposes a
lesson for the approval step that approved the judged step, when one did, as later slice 1 of
[pre-review.md](pre-review.md) plans. It waits for the existing accept. The improver never accepts
a lesson and never writes a memory: it edits files that change deliberately, and lessons and
memories stay run-time data.

### A wrong comment

A person withdraws a verdict with `priory label TASK commented-wrong --clear`, which appends
`factory.step.unlabeled` as `--clear` does today. `find` then drops that match. An edit already
merged on a wrong comment stays under the revert rail, which reads outcomes, not comments.

## The rails for an automatic merge

### Protected paths

The improver may never change these. A gate scorer, `protected-paths`, refuses a result whose diff
touches one, and `priory check` refuses a `merge-pr` whose workflow is not the one `[improver]`
names:

- the improver's own workflow, its trigger, its agent and their skills;
- `factory.toml`, which holds `[improver]`, `[caps]`, `[guard]`, the `gate` and `pre_review`;
- every `autonomous`, `approves` and `guard` key, in any workflow;
- every human step that approves an irreversible step: the edit may add one, never remove or
  reroute around one;
- `scorers/` and `benchmarks/`, which the improver is judged by. The corpus `capture-pattern`
  wrote is in no branch: both sides of the comparison read it from the state folder, by its
  digest, so the candidate's diff never carries it;
- `prices.toml` and `runners/`;
- the sealed slice's folder and its salt, which `priory cases seal` writes outside every checkout.
  No sandbox's `read` or `write` may name them, so a jailed agent cannot read them.

The scorer compares the head's parsed factory with the base's, not the text, so a reformatted file
that keeps every protected key passes and a moved key does not.

### One change per pull request

The `one-change` gate scorer parses both factories and counts behavioural changes: a changed file
under `skills/`, a changed agent body, a changed prompt, or one graph edit. More than one refuses
the result. A graph edit may carry the edges it needs, and no other.

### The merge verdict

The verdict is bound to the exact commit merged.

- **Corpus.** The pattern's captured tasks, plus the 10 newest captured cases of the same workflow
  that ended well, so an edit that fixes the pattern and breaks the step's common case fails.
- **Minimum.** `min_cases` cases that did not tie, 6 by default, the least that the sign test can
  call. Fewer is `too few cases`, which never merges. The task ends with a report, and the pattern
  stays open for a person.
- **Primary scorer.** It must read `better`. `no clear difference` does not merge.
- **Errors.** Any `error` of a `command` scorer on the head side, or an `Incomplete` table, blocks
  the merge.
- **Secondary scorers.** None may lose more cases than it wins. They get no test, so this is a
  floor, not a verdict.
- **Binding.** The comparison covers the tree that merges. `bench-pattern` runs only when the
  head contains the target branch's tip, so the squash merge's tree is the head's tree. It sets the
  status `priory/improver` on the head commit with the table's digest, the base commit and the
  corpus digest. `merge-pr` merges only when that status is `success` on the pull request's current
  head and the target branch's tip is still that base commit. It passes the head to
  `gh pr merge --match-head-commit`, so a push after the comparison makes the merge fail. A move of
  the target branch voids the verdict: the task brings the branch up to date and compares again,
  within its budget.

### The merge

`merge-pr` is a new built-in code action. Its effect:

1. It reads the task's pull request, which must be on `[improver] repo`, opened by this task, and
   labeled `improver`.
2. It checks `priory/improver` is `success` on the head, that the target branch's tip is the
   status's base commit, and that the base's required checks passed.
3. It checks the daily cap.
4. It squash-merges with `--match-head-commit`, and appends a `factory.pr.merged` trace record with
   the task, the pattern, the edit's kind, the head, the merge commit and the table's digest.

Its outcomes are `merged`, `refused` with the failed check, and `conflict`. `priory check` refuses
`merge-pr` without `autonomous` or an approving human step, as for any irreversible step. The tool
guard's rule stays: no agent's `gh pr merge` runs without a person's approval. The daemon makes
this merge, from a workflow file that a person reviewed.

### Automatic revert

For `revert_window` after the merge, 7 days by default, the task stays in `watch`. The `watch` step opens
and merges a revert pull request when:

- the targeted pattern gets a new match after the merge, which reopens it; or
- the edited step's `changes-requested`, `approval-rejected`, `reverted` or `commented-wrong` rate
  over its tasks since the merge is higher than over the 30 days before, by more than the
  [sign test](../daemon/bench.md#the-verdict) can call with its trials.

`improver-watch` merges a revert itself, never through `merge-pr`, so a revert needs no bench
status. It reads the `factory.pr.merged` record of this task, opens a pull request whose only
commit is `git revert` of that merge commit, and merges it only when its diff is the exact inverse
of the recorded merge and the base's required checks passed. A conflict leaves the pull request
open for a person. A revert does not count against the cap. When other changes merged after this
one, the reverted factory is not a configuration any comparison tested: the revert undoes this edit
only. With neither by the end of the window, it closes the pattern as `close-pattern` does.

### Rate limit

`merges_per_day`, 2 by default, caps the improver's merges per factory per UTC day.
`comparisons_per_day`, 2 by default, caps its comparisons, which spend whether or not they merge.
At most one improver task is active per step: the `evidence` step skips a step that an improver task targets
until that task ends, which is after its watch window, not when its pull request merges.

### Audit trail

Every action appends a trace record: the evidence digest, the capture, the comparison table, the
merge, the revert and the close. `priory report --workflow improve` shows the improver's own rates.
The desk shows a `report` row per merge and per revert, which a person may read and need not
answer.

## Measuring the improver

Each merged edit has one question: did it close its pattern?

- **Kept.** The window ended with no revert, and the pattern closed.
- **Reverted.** A trigger reverted it.
- **Reopened later.** The pattern matched again after the close.

Each ending appends a `factory.improver.judged` record with the edit's kind, its step, its pattern
and the ending. `priory report --workflow improve` counts them by kind. The `evidence` step puts the
step's past improver endings in `evidence.json`, so the next proposal sees that, for example, two
prompt edits on `implement` were reverted and a gate held.

## Graph engineering slices

These slices are a separate proposal. No improver slice depends on them, and each ships on its own.

1. **Edge rates on `priory draw`.** `priory draw --since 30d` labels each edge with how many tasks
   took it and the share of them later labeled wrong, from `factory.step.ended` and
   `factory.step.labeled`. The improver reads the same numbers as `edges` in `evidence.json`. It
   shows where a reroute or a gate would pay.
2. **A `decides = "workflow"` step.** The step starts a child task on another workflow, with the
   parent's worktree and brief, and takes the child's end, its last step's outcome, as its own
   outcome. A shared sub-graph, such as `review-and-fix`, then lives in one file, and an improver
   edit of it reaches every parent. `priory check` refuses a cycle of workflow steps.
3. **Typed shared state.** Recommendation: keep it out. A declared `state = { plan = "string" }`
   on a workflow would let `priory check` prove that each read follows a write, and give the
   improver a typed edge to reason about. It also adds a schema to every workflow, a migration for
   running tasks, and a second place for facts the worktree and the result already carry. No
   pattern so far came from a step that missed a value. Revisit when one does.

## Failure modes

- **An edit that games the scorers.** The scorers and the corpus are protected paths. The primary
  scorer reads the result and the diff the replay produced, not the edit. The corpus carries common
  cases, so an edit that makes the agent stop early fails them. A stop counts as not passed.
- **Two improver pull requests on one step.** The `evidence` step holds at most one per step. A
  second pattern on the same step waits for the first one's window to end.
- **A revert loop.** A reverted edit's kind and text are in the next evidence. After 2 reverts on a
  step within 30 days, the `evidence` step skips that step and posts a report for a person.
- **An edit that breaks a running task mid-flight.** A reload makes the new workflow live at the
  next tick, for every task. A removed or renamed step would strand a task that sits on it. So the
  `protected-paths` gate also refuses an edit that removes or renames a step that any active task
  is on, and a split keeps the old step's id on its first half.
- **The improver's cost.** The `evidence` and `capture` steps cost no model. The `propose` step is
  one run, with a spend cap in `[caps]`. A comparison costs at most `[improver] budget`, and runs only
  when the gates passed. A comparison that fails spends without merging, so `merges_per_day` does
  not bound it. `[improver] comparisons_per_day`, 2 by default, does: at a $20 budget, at most $40
  a day on comparisons, plus the proposals that ended `none` or failed a gate.

## Open questions

1. **Should the improver target the kit or the factory?** Skills live in both. Recommendation: the
   factory first. Its `repo` is one place to guard, and the kit is shared with a person's own
   sessions.
2. **Should a model classify comments?** It would catch a verdict in a comment no run sorted.
   Recommendation: no, as for pattern signatures. Code reuses the agent's existing sort, and a
   model can come later if `discussion` hides verdicts in practice.
3. **Should the improver read the R10.6 estimate?** It would point at the riskiest step.
   Recommendation: no. [trace.md](../daemon/trace.md#what-the-estimate-must-never-do) keeps the estimate out of prompts. The
   raw label counts carry the same signal without a number that reads as a grade.
4. **Should `no clear difference` merge for a pattern of failures that the head no longer hits?**
   Recommendation: no. A larger corpus or more runs gives the verdict; a merge on no verdict is a
   guess.
5. **Should a person be able to veto during the window?** Recommendation: yes, with no new verb. A
   person's revert of the merge labels it `reverted`, and the improver's record counts it.
6. **Should the improver work across workflows?** Recommendation: no, as patterns do not. Its edit
   lands in one workflow's step or agent.

## Slices

Smallest first. Each is useful alone.

1. **Comment verdicts.** Built. Code: the `commented-wrong` label, its attribution, `find`
   reading it, and `priory label --clear` for it. Tests: each row of the class table, attribution by
   `commit`, the author filter, a withdrawn verdict. Rollback: revert the commit; the records stay
   and nothing reads them.
2. **Edge rates on `priory draw`.** Built. Code only. Tests: counts and wrong shares on a
   fixture trace. Rollback: revert.
3. **The evidence step.** Built. Code: `improver-evidence`. Factory files: the trigger, a
   workflow that stops after `evidence` and posts it as a report. Tests: pattern choice, one
   improver per step, no R10.6 number in the file. Rollback: delete the trigger.
4. **The proposal, merged by a person.** Not built. Factory files: the `improver` agent and its
   `propose` and `open` steps, with a human step that approves `open`. Code: the `one-change` and
   `protected-paths` gate scorers. Tests: each protected path refused, two changes refused, a split
   that keeps its id passes. Rollback: delete the workflow.
5. **The comparison by the daemon.** Not built. Code: `capture-pattern`, `bench-pattern`,
   `[improver]`, the stricter verdict and `priory/improver`. Tests: each verdict rule, the binding
   to the head, the guard still refusing an agent's call. Rollback: remove `[improver]`;
   `priory check` then refuses the actions.
6. **The automatic merge.** Not built. Code: `merge-pr`, the cap, the audit records. Factory files:
   `merge` with `autonomous`. Tests: a refused merge for each failed check, a push after the
   comparison, the cap. Rollback: set `merges_per_day = 0`, or replace `autonomous` with a human
   step.
7. **Revert and measure.** Not built. Code: the watch window, the revert, `close-pattern`,
   `factory.improver.judged`. Tests: a reopened pattern reverts, a worse rate reverts, a revert
   whose diff is not the exact inverse is refused, a clean window closes. Rollback: revert; open
   pull requests stay for a person.
