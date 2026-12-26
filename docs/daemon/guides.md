# Review guides

A person who opens a pull request's review in the web view gets a short guide. It has up to 8
steps through the change, a quiz that helps them read it, and a video read. This page explains
how the daemon writes a guide, what it trusts, and what it costs. The endpoints are in
[serve.md](../reference/serve.md#guide), and the factory's key is
[`[review]`](../reference/factory.md#review).

Decided by the person:

- Comments and pinned notes live in Priory, with the diff beside the review.
- A guide is made lazily, when a review asks for one.
- The quiz is a reading aid. It blocks nothing.
- Teammates' pull requests, which no task holds, come later.

## Once per head

A guide belongs to a repository, a pull request number and a head commit. The task is an
optional link: it adds the task's request and its last result to what the run reads. A read of
the guide never starts anything. `POST /api/tasks/{id}/guide` starts it, and a second start at the
same head answers the first guide. Two starts at the same time make one guide, since the state
holds one row per head.

A push leaves the old guide in place and marks it `stale` with the new head beside it. Nothing
starts until a person asks again. A guide that failed or was stopped says why, and the next start
tries again under the same number. A person can stop a guide that waits or runs.

When the description holds the [review guide block](../adapters/github.md#the-review-guide-block)
for this head, and the block passes the checks below, it is used as it is, with no run. A block
for another head, or one that fails the checks, is not used, and a run writes the guide instead.

## The run

The guide is written by a run of its own, which is a headless `claude -p`. It never wakes, says to,
reopens or waits on the task's agent. The run gets:

- no tools: `--tools ''`, so it cannot read a file, run a command or reach the network;
- no MCP server and no settings of the person's (`--strict-mcp-config --setting-sources project`);
- no secret: the daemon's environment without the factory's own secrets and without any declared
  secret;
- an empty folder of its own, `guides/<id>/` under Priory home, and no session kept.

It reads one message on its standard input. The message holds the diff, with each line's old and
new number, up to 100 KB. It also holds the description and, for a task's pull request, the
task's request and its last result. Each part sits between markers that carry a random id, and
the system prompt says that everything between them is data. Past 100 KB a file is named with
its counts and no lines.

The model and the effort are the `[review] guide` agent's. Without one, the run uses `haiku` with
the harness's default effort. One guide runs at a time on a machine, for at most 10 minutes. A
queued guide waits while a [usage cap](spend.md) holds runs, or while the
[room check](room.md) has no 1 GB of memory to spare. Its `reason` then says why, as a task's
does. Its tokens go into a `factory.guide.called` trace record, so
[costs](trace.md#costs), spend caps and usage count them as any run's do. A daemon that stopped
while a guide ran fails that guide when it starts again, so a person can ask for it again.

## The checks

What the run writes is data, and the daemon checks it before it stores it. It reads the block's
format, with three optional fields: a step's `text` and `more`, and a question's `why`.

- A step keeps a title, a file and its lines, `N` or `N-M`, plus up to 4 more ranges. Every range
  must name a file of the diff, and its lines must sit inside one hunk: the new side's lines, or
  the old side's for a deleted file. A binary file takes a range without lines.
- A question keeps 2 to 6 options, its right option and the lines that show it, as `path:N-M`. A
  run names the right option by its number, and the daemon stores the block's hash of it.
- A step or a question that names a line outside the diff is dropped, and `dropped` says why.
- A guide that keeps no step, or less than half of its steps, fails with the first reason.
- `outside` lists the diff's files that no step shows.

The text is checked again each time it is read back, and a client shows it as text. So the worst
that text in a diff can do is write a wrong guide: it cannot run a command, reach a secret or
change the state. A test plants such orders in a diff and shows only that.

## The quiz

An answer is graded against the stored right option. It is kept in this machine's state, one
answer per question, and replaced when the person answers again. It goes to no log, no agent, no
trace record and no GitHub call. A new guide at the same head clears its answers.

## The video

A narrated walk through the guide's steps needs a tool that makes one. The repository has none,
and no factory key names one yet. So every read says
`{"state": "none", "reason": "no factory names a video tool"}`, and the page shows no button.

## Another runner's task

A guide and a diff stay on the runner that holds the task. On another machine, the guide
endpoints answer `404` with the runner's name. A person opens the task in that runner's web view,
or reads the pull request on GitHub, where the extension's Guide tab shows a block in the
description.

## Upgrades

Schema 241 only adds the `guides` and `guide_answers` tables, so it is
[additive](upgrades.md): the releases before it still open the state file, serve no guide and
leave the rows as they are.

## Cost

One real run with the default `haiku` on a merged pull request of this repository (12 files,
+211 -129) took 58 s. It read 17,958 input tokens, 17,298 of them written to the cache, and
wrote 13,825 output tokens, which the harness priced at $0.0104. It kept all 8 steps and 4
questions, and listed 3 files outside the guide.
