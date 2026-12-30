# Comment verdicts, edge rates and the weakest step

A person who reviews a pull request that a task opened already says what was wrong, with the
reason. This page explains how Priory turns such a comment into a judgement of the step that did
the work, how `priory draw --since` shows how often each way out of a step is taken and judged
wrong, and how `priory improve evidence` names a workflow's weakest step. The design note,
[self-improving-workflows.md](../design/self-improving-workflows.md), says why. Nothing here
changes the factory: a person reads the report and decides.

## Comment verdicts

A factory turns comment verdicts on with `[patterns] comments = true` in `factory.toml`
([factory.md](../reference/factory.md)). Without it, no comment judges a step.

### Which comments count

A review, pull request comment or review thread comment counts when all of these hold:

- its pull request belongs to a task, as [routing.md](routing.md#resources-what-a-task-owns) defines;
- it is not an agent's: its event is not `agent`;
- it is not a bot's: neither its `actor` nor its `author` ends with `[bot]`;
- its `association` is `OWNER`, `MEMBER` or `COLLABORATOR`.

The person's own comment without the agent marker counts: it is their direction.

### Verdict or discussion

Code decides, from what the task already records, so a verdict costs no model call:

| The comment | Class |
| ----------- | ----- |
| A review that requests changes | verdict |
| An item the agent sorted `trivial` in its result | verdict: the agent fixed it |
| An item sorted `persons-call`, when the first result after the person's answer names another commit than the comment's | verdict: the answer changed the work |
| The person's own comment, when the first result after it names another commit than the comment's | verdict |
| An item sorted `nothing-to-do`, or a `persons-call` whose next result kept the commit | discussion |
| A comment no run sorted | discussion, unless it is a review that requests changes |

A verdict appends a `factory.step.labeled` record with label `commented-wrong`, `evidence` the
comment's URL, `happened` the comment's time and `reason` its first 500 characters, with credential
shapes redacted ([trace-schema.md](../trace-schema.md#factorysteplabeled)). The same comment gives
one record. The `reason` is text a person wrote. Priory shows it to people, and quotes it as
`untrusted_reason` in the evidence, but never puts it in an agent's prompt as an instruction.

### Which step it judges

1. The comment's commit is a review's `commit`, else the head its pull request had when the comment
   arrived.
2. The verdict judges the model step whose result named that commit, the last one when several did.
   Its `judged_by` is `commit`.
3. When no result named it, the verdict judges the last model step whose result named a commit
   before the comment. Its `judged_by` is `earlier-commit`.
4. Without either, it judges the step that graded the task, as the other labels do. Its
   `judged_by` is `grade`.

So a comment on the code judges `implement`, and a comment on a plan judges the plan step, when its
result named the commit.

### Into patterns, and withdrawing one

`priory patterns find` reads `commented-wrong` as it reads `marked-wrong`, with the fixed text
`commented wrong by a person`, since a comment's own words would make each comment its own
pattern ([patterns.md](patterns.md)). So a step that drew corrective comments on 3 tasks is one
pattern of 3.

A person withdraws a task's verdicts with `priory label TASK commented-wrong --clear`
([label.md](../reference/label.md)). `find`, the edge rates and the evidence then drop them.

## Edge rates

`priory draw DIR WORKFLOW --since 30d` labels each edge with the tasks that took it in the window,
and the share of them that a label after that step end judged wrong
([cli.md](../reference/cli.md#priory-draw)). A wrong label is `changes-requested`,
`closed-unmerged`, `approval-rejected`, `red-after-merge`, `reverted`, `marked-wrong` or
`commented-wrong`, unless a `--clear` withdrew it. An edge no task took says `no task`. Without
`--since`, `draw` prints what it always printed, and reads no state.

```text
    n1 -->|"passed<br/>41 tasks, 12% wrong"| done
```

## The evidence step

`priory improve evidence --workflow WORKFLOW` reads the last 30 days, or `--since`, and names the
step whose wrong tasks luck explains least. It counts a label at the step its `step_event`
names, so a verdict counts against the step that wrote the commented commit.

1. It skips a step that an active improver task holds: one whose `--task` recorded
   `factory.improver.evidence` for it ([trace-schema.md](../trace-schema.md#factoryimproverevidence)).
2. A step needs 6 tasks in the window, the fewest the sign test can call, and one task judged
   wrong. With none, it says `too few runs` and names no step.
3. For each step that has the tasks, it takes the chance that the workflow's wrong tasks, spread
   at random over its steps' tasks, give that step as many wrong tasks or more. It multiplies that
   chance by the number of steps it chose from, since the worst of many steps looks bad by luck
   more often than one step does. It names the step with the smallest chance.
4. Under 0.05, with 3 or more wrong tasks at the step, the confidence is `high`. Under 0.2 it is
   `medium`. Otherwise it says no step stands out, and names none.
5. For the named step, it lists each run judged wrong there, with its labels, their evidence, the
   outcomes it took out of the step, and the failure patterns it matched. It then counts what the
   runs share.

It prints a report in the shape `priory report put` stores ([reports.md](reports.md)), and `--out`
writes the same evidence as JSON. It never reads the `priory report risk` estimate, which
[trace.md](trace.md#what-the-estimate-must-never-do) keeps out of every prompt.

A factory runs it on a schedule with a code step, as `examples/improver` does:

```toml
[[steps]]
id = "evidence"
decides = "code"
action = "run"
run = "priory improve evidence --workflow implement --task \"$PRIORY_TASK\" | priory report put \"$PRIORY_TASK\" -"
effect = "read"
next = { ok = "done", failed = "stop" }
```

`priory improve` with `--task` is a person verb inside a run, so no agent holds a step.
