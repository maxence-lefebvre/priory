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
- On a pull request no task holds, such as a teammate's, a guide starts only on a press.

## Once per head

A guide belongs to a repository, a pull request number and a head commit. The task is an
optional link: it adds the task's request and its last result to what the run reads. A read of
the guide never starts anything. `POST /api/tasks/{id}/guide` starts it, and a second start at the
same head answers the first guide. Two starts at the same time make one guide, since the state
holds one row per head. One start at a time reads a task's diff and description, from before
its first read, so a burst of starts takes one of the web server's write workers and not all of
them, even while a fetch stalls.

A push leaves the old guide in place and marks it `stale` with the new head beside it. Nothing
starts until a person asks again. A start at the new head stops the older heads' guides that have
not started yet, so five pushes make one run and not five. A guide that already runs keeps
running, and the read lists it under `others`, so a person can stop it. A guide that failed or
was stopped says why, and the next start tries again under the same number. Stop and answer
refuse a guide of another task's pull request.

When the description holds the [review guide block](../adapters/github.md#the-review-guide-block)
for this head, and the block passes the checks below, it is used as it is, with no run. A block
for another head, or one that fails the checks, is not used, and a run writes the guide instead.

## The run

The guide is written by a run of its own, which is a headless `claude -p`. It never wakes, says to,
reopens or waits on the task's agent. The run gets:

- no tools: `--tools ''`, so it cannot read a file, run a command or reach the network;
- no MCP server and no settings of the person's (`--strict-mcp-config --setting-sources project`);
- no declared secret: the daemon's environment without the factory's own secrets, without any
  declared secret, and without `GH_TOKEN`, `GITHUB_TOKEN` or their enterprise twins. Other
  variables of the daemon's environment stay, though the run has no tool to read them;
- an empty folder of its own, `guides/<id>/` under Priory home, and no session kept;
- no attachment: `CLAUDE_CODE_DISABLE_ATTACHMENTS=1`.

`claude -p` reads the file that an `@path` of its prompt names, and sends its contents with the
prompt, even with no tools. So the run sets that variable, and its message writes each `@` of the
quoted text as `＠`, which names no file. Either alone kept the files out in a run of the real
binary against a stand-in API, and the run has both.

It reads one message on its standard input. The message holds the diff, with each line's old and
new number, up to 100 KB. It also holds the description and, for a task's pull request, the
task's request and its last result. Each part sits between markers that carry a random id, and
the system prompt says that everything between them is data.

The daemon reads the files in the diff's order:

- A file whose added and deleted counts cannot fit in what is left is left out with no git read.
- A file whose diff turns out not to fit is left out too, and the next files are still read.
- The reads stop once less than 2 KB of the budget is left.
- A file whose diff read stops at its first 2,000 lines is cut: the message says so after its
  lines, and only the lines read count.
- A file whose read failed or found the mirror busy says what happened.

The message names each file it did not read, and why. When it would hold no line of any text
file, no run starts, and the start answers why: a run with no line to read could only make a
guide up. A diff of only a pure rename holds no line either.

The message names each file by its path, with each hidden character written out as `\u{..}`.
When two paths would then read the same, such as one with a zero-width space and one with the
text `\u{200b}`, the second gets ` (2)` after it. A run names a file as the message did, and a
block by its real path. The daemon keeps each file by its real path, so two names never share
what was read.

The model and the effort are the `[review] guide` agent's. Without one, the run uses `haiku` with
the harness's default effort. One guide runs at a time on a machine, for at most 10 minutes. The
next queued guide reads `waits behind guide <id>`. A
queued guide waits while a [usage cap](spend.md) holds runs, or while the
[room check](room.md) has no 1 GB of memory to spare. Its `reason` then says why, as a task's
does. Its tokens go into a `factory.guide.called` trace record, so
[costs](trace.md#costs), spend caps and usage count them as any run's do. The record's status is
`written`, `refused` or `failed`: why stays on the guide, since it quotes the run's text, and the
daemon's log says no more. A daemon that stopped
while a guide ran fails that guide when it starts again, so a person can ask for it again.

## The checks

What the run writes is data, and the daemon checks it before it stores it. It reads the block's
format, with three optional fields: a step's `text` and `more`, and a question's `why`.

- A step keeps a title, a file and its lines, `N` or `N-M`, plus up to 4 more ranges. Every range
  must name a file of the diff, and its lines must sit inside one hunk: the new side's lines, or
  the old side's for a deleted file. A binary file takes a range without lines. A run's step on a
  text file with hunks must name lines. A block's may leave them out, as the block's format
  allows, and its file then stays in `outside`. A run's step on a file it did not read is
  dropped, with or without lines.
- A question keeps 2 to 6 options, its right option and the lines that show it, as `path:N-M`. A
  run names the right option by its number, and the daemon stores the block's hash of it. A
  second question with the same id is dropped, since an answer names its question by id.
- A step or a question that names a line outside the diff is dropped, and `dropped` says why.
- A guide that keeps no step, or less than half of its steps, fails with the first reason.
- `outside` lists the diff's files that no step shows, and every file the run did not read, even
  one a step names. `unread` says why for each: its name is not UTF-8, it is over the diff's size
  limit, it is past the text budget, its diff is cut, or its read failed. A name that is not
  UTF-8 has a key of its own, so it never shares one with a real name. `unlisted` counts the
  files past the diff's list of 3,000.
- A description's block is checked against the diff whatever the budget: the daemon reads each
  text file the block names that the budget left out.
- Each control, bidirectional control or invisible character of the text is written out as
  `\u{..}`, so it cannot hide words or reorder them.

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

## A pull request no task holds

The [review page](../design/review-any-pull-request.md) of a teammate's pull request uses the same
guide, under `/api/pulls/{owner}/{name}/{number}/guide`
([serve.md](../reference/serve.md#a-pull-requests-guide)). The guide row has no task, and these
parts differ:

- Nothing starts as the page opens. The panel names the model, about a minute and 32k tokens, and
  the five-hour usage window from [`/api/usage`](../reference/serve.md#usage), before a press.
- A block in the description for this head shows as the page opens: the page asks the server to
  store only the block, which starts no run.
- A start reads the pull request from GitHub afresh, so the guide is the newest head's. When GitHub
  does not answer, the start runs nothing, since it would read an older head and no description.
  A push after the start marks the guide `stale`, as for a task.
- A block that fails its checks, or that marking its hidden characters as `\u{...}` takes over
  32 KiB, shows nothing, and the panel says so. A press then starts a run. A press also replaces a
  stored guide that no longer reads.
- The run reads the diff and the description. Their authors are not the person's agents, so the
  same rules hold with more reason: no tools, no credential, and the text between its markers.
- A closed or merged pull request starts no run.
- The `factory.guide.called` record carries the repository and number in place of the task's
  fields, so the factory's spend caps and costs count the run, and `priory costs --by repo` puts it
  under its repository.
- A task that takes the pull request over, as `priory adopt` and its first run do, holds the guides
  its pull page started. Its page stops and answers them, and a start from the pull page leaves
  them with no task again.

## Another runner's task

A guide and a diff stay on the runner that holds the task. On another machine, the guide
endpoints answer `404` with the runner's name. A person opens the task in that runner's web view,
or reads the pull request on GitHub, where the extension's Guide tab shows a block in the
description.

## Upgrades

Schema 244 only adds the `guides` and `guide_answers` tables, so it is
[additive](upgrades.md): the releases before it still open the state file, serve no guide and
leave the rows as they are.

## Cost

One real run with the default `haiku` on a merged pull request of this repository (12 files,
+211 -129) took 58 s. It read 17,958 input tokens, 17,298 of them written to the cache, and
wrote 13,825 output tokens, which the harness priced at $0.0104. It kept all 8 steps and 4
questions, and listed 3 files outside the guide.
