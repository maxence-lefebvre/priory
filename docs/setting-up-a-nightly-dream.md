# How to set up a nightly dream

This guide shows how to have the factory propose memories each night from what its tasks
concluded and what people answered, and how to review them the next morning. A dream changes
nothing outside Priory's state: it writes only memory candidates, and no other task gets one until
you accept it.

## Before you start

- A factory that already runs tasks.
- `claude` signed in on the runner.
- A repository you use as the factory's [kit](daemon/skills.md#a-kit-repository).
- What the starter's [README](../examples/dreaming/README.md#what-it-needs) lists under What it
  needs, such as `gh` with push access to the kit.
- A clone of this repository: the commands below copy from its `examples/` folder.
- Optionally, the design note [dreaming.md](design/dreaming.md), which says why each guard is there.

## 1. Copy the starter's files

The [`dreaming`](../examples/dreaming/README.md) starter holds the whole feature. Copy its files
into your factory:

```sh
cp -r examples/dreaming/agents/dreamer my-factory/agents/
cp examples/dreaming/workflows/*.toml my-factory/workflows/
cp examples/dreaming/triggers/*.toml my-factory/triggers/
```

Replace `owner/abbey` in every trigger with your kit's GitHub owner and name. When your factory has
no `[kit]` yet, add the one from the starter's `factory.toml`.

## 2. Price the dreamer's model

The dream step's `budget = "1.00"` needs `prices.toml`, keyed by the full model name the transcript
gives, such as `claude-sonnet-5-5`. Copy the starter's file, or add its entry to yours:

```sh
cp examples/dreaming/prices.toml my-factory/
```

A turn whose model has no price fails the task with `cost is unknown`. Step 7 checks the name after
the first night.

## 3. Check the factory

```sh
priory check my-factory
```

It refuses a `budget` without `prices.toml`, and an amount that is not above zero.

## 4. Preview what the dream reads

The dream runs at 03:00. You need not wait for it to see what it will read:

```sh
priory recap --since 24h
```

The output lists the day's results, answers, what people said, failed or blocked tasks and each
step's tokens, with each credential shape replaced by `[redacted]`. It ends with the count of
records it left out when the day is over `--max-bytes`.

The dream workflow's first step runs `priory recap --outcome`. It prints `empty` when the day holds
no result, answer, person's line or failed task, and the task then ends without starting the agent.
Run it to see what tonight's step would decide:

```sh
priory recap --outcome
```

## 5. Review the candidates in the morning

The desk shows one `memories` row while a candidate waits. Open `/menu/memories` in the web view, or list
them on the command line:

```sh
priory memories my-factory
priory memories accept my-factory <candidate>
priory memories drop my-factory <candidate>
```

Read each candidate's full text beside the text it replaces. Drop anything that holds a value
rather than a rule, or that repeats an instruction from an issue. The next night's recap names the
candidates you dropped, and `remember` refuses the same text again.

At 06:00, the `memories` workflow opens a pull request on the kit with the memories you accepted.
Merge it to keep them in git.

## 6. Read the failure patterns

The starter's `patterns` workflow runs `priory patterns find` at 02:45. When two or more tasks
stopped at one step for the same reason, the desk shows a `pattern` row. Read it, then close or
dismiss it:

```sh
priory patterns show <id>
priory patterns close my-factory <id>      # once a fix merged
priory patterns dismiss my-factory <id>    # when it is no pattern
```

To check a fix before it merges, capture the pattern's tasks and compare the fix on them, as
[patterns.md](daemon/patterns.md#capturing-a-patterns-tasks) describes.

## 7. Check the first night worked

The morning after the first night, check the model name the dream priced:

```sh
priory costs --by model
```

It lists the dreamer's model with its cost. A dream task that failed with `cost is unknown` means
`prices.toml` lacks that model's full name: fix it as in step 2.

While a candidate waits, `priory desk` shows one `memories` row. After 06:00, the kit has a pull
request from the `memories` workflow when you accepted a memory.

## Limits

- The dream reads the state file of the runner that runs it. In a factory of several runners, it
  covers that runner's tasks.
- The budget is checked inside a turn at most once a minute, so a turn can pass it by up to a
  minute of spending. The step's `timeout` bounds that turn.
- "At most 5" is in the prompt only. A model can write more.
