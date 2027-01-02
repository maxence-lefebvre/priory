# Following a long migration from the Runbooks page

A migration moves a few hundred pieces of a codebase, such as 256 operations, from one framework to
another. It runs for weeks, in about ten groups, with ten agents on two runners and many pull
requests, some of them in stacks. The person who leads it opens Priory on a phone and asks "where
are we?", and today someone counts by hand to answer. A hand count drifts within a day, and a quick
regex version missed 5 of 256.

This note designs a count that the migration's own script gives, where the page shows it, how
the agents' work joins each group, how the page says when the count is old or wrong, and how it
works out an end date. It changes the Runbooks page of [cockpit-patterns.md](cockpit-patterns.md)
and the [standalone runbook](../daemon/runbooks.md), and reuses the Numbers and Chart blocks of
[Reports](../../DESIGN.md#reports). Fixes to runbook drafts and a command for pull request steps
are a separate task.

Status: slices 1 and 4 are on `main`. [counts.md](../daemon/counts.md) describes what it built.

## The question the page answers

The person opens the page with one question: "where are we?". The next one, asked when the first
answer looks slow, is "what is stuck?". The page answers them in that order, so it puts four things
first, each on one line on a phone:

1. **The count**: "131 of 255 operations merged", with what is in a pull request, what is left and
   what is set aside under it.
2. **When it was counted**: "Counted at 14:05 on main 3f2a1c9, 12 min ago."
3. **The end date**: "Done between 5 and 18 Feb at this pace.", or why there is none.
4. **The groups**, stuck ones and the person's turn first.

The migration's lead proposed four parts. The design keeps all four and changes their order and
weight:

| Proposed | Here | Why |
| -------- | ---- | --- |
| Groups, each with its own count | Fourth, as rows under the total | The total answers the question. A group matters once it is stuck or waits on the person, so those rows sort first |
| A count from the migration's script | First, with its time and commit | A number with no time is not an answer: the time says whether to trust it |
| Who works on each group | Inside each group's row, one line | Ten groups of task keys would bury the count on a phone. The row says what blocks it, and the group's panel lists every task |
| The pace, and an end date | Third, as one sentence, with its chart lower down | The date answers "when". The chart explains the date, so it sits under the groups |

## Where it lives

The count belongs to a **standalone runbook**, such as `runbook:framework-move`, on the Runbooks
page. There is no view of a batch for it:

- A factory of several runners refuses batches
  ([batches.md](../daemon/batches.md#a-batchs-life)), and this migration runs on two runners.
- A standalone runbook is already folded by every runner and view-only machine, has one holder, and
  watches its pull requests. The count needs all three.
- A batch's runbook draws on the same page, so a later slice can give a batch's runbook a count
  with no other change.

The runbook keeps its steps, gates and notes, such as "Backfill order numbers before the Orders
group merges". The count sits between the header and the steps. A runbook with no count looks as
it does today.

## How work joins a group

Nothing in the code says which group an operation belongs to. The script knows, and Priory does
not guess:

| Part | Who decides | How |
| ---- | ----------- | --- |
| Which group an operation still to port is in | The migration's lead | A small map in the migration's repository, written once. The script reads it |
| Which group a pull request is in | The script | A pull request names its issue, and each group has one issue. The script puts each pull request it counts in that issue's group |
| Which tasks work on a group | Priory | A task whose key or issue is the group's issue, or that owns a pull request the script put in the group. This is the same join the task page uses for its pull requests |
| Another runner's task | Priory | From its post on the log, as Work shows [another runner's task](../../DESIGN.md#another-runners-task) |

An operation that no group claims goes in a group called `unknown`. The page always shows it as
the last row, "No group", with its count, so a gap in the map shows. Today the map covers every
operation left and the row reads 0, in `--text-3`. Once it holds one, it reads like any other
group.

## The count script

A count script is a program. It reads the repository and prints the count as JSON. Priory never
computes the count itself: the migration owns what "done" means, and each migration brings its own
script and its own unit.

### Where it is named

The script is named in one place: a file `counts/<slug>.toml` in the factory folder, whose file
name is the runbook's slug. It takes the rules of a trigger's [`pre` and `post`
scripts](intake-scripts.md#rules-both-scripts-share).

```toml
# counts/framework-move.toml
repo = "acme/api"
argv = ["scripts/count-framework-move"]
unit = "operation"
units = "operations"
every = "15m"
timeout = "120s"
env = ["GH_TOKEN"]
```

| Key | Rule |
| --- | ---- |
| `repo` | The repository the script reads, as `owner/name` |
| `argv` | An array. `argv[0]` is an executable file inside the factory folder. Priory execs it with no shell. `priory check` refuses a path that leaves the folder |
| `unit`, `units` | The unit's singular and plural, at most 32 bytes each, such as `route` and `routes` for another migration. The page never says "items" |
| `every` | The longest time between two counts, from 5 minutes to 24 hours, 15 minutes by default |
| `timeout` | 120 seconds by default. `priory check` refuses more than 10 minutes |
| `env` | The names of variables the script needs, copied from the daemon's environment |

No run, runbook message, pull request or webhook can name a script. A `priory.runbook.*` message
has no field for one, and the count file binds a script to a slug only in the factory. A run that
opens a runbook with that slug starts nothing new: the factory's script was going to count anyway.
The script runs only while a runbook of that slug is open.

### Who runs it, where and when

The runbook's [holder](../daemon/runbooks.md#the-holder) runs the script, so each count runs once
for the whole factory.

- **Where**: in a worktree of `repo` that the holder keeps for this count, under its state folder.
  Before each run, Priory fetches the repository and checks out its default branch's head, with no
  local changes. The worktree stays between runs, so the repository's installed packages stay
  installed. The script installs them when they are missing or stale, within its timeout.
- **Input on stdin**: JSON with `repo`, the `commit` checked out, and `pull_requests`, the
  repository's open pull requests that the inbox holds, each with its number, base branch, head
  branch and head commit. The script may use that list and skip listing pull requests itself, or
  list them again. No title or body is passed.
- **When**: on a merge into the default branch, on a push to a pull request the last count
  listed, and `every` after the last count. Never on a page load: the page only reads the last
  count.
- **One at a time**: a trigger that comes during a run queues one more run after it, and no more.
  Two counts start at least 60 seconds apart.
- **Cost**: the lead's script takes 38 seconds, nearly all of it `git fetch` and listing pull
  requests. At one count every 15 minutes and about 20 merges a day, that is at most about 116 runs
  and 73 minutes of one core a day on the holder.

### What it prints

The script prints one JSON object on stdout, at most 64 KiB, and exits 0.

```json
{
  "version": 1,
  "total": 256,
  "groups": [
    {
      "key": "billing",
      "title": "Billing",
      "issue": "github:acme/api#401",
      "total": 40,
      "merged": 22,
      "in_pull_request": 12,
      "left": 6,
      "set_aside": [],
      "pull_requests": [
        { "pull_request": "acme/api#531", "count": 7 },
        { "pull_request": "acme/api#532", "count": 3 },
        { "pull_request": "acme/api#533", "count": 2 }
      ],
      "left_names": ["InvoiceRefund", "InvoiceVoid", "TaxLines", "CreditNote", "PaymentRetry", "DunningRun"]
    },
    {
      "key": "orders",
      "title": "Orders",
      "issue": "linear:ENG-412",
      "total": 34,
      "merged": 20,
      "in_pull_request": 6,
      "left": 7,
      "set_aside": [
        { "name": "LegacyExport", "reason": "Deleted by another pull request, never ported.", "until": "2027-02-01", "pull_request": "acme/api#540" }
      ],
      "pull_requests": [{ "pull_request": "acme/api#552", "count": 6 }]
    },
    { "key": "unknown", "title": "No group", "total": 0, "merged": 0, "in_pull_request": 0, "left": 0, "set_aside": [] }
  ]
}
```

| Field | Meaning |
| ----- | ------- |
| `total` | Every unit the migration moves, from one file on the default branch in the lead's script |
| `merged` | Units whose port is merged into the default branch. Merged is not released: the page says "merged", never "done" or "shipped" |
| `in_pull_request` | Units that an open pull request removes, since its merge base, from the list still to port. In a stack, the upper pull requests hold the lower ones' changes too, so the script counts each unit once, for the lowest pull request that removes it |
| `left` | Units still to port with no open pull request |
| `set_aside` | Units left on purpose: see [Units set aside](#units-set-aside) |
| `pull_requests` | Each open pull request the group counts, with how many units it removes |
| `left_names` | Optional: the names of the units left, at most 500, for the group's panel |

Priory refuses a count that does not add up, and names the first fault:

- every number is a whole number of at least 0;
- in each group, `merged`, `in_pull_request`, `left` and the length of `set_aside` add up to its
  `total`;
- the groups' totals add up to `total`;
- each group has a `key` and a `title`, and each key but `unknown` has an `issue`: a GitHub one,
  such as `github:acme/api#401`, or a Linear one, such as `linear:ENG-412`;
- each pull request is in `repo`.

Priory records the count's time and commit itself, when the run starts. The script never gives
either, so a script cannot make an old count look new.

### On the log

The holder publishes the outcome, so every runner and view shows the same count:

| Message | When | Carries |
| ------- | ---- | ------- |
| `priory.count.taken` | A count whose numbers, pull requests or names changed since the last one | The runbook, the count's time and commit, and the script's output |
| `priory.count.same` | A count that changed nothing | The runbook, the time and the commit |
| `priory.count.failed` | A run that failed | The runbook, the time, the commit and the reason: the exit code, a timeout, output over 64 KiB, JSON that does not parse, or the first fault above |

A count of 256 units in 10 groups, with the names left, is about 6 KB. Most runs change nothing, so a day's log holds
about 20 `taken` messages, one for each merge and push, and about 100 small `same` messages. The
script's stderr stays on the holder: it may hold what the script read, and the log carries only
the reason. The panel says "Its error is on desktop." on another machine.

### When it fails or is old

The page never shows an old number as current. Each state has its own words:

| State | When | What the page shows |
| ----- | ---- | ------------------- |
| Fresh | The last count is newer than `every` plus `timeout` | The count in full colour and "Counted at 14:05 on main 3f2a1c9, 12 min ago." |
| Late | No count for longer than that, such as when the holder is off | The count, then "Counted at 14:05, 52 min ago. The next count is late." in `--warn-text`, and no end date |
| Failed | The newest run failed | A box over the count: "The count at 16:05 failed. It timed out after 120 s. These numbers are from 14:05, 2 h ago. The next try is at 16:20." with See its error. The bars and the groups' bars turn `--tile-muted`, and the end date reads "No end date while the count fails." |
| Did not add up | The newest run printed a count Priory refused | The same box: "The count at 16:05 does not add up: Billing's parts make 41, and its total is 40." |
| None yet | The runbook has a count file and no count | "No count yet. The first one runs on desktop within 15 min." |
| No holder | No runner holds the runbook | "No runner counts this runbook." |

The group rows keep their live states, such as Stopped or Your turn, since those come from the
tasks and pull requests, not from the count. On a failed count the Groups head says "Counts from
14:05, states live".

## Units set aside

Some units are left on purpose. One old operation will be deleted by another pull request in a few
weeks, and never ported. Counted as left, it keeps its group under 100% and looks forgotten.

- **Where it is written**: in the migration's own map, with a reason and a date, such as
  "LegacyExport: deleted by acme/api#540, by 1 Feb". The script reports it in `set_aside`. Nobody
  types it into Priory.
- **What it counts as**: not left. It stays out of the pace and the end date. The total says "131
  of 255 operations merged", 256 less the one set aside, and the key under the bar says "1 set
  aside", drawn as a hatched `--tile-hold` end of the bar, so it is seen without colour.
- **In its group**: "20 of 33" with "1 set aside" under it, and a line "1 set aside: LegacyExport,
  deleted by api#540 by 1 Feb." A group whose only units left are set aside reads Done.
- **Once its date has passed** and the unit is still there, the group's state is "Set aside,
  overdue" with the `hourglass` node in `--warn-text`, and the row sorts first: "LegacyExport was
  set aside until 1 Feb, to be deleted by api#540. It is still here 3 days later.", then what its
  pull request does, such as "api#540 is open, with no review". The Set aside card on a wide
  screen says "its date passed 3 days ago". It never counts as left again by itself: the lead
  moves its date or removes it from the map.
- **Once it is gone**, the script no longer reports it, and the total falls by one. A whole group
may be set aside too: every one of its units has a `set_aside` entry.

## Stacks

A link to a stack always goes to its **top** pull request, never to GitHub's page of the stack,
which is hard to use on a phone. The top shows every change of the stack below it.

- Priory works the stack out from the inbox: each pull request's base branch, as
  [pull-requests.md](../intake/pull-requests.md) reads it, is another open pull request's head in a
  stack. The top is the one that no open pull request stacks on.
- The row says "Stack of 3, top api#533." The group's panel lists each pull request of the stack
  with its own count, "api#531 holds 7, api#532 holds 3, api#533 holds 2", since the script counts
  each unit for the lowest one.
- A pull request's own status, such as "ready to review", comes from the [pull request
  summary](../../DESIGN.md#pull-request-summary), as a runbook step's does. A stack's status is its
  lowest open pull request's, as a stack step's is on the Runbooks page.

## The estimate

**What it counts**: the units merged each calendar day, from the `taken` messages: the last count
of each day, in the factory's time zone, less the last count of the day before. Weekends stay in:
they count 0 in each week alike, and agents work on them too.

**How**: the units still to port are `left` plus `in_pull_request`, without the ones set aside.
The page divides them by the last 7 days' pace and by the 7 days' before it, and gives the two
dates as a range, fast to slow: "Done between 5 and 18 Feb at this pace." One week's pace gives
one date, "Done by about 9 Feb at last week's pace."

**Against an uneven week**: on Thu 21 Jan, 124 units are still to port.

| Day | Fri 15 | Sat 16 | Sun 17 | Mon 18 | Tue 19 | Wed 20 | Thu 21 | Week |
| --- | ------ | ------ | ------ | ------ | ------ | ------ | ------ | ---- |
| Merged | 20 | 0 | 0 | 35 | 2 | 0 | 0 | 57 |
| The week before, 8 to 14 Jan | 4 | 0 | 0 | 9 | 7 | 5 | 6 | 31 |

- At this week's pace, 124 units take 124 / 57 weeks, about 15 days: done by 5 Feb.
- At the week before's pace, 124 / 31 weeks is 28 days: done by 18 Feb.
- The page says "Done between 5 and 18 Feb at this pace."
- One day would mislead either way: Monday's 35 gives 4 days, and Wednesday's 0 gives never. A
  whole week smooths the stacks that merge together and the days with none.

**When it cannot tell**, the page gives the reason and no date:

| Case | What it says |
| ---- | ------------ |
| Fewer than 7 days of counts | "No end date yet: 3 days of counts, and it needs 7." |
| Nothing merged in the last 7 days | "No end date: nothing merged since 12 Jan." |
| The total grew more than the merges in the last 7 days | "No end date: the total grew by 30 this week, and 21 merged." |
| The count is late, failed or did not add up | "No end date while the count fails.", or "... while the count is late." |
| Nothing is still to port, and some units are set aside | "Only set-aside units are left." |

The chart under the groups is the Reports [chart](../../DESIGN.md#reports), one bar a day for 14
days, this week in `--tile-live` and the week before in `--tile-muted`, with "This week 57" and
"The week before 31" under it, and Show as a table.

## The page

The boards draw it at 390 and 1280 px, light and dark, with invented data, in three states and a
failed count. [DESIGN.md](../../DESIGN.md) gets its section in the first slice that draws it.

**The tab**, in the runbooks list, reads "131 of 255 operations merged" in place of "1 of 4 steps
done", and ", count failed" when it failed. On a phone the list sits above the runbook, so the tab
alone answers the question.

**The count**, under the runbook's header:

- The answer in the display role at `--type-count`, "131 of 255 operations merged", the numbers in
  `tabular-nums`. The unit comes from the count file.
- One bar of four parts, merged in `--tile-ok`, in a pull request in `--tile-live`, left on
  `--raised`, set aside hatched in `--tile-hold`, with a key under it that gives each number in
  words. The bar is hidden from screen readers: the key says it all.
- "Counted at 14:05 on main 3f2a1c9, 12 min ago." in `--type-caption` `--text-3` with the `clock`
  icon, then the end date in `--type-option`.
- From 600 px, the Reports [Numbers](../../DESIGN.md#reports) cards between the answer and the
  bar: Merged with its change since the day before, In a pull request, Left, and Set aside with
  its date.

**The stuck banner**, between the count and the groups, from the GPT variant: a `--surface` box
with a 3 px `--tile-warn` left edge, the state's icon, "Billing is stopped." in `--warn-text`
weight 600, then what blocks it, such as "cli:billing-2 failed at build 3 days ago. Its stack of 3
waits, top api#533.", and Open group. It names the first stuck group, a Stopped or overdue one,
with "and 1 more stuck" after it, and does not show when none is stuck.

**The groups**, one [ladder](../../DESIGN.md#ladder) rung each, in this order: stopped, set aside
and overdue, your turn, running, next, done, then No group last.

- A phone's row: the node, the group's title and its state word, "22 of 40" at the right, then a
  small bar, what blocks it or what runs, such as "cli:billing-2 failed at build 3 days ago. Its
  stack of 3 waits, top api#533.", and the task in `--text-3`.
- From 1024 px the rows become a table: Group, Merged, In a PR, Left, and Now. The numbers are
  right-aligned.
- A row opens the group's panel, the 340 px step panel of the Runbooks page or a sheet on a phone:
  its counts, its issue, its tasks with their step and runner, its pull requests with each stack's
  top, the units set aside, and the names left. Open the task and Open api#533 sit at its foot.

**The state words** follow the ladder: Stopped when its lowest pull request fails its checks, or
a group's task failed or is blocked and no other task works on the group or ended done since, Your
turn when a pull request is ready to review or to merge or a task waits on the person, Running
while a task runs or CI runs, Next when no task runs on it and units are left, Done when nothing is
left to port, and "Set aside, overdue". A held, queued or asleep task is not Running.

## The boards

The boards sit outside the repository, in the author's `design/migration-dashboard/`:
`shots/claude-*.png` draw this design early, halfway, nearly done and failed, at 390 and 1280 px,
light and dark, and `shots/gpt-*.png` the current GPT model's variant, from the same brief. The
person chose this design with the GPT variant's banner for the stuck group, drawn in
`shots/claude-banner-*.png`. The stuck group also keeps its row, sorted first. The note keeps a
range from two weeks over GPT's one date, and a standalone runbook over its batch.

## Decisions

| Decision | Reason |
| -------- | ------ |
| The count belongs to a standalone runbook | A batch cannot span two runners, and a runbook already has a holder, a watch list and the log |
| The migration's script counts, not Priory | Only the migration knows what "done" means, and each migration brings its own unit |
| The factory names the script, in `counts/<slug>.toml` | A script is a program, so no run or GitHub text may name one |
| The holder runs it on merges, pushes and a timer, never on a page load | A count takes 38 s and needs git, GitHub and the installed packages |
| The output goes on the log | Every runner and view shows one count, with one time |
| Priory records the time and the commit | A script cannot make an old count look new |
| A count that does not add up is refused | A wrong number shown as current is worse than none |
| "Merged", never "done" | Merged is not released |
| A banner names the stuck group | A stuck group is the second question, so it shows before the list |
| A stack links to its top pull request | GitHub's page of a stack is hard to use on a phone |
| The end date is a range from two weeks | One day or one week swings with the stacks |
| Set-aside units sit outside the pace | A unit left on purpose should not look forgotten, nor hold the date back |
| "No group" always shows | A gap in the map must be seen |

## Open questions

1. **Should a count also come from a task?** A task could run the script and report the count with
   a tool. Recommendation: no. The holder's timer is enough, and a tool would let a run publish a
   count.
2. **Does a late or overdue unit reach the Desk?** Recommendation: not yet. The page shows it, and
   a later slice can make an overdue set-aside unit a desk item, as a ready runbook step will be.

## Later slices

Each slice is one pull request that changes the docs and the code together. The first is useful
alone.

1. Built. The count file, `priory count run <runbook>` on the holder, and the count on the
   runbook's header: the answer, the bar, the key and "Counted at". A person runs it by hand or
   from cron, and the page answers "where are we?" with no timer yet. A failed newest run says so
   in words over the last numbers.
2. Not built. The holder's timer and its triggers: merges, pushes and `every`, one run at a time.
3. Not built. The failed, late and "does not add up" states, and See its error.
4. Built. The groups as rungs and as a table, the No group row, the stuck banner, and the tasks and
   pull requests joined to each group, with stack links to the top. Open group moves to the row
   until the group's panel exists.
5. Not built. The group's panel, with its names left and its stack.
6. Not built. Units set aside, and the overdue state.
7. Not built. The pace chart and the end date, with each "cannot tell" case.
8. Not built. The Numbers cards from 600 px, and the tab's count line.
