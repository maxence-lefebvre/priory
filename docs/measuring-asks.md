# How to measure which asks a person could be spared

This guide shows how to export every ask a state database recorded, hold out the newest ones, and
score the answers Priory could already give against the ones a person gave. Run it before you
change what asks, or what answers them, so the change has a baseline. The script changes nothing:
it opens the database read only, and it prints counts only.

## Before you start

- Python 3.9 or later. The script uses its standard library only.
- A state database: `$PRIORY_DB`, or a copy that `sqlite3 "$PRIORY_DB" ".backup asks-copy.db"` made.
- A private folder outside every git worktree, such as `~/private/asks`. Ask text is work text:
  the export refuses a folder inside a worktree, and writes its files readable by you alone.

## 1. Export the asks

```sh
python3 scripts/asks/asks.py export asks-copy.db ~/private/asks
```

It writes `asks.jsonl`, one line per ask revision. Each line holds the question, options and
recommendation, the answer, and the class of who answered: `serve`, `cli`, `person`, `auto`,
`autopilot`, `lead` or `session`. It also holds the refused answers, the withdrawal reason, the
stated confidence, the task's `auto_answer` level, and whether the ask runs a command, asks for a
review or sits at a step only a person may decide. It prints how many of each it wrote.

## 2. Hold out the newest asks

Do this before anyone reads the export:

```sh
python3 scripts/asks/asks.py split ~/private/asks
```

It moves the newest 20% of asks, or the newest 2 weeks if that holds more, to `held-out/`, and the
rest to `train/`. An ask goes with every other ask of its task, so no task's asks are on both
sides. It prints the cut and the counts on each side.

A folder only hides the held-out set from other accounts. Every process that runs as your user can
read it, agents included. Keep it under another account to really seal it.

## 3. Score the baselines

```sh
python3 scripts/asks/asks.py grade ~/private/asks/held-out
```

It scores the revisions a person answered that had a recommendation, three ways:

- `always_recommend` takes the recommendation every time.
- `auto_high` and `auto_medium` take it where `auto_answer` at that level would, by the same rules
  the daemon applies: an agent's ask stated at that confidence or above, with no command and no
  review, at a step that a person need not decide, whose recommendation is not the person's own act.

A miss is an answered ask whose recorded answer differs from the recommendation. A free-text answer
counts as a miss. `coverage_at_zero_misses` is the share answered when nothing was missed, else 0.
Score the held-out set a few times only, and keep each run's output: every run tells you more about
its answers.

## 4. Find the asks only a person should answer

```sh
python3 scripts/asks/asks.py kept ~/private/asks/train --list
```

It counts the asks about a merge, infrastructure, production, a new dependency, a destructive
action, a message to other people, or a red plan, that today's rules would let an automatic answer,
autopilot or a lead take. The kinds are found by keywords, so read the list. `--list` writes each
one's ask, revision, kinds and rules to `kept.jsonl`, with no text.

## 5. Count what reaches a person

```sh
python3 scripts/asks/asks.py report asks-copy.db --since 14
```

It prints, for the asks created in the window, how many reached a person, the merged pull requests,
the asks per merge, a person's answers per week by ask kind, and `still_reach_per_100`. That last
figure is how many of 100 asks would still reach a person if every ask they answered as recommended,
outside the kinds of step 4, were answered for them. `--until` ends the window at an instant other
than now.

See [How auto answers work](daemon/waits.md) for the rules the baselines follow, and
`priory report attention` in the [command reference](reference/cli.md) for the person-minutes
behind each act.
