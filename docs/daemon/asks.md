# Delivering outside answers

An ask from a session Priory did not start
([outside asks](../reference/tools.md#asks-from-outside-priory)) waits on a person like any ask,
but its answer has no task to wake. Instead, the daemon hands it to the factory's
[`[asks] deliver`](../reference/factory.md#asks) command, which brings it to the session that
asked. Core knows nothing of that session's terminal: the command does. A session that asked as an
[MCP task](tools.md#an-ask-as-an-mcp-task) collects the answer itself, in any terminal. Without
either, an answer is only stored. [Autopilot](waits.md#autopilot) never answers an outside ask.

## When the command runs

An answer or dismissal of an outside ask with a `session` stores a delivery in the same
transaction. The daemon starts each due delivery at its next tick, in the factory folder:

```sh
deliver ASK REVISION SESSION answered ANSWER
deliver ASK REVISION SESSION dismissed ""
```

Each value is one argument, never parsed by a shell, so an answer with quotes, `$(...)` or
newlines reaches the command as the person wrote it. Exit 0 means the session got the text.
Anything else is a failed try. A delivery keeps the session the ask had when it was answered.

The daemon also sets `PRIORY_ANSWERED_BY` in the command's environment, to who answered or
dismissed the ask. A command that ignores it keeps working. A delivery keeps this value too.

| Value | Who decided |
|---|---|
| `person` | A person, from the CLI, the desk or another runner |
| `session:<name>` | A person's own session, through [`priory mcp --outside`](tools.md#answers-from-the-session) |
| `agent:<name>` | A [lead](tools.md#hand-an-ask-to-the-lead) agent |
| `autopilot`, `auto` | The daemon. Neither answers an outside ask today |

A daemon older than schema 234 sets no value. The Herdr `deliver` command then writes `Someone
answered`, since it cannot tell a person from an agent.

The Herdr command types `A person answered ask ID (revision N): ANSWER`, or `A person dismissed
ask ID without an answer. Continue your task.`. It names a session as `Session <name>` and a lead as
`Lead <name>` in place of `A person`. A task's result uses the same words.

## When the session follows the ask as a task

A session that asked as an [MCP task](tools.md#an-ask-as-an-mcp-task) polls for the answer itself,
so the same answer could reach it twice. The delivery of an ask that a session follows waits 30
seconds, 3 poll intervals, before it is due. A poll that reads the answer in that time marks the
delivery `delivered`, and the command never runs. When no poll comes, the session is gone: the
command runs as above and resumes it.

A poll that comes after the command started follows the delivery's state:

| Delivery | The poll answers |
| -------- | ---------------- |
| `running` | `working`, with "The answer to ask ID is being typed into this session as a message." The command may still fail |
| `delivered` | `completed`, with "The answer to ask ID (revision N) already reached this session as a message: act on it once." |
| `failed` | `completed`, with the answer itself, since it never reached the session |

So a session that `deliver` resumed, and that follows its old task again, acts on the answer once.
The poll reads the state after its own update: when the command starts between the poll's read
and its collection, the poll answers as for `running`. A `tasks/cancel` makes a waiting delivery
due at once.

## Retries and failure

A delivery is `queued`, `running`, `delivered` or `failed` (`delivery` in `priory asks --json`). A
failed try is tried again 1, 2, 4, then 8 seconds later. The fifth failed try fails the delivery,
with its exit status and output tail as `error`. A try past 3 minutes is killed and fails the
delivery at once, since its command may have reached the session. The desk
shows it until the asker asks the same ID again, or a person runs `priory deliver ASK --retry`,
which queues it with 5 fresh tries unless the ask has a newer revision, or `--clear`.

The daemon records each command's process, and a `sh` wrapper writes its exit code to
`PRIORY_HOME/deliveries/`. A restarted daemon waits for a command still running, up to the same 3
minutes, and reads its exit code, so a restart never runs a try twice. A command that left no exit
code, as after a reboot, may have reached the session, so its delivery fails at once.

Known limits:

- A daemon that stops between marking a try `running` and recording its process fails that
  delivery on restart, even when its command never started.
- Exit 0 is the only proof of delivery Priory reads. A command that delivers, then exits with
  another code, is tried again.
- An answer to an old revision is still delivered, with that revision, after the ask changed.
- `priory check` does not run the `deliver` file, so a script with a syntax error fails each try.

## The plan an ask approves

A human step approves a plan when the task's latest result leads to it, and that result is from a
step named `groom`, `plan` or `plan-<something>`, or graded the task red, yellow or green. So does
the ask of a [`plan` task's](tools.md#plan) grading step, and the pick of a split debate whose
outcomes are grades. No other ask approves a plan, such as one before a merge, a batch's ask, or
another debate's.

A step that only grades the plan, such as a grading step or a debate, is not its author. Priory
then takes the latest `groom`, `plan` or `plan-<something>` result of the task's current
generation. With none, the ask shows no plan and its text says so.

When the ask is raised, Priory stores the plan: `.priory/plan.md` and `.priory/brief.md` of the
worktree, each that is fresh, else the author's result summary. A file is fresh when its `ctime`,
which an agent cannot set, is after the second the author's runs began. `priory task ID --json`
serves it as `plan_file` ([serve.md](../reference/serve.md)), and the web view shows it in the
ask's Plan section, before Why. The options, and the web view's Write an
answer, wait until that revision's plan is read.

An answer approves only the plan shown. Priory stores a hash of each document with the plan and
compares both when the ask is answered, whatever the files' times say. When either changed,
appeared or went, Priory refuses the answer and asks again as the next revision. Every answer is
checked this way: an option, a written answer, a lead's, a session's and another runner's. A
refused answer voids no approval, and a refused lead ends with `skipped`.

![The approve-plan ask of ENG-270 in the web view: the Plan section leads, with .priory/brief.md, its three decisions, acceptance criteria and plan.](../images/web-view-plan-ask-1440-light.png)

Priory reads only a regular file the worktree itself holds: it follows no symlink and waits on no
FIFO. It refuses a file over 1 MB, and the ask's text names each document it refused and why. Past
64 KB a file's text is cut, and the Plan section says where to read the rest. An edit past the cut
still refuses an answer.

Known limits:

- Another runner's open ask shows the plan that runner posted with it, and that runner checks the
  answer.
- A retired task has no worktree to compare, so its stored plan is the one approved.
- An edit after the answer is not checked.
- The [GitHub extension](../adapters/github.md) and `priory answer` show no plan and do not wait
  for one to be read. The answer is still refused when the plan changed.
- A plan written within a second of its run's start shows as the result's summary, but is still
  compared. A document Priory refuses to read is compared only by its presence.

## Plans an asker attaches

An ask of a run's `ask` tool, of `priory ask --plan FILE` or of the `ask` tool of `priory mcp
--outside` can attach up to two Markdown files in `plans`. Priory reads each when the ask is
stored, and keeps it with that revision as it keeps an approval step's plan. The web view shows it
in the ask's Plan section, and `priory asks --json` lists it as the open ask's `plan_file`.

The asker's folder bounds what it attaches, by the approval step's rule. A file must be a regular
file beneath the folder after its links resolve, with no symlink at its end, no FIFO, and at most
1 MB. Its text is cut past 64 KB. A path is absolute, starts with `~/`, or is relative to the
folder. The folder is:

| Asker | Folder | Who reads |
|---|---|---|
| A run's `ask` tool | the task's worktree | the daemon |
| `priory ask` | the folder the command runs in | the command |
| `priory mcp --outside` | the server's working folder, which the server names, never the tool's arguments | the daemon |

A [jailed run](sandboxes.md#what-a-jailed-run-sees) sees its worktree at the same path, so it can
attach only a file it sees. The daemon sees more than the jail, so it reads nothing outside the
worktree. Only the asker's `plans` picks a file: no ask text, link or answer does.

Priory refuses the ask, and stores nothing, when a file is missing, outside the folder, a link, a
FIFO, over 1 MB, named twice, or a third. The refusal names the file and why.

An answer checks the files as it checks a step's plan. When one changed, went, or can no longer be
read, Priory refuses the answer and asks again as the next revision. That revision's text names
each file it cannot show. An outside ask asked again with other plan content gets a new revision.
The post to other runners carries the plan, as for an approval ask.

When an ask's question, title or text names a local Markdown file, by absolute path, `~/` or
`.priory/`, and attaches none, the ask is stored all the same. The reply then names the file and
says to pass it in `plans`, or with `--plan` for `priory ask`.

Known limits:

- The daemon reads an outside server's file again as its own user. A file only the session's user
  may read refuses each answer.
- A release before schema 246 shows no attached plan and checks no answer against one.

### A result that says a plan waits

A result whose outcome leads to `done` while its summary says a plan or a decision waits for
approval adds a to-do to the desk, unless the task has an open ask. The to-do names the task.
The summary must hold, in lowercase, `plan`, `decision`, `design`, `brief`, `proposal` or `spec`,
then `ready`, `waits`, `waiting`, `awaits`, `awaiting`, `pending` or `needs`, an optional `for`
and one more word, then `approval`, `sign-off` or `decision`, such as "plan ready for red-zone
approval". The match is narrow on purpose: on one history of 765 ended tasks it matched the one
whose plan waited, and none of the 63 others whose summary
holds "approv".

## A plan approved before its task

A person often approves a plan in an outside ask, then requests the task that builds it. The
task's own approval step would show the same plan again. With `--approved-by`, the step takes the
earlier approval and asks nothing, while the plan is the one the person read.

The asker marks the options that approve the attached plan as it stands, in the ask tool's
`approves`. The workflow's human step names, in `approves_plan`, the option the approval takes.
`priory request --approved-by ASK` and the outside `add` tool's `approvedBy` name the ask, by its
number, `RUNNER:NUMBER` or its name. A run names only an ask of its own task, through its `add`
tool or through `priory request` on a local log. On a local log, `priory request` finds the run's
task by its `PRIORY_SESSION`, which the run itself can set: the check catches a mistake, and does
not stop a run that sets another session.

`priory asks` prints "(approves the plan as shown)" after each marked option's quotes, as the web
view marks it. An answer with a marked option confirms that it approves the plan as shown.

When the step is raised, Priory compares the documents it would show with the ones the ask
showed, by their hashes and whatever their names. It passes the step to the option's next step
only when all of these hold:

- A person answered the ask, not autopilot, an auto answer, a lead or a session.
- The answer is an option the asker marked in `approves`, with no comment or redirect.
- The ask is not withdrawn, and was answered within 72 hours.
- The ask named the task's repository, in `repo` or by its folder's `origin`.
- The task came from the first request that named the ask: the runner that holds the ask binds it
  once, in log order, to that request's message. A later request with the same key, such as
  `--again` sends, gets no carry.
- No document changed, appeared or went, and the ask cut none at 64 KB.

Otherwise the step asks as before, and its text opens with one sentence, such as "You approved a
plan for this in ask 893 on 26 Dec, and .priory/plan.md changed since." Before the next step's
run starts, and before a prompt goes into a run that carried into it, Priory reads the answer and
the documents again. When the answer was withdrawn, undone or changed, or a document changed, it
brings the ask back. Words a person said that merged into the withdrawn prompt wait, once, for the
task's next run.

The checks end once the next step started: its run's session started, or its run confirmed the
step's prompt. A `/compact` pasted first is not the step's prompt, and a failed start checks again
at the next attempt. Once one of the task's steps asks a person, that answer decides, an older
carry checks nothing more, and its thread line reads "then asked again" in place of "unchanged".

A fault in these checks never stops the daemon. At the step, the step asks. Before a start, the
task waits for the next tick and the tasks behind it still start. The daemon's log names the
fault. When another runner's release posts no `approval`, the step asks and says so.

The task's thread shows "Plan approved in ask 893 on 26 Dec, unchanged", with a link to the ask.
`priory task ID` prints the same line, and `--json` serves it in `plan_carried`. An ask's post to
other runners carries its `approval`, so a task on another runner checks it there.

Known limits:

- An approval carries over to plan approval steps only. `priory check` refuses an `approves_plan`
  whose step runs a command or approves an irreversible step, and one whose option leads to a
  step that runs a command, or to an irreversible step with no `autonomous`.
- A carried approval never counts as the approval that an irreversible step or its guard needs.
- An edit after the next step's run started is not checked.
- A release before schema 257 carries no approval over, so the step asks as before.

## Pictures in an ask

An ask shows a picture or a video that its text names as a Markdown image beneath `.priory/`, such
as `![Before: 12 rows](.priory/before.png)`. So does a plan it shows: an approval step's plan and
a plan the asker attaches. Priory reads each file when the ask is stored, from the folder the
[attached plans](#plans-an-asker-attaches) come from, or the task's worktree for an approval step.
It keeps the bytes with that revision. The web view draws the stored bytes, never the file as it
is now, so a person approves what they saw.

Priory looks for a relative path in up to three places, in this order:

1. Beside the plan that names it, when that plan lies in `.priory/` or one of its subfolders. A
   plan at `.priory/shots/plan.md` can name `![Shot](shot.png)` as a Markdown renderer resolves it.
2. Beneath `.priory/`.
3. In the folder itself.

The first file that would show wins, so a copy or a symlink at the folder's root never hides the
good file in `.priory/`. A path that starts with `.priory/` and an absolute path are read from the
folder only. When no place shows a picture, the reason comes from the first file Priory found and
refused. When it found no file at all, the reason says so.

The web view draws a picture where its text names it, in the Desk's card, on the ask page and in
the task's thread. Its caption is the image's alt text, with the path under it. A tap opens it
large, with a zoom. Two pictures in one paragraph draw side by side as a pair, in a panel 900 px
wide or more. A video loads nothing until the person taps Play video. Until a picture loads, its
box keeps the height of the size Priory measured, so the text under it does not move. A picture
that does not load, or that the browser cannot draw, says so with Retry. Until the person retries
it or taps Answer without it, the options wait, as they wait for an unread plan.

A file shows when all of these hold, or the ask shows its caption and why in its place:

1. Its path holds only letters, digits, dots, dashes, underscores and slashes.
2. It is a regular file beneath `.priory/` of the folder after its links resolve, with no symlink
   at its end, no FIFO and no symlinked `.priory/`.
3. It is at most 10 MB, and the pictures of the task's asks stay within 20 files and 50 MB, as
   its evidence does. A file another ask of the task shows counts once. An outside ask has no
   task, so its own pictures are all it counts. Priory checks a file's size before it reads it.
4. Its first bytes are a PNG, JPEG, WebP, GIF, MP4 or WebM file, whatever its name. An SVG or an
   HTML file is refused, since it can carry script.

When a rule from 1, 2 or 4, or the 10 MB of one file, keeps a picture from showing, the ask is
refused and stores nothing. The `ask` tool's reply, and `priory ask` on stderr with exit 1, says
`<path> shows no picture: <why>` for each such picture, then: put each file in place, or take the
picture out of the text, then ask again. A refused call opens no ask, ends no turn, wakes no lead
and sends no push. The same ask again is refused the same way until its files are fixed, and an
outside ask's earlier revision stays as it was.

A picture that only the shared limits refuse, the 20 files or the 50 MB of a task or an outside
ask, does not refuse the ask. Nor does an ask with no folder to read from. Such an ask is stored
with each refused picture's caption and reason in its place, and the reply lists them the same
way. An image on the web, an image inside a code fence and a path Markdown does not mark as an
image stay text and are not read, so quote a Markdown image in a fenced block. Past 20 pictures,
one more row says that it and the rest are not shown, and Priory reads no further names.

A reason names no machine path. It names the folder the file belongs in, such as `there is no file
shot.png in .priory/shots/` or `put the file itself in .priory/, not a symlink or a file outside
.priory/`. An asker that attaches a committed document whose images lie outside `.priory/`
attaches a copy in `.priory/` with its images beside it.

Only an agent's `ask` and an outside ask are refused. The asks Priory opens itself, such as an
approval step's or the next revision an answer asks, are stored with their refused pictures in
place, as above.

An answer checks the pictures as it checks a plan. When one changed, went or can no longer be
read, Priory refuses the answer and asks again as the next revision, with the new bytes. When a
picture showed none and still shows none, nothing changed, whatever the reason. A picture the
limits refused is not compared, since another ask's pictures move them. An outside ask asked again
with other pictures gets a new revision. `priory asks --json` lists them as the ask's `pictures`,
and `priory task ID --json` as its `plan_file`'s, and `/api/asks/{ask}/pictures/{n}?v=SHA256`
serves each by the hash of its bytes ([serve.md](../reference/serve.md#an-asks-pictures)).

An ask that an older release stored read the folder first and `.priory/` second. It keeps its
answer while that order still finds the same file.

Priory drops the bytes 30 days after the ask is answered or withdrawn, or after its task ends,
and those of an outside ask still open after 90 days. The rows keep each picture's hash, with the
reason "no longer kept", so an answer still checks against them and an identical ask asked again
keeps its answer.

Known limits:

- A video shows its length but no frame until it plays.
- A release before schema 251 shows no picture and checks no answer against one.

### Another runner's pictures

Another runner's open ask shows its pictures on the desk, the ask page and the task page, as a
local one does. Its post carries no bytes: only each picture's place, caption, size, type and the
SHA-256 of its bytes, about 250 bytes each. So an ask with 50 MB of pictures reaches the other
desk as fast as one with none.

A runner's daemon fetches the bytes only when a page reads a picture, so a runner whose desk
nobody opens fetches nothing. A view-only machine is the desk a person opens, often on a phone, so
it fetches an open ask's images as soon as it reads the ask's post. The person who opens the ask
then finds them there, and its answer is never locked waiting for them:

- It wants the first images of each open ask, in the post's order, up to 2 MB an ask. That is
  about 21 seconds of the owner's pace, so ten such asks posted in a minute all arrive within 4
  minutes. The other images of a larger ask wait for a page, and a video still waits for Play video.
- It wants them only once it read the whole log, so after a restart or a time offline it wants
  what is missing for the asks still open, and nothing for an ask answered meanwhile.
- It wants nothing that it keeps a copy of, that it wanted within the last minute, or whose owner
  refused it within the last 10 minutes, and nothing while the owner is away.
- It sends the same want a page sends, and the owner applies the same checks, limits and pace.

On a link 120 ms from the log at 20 Mbit/s, an ask's five images of 0.5 MB in all reach the view
about 27 seconds after the ask is posted. A page that opens it later draws them in milliseconds,
where a page that fetched them waited about 22 seconds from the open.

A page fetches the rest:

1. The page reads `/api/asks/<runner>:<ask>/pictures/<n>?v=SHA256`. With no copy, the server
   publishes [`priory.ask.picture.wanted`](../reference/events.md#prioryaskpicturewanted) and
   answers `202`, at most once a minute per picture. One thread publishes the wants, so a hung
   log holds no request. The wants that wait while it publishes go together in one statement on
   one connection, so 40 pictures cost a distant desk the round trips of one publish. When
   a publish fails, or the thread stops, every waiting read answers with why. The page reads
   again after 1, 2, 4, 8, 15 and 30 seconds, counted again from each read that finds more parts,
   and keeps the box's height meanwhile. After 1 second the box says
   `Fetching it from <runner>`.
2. The owner reads the want. It answers another runner's daemon or a view-only machine, and no
   other consumer. It checks it still keeps those bytes with that hash, and sends them as
   [`priory.ask.picture.sent`](../reference/events.md#prioryaskpicturesent), in parts of at most
   16 KB of base64, as [a report in parts](runners.md#every-runners-reports) travels. It queues at
   most 8 parts a second, after every other message it sends, so an answer or a say waits behind
   a few parts at most. Each desk that wants a picture gets a send of its own, and a desk that
   wants it again within 2 minutes of its send ending gets nothing more. An owner that no longer
   keeps the bytes says so, and the box shows why.
3. Only the machine that wanted it keeps the parts. Once all are there, it checks the bytes and
   keeps a copy, which it then serves as a local picture.

While a picture is on its way, the ask's answer waits for it as for a picture that failed, with
`A picture of this ask is still on the way. Wait, or answer without it.` and Answer without it.

The pace keeps every reader moving. A 5 MB video takes about 50 seconds, and a 200 KB picture
about 2. When several sends are under way, the one with the fewest parts left goes first, so a
small picture does not wait behind a large ask's. The oldest send still gets one part each
second, so small pictures that keep coming never hold a video past the hour a send may last. The
owner publishes a second's parts in one transaction. Every machine reads every part, and acknowledges parts together with the next other
message or at the end of what it read, so a video costs a distant reader few round trips.

A reader reads at most 1 MB of messages at once on a Postgres log, and always one, so a slow link
moves too. A release before this one reads 100 messages at once, at most 1.7 MB of parts, which a
4 Mbit/s link carries within the log's 10 second timeout. The owner sends at most 128 KB a second,
so a reader away for a night meets at most about 460 MB of parts for each hour that pictures were
sent. Five 5 MB videos are about 34 MB of parts: a reader back after a night read them in 22
seconds at 50 Mbit/s and 40 ms from the log, and in 50 seconds at 20 Mbit/s and 120 ms.

The receiving machine trusts nothing the owner says. It checks that the bytes hash to the hash the
post named, takes the type from their first bytes and refuses one that is not the posted type, and
applies the same limits: 10 MB a file, and 20 files and 50 MB for the copies of one task's asks,
or of an outside ask alone. A mismatch shows the caption with why, such as `Not shown: what server
sent is not the picture this ask named.`, and the daemon's log names both hashes. A refusal shows
for 10 minutes, then the page fetches the picture again, so one bad part does not hide it for
long. A post names at most 20 pictures. Parts that wait an hour for the rest are dropped.

While the owner was last seen more than 3 minutes ago, the picture says `This picture is on
<runner>, last seen 12 min ago. It cannot be read now.`, with Retry. A picture whose runner sends
nothing more within a minute says `This picture is on <runner>. It did not arrive within a
minute.` Either way the answer waits as for any picture that does not load, until the person retries it or taps Answer without it, for that revision only.

A copy goes by the original's rules: this machine drops it 30 days after the post says the ask
was answered or withdrawn, and when an outside ask is still open after 90 days. A view-only machine
sweeps its copies once an hour.

An older runner posts no hashes, so its ask shows no picture on other machines, as before. An
older machine ignores the hashes in a post and shows no picture.

Known limits:

- The parts stay on the log: a 5 MB video adds about 7 MB of base64 to it for each desk that
  fetches it. Each view now fetches every open ask's images, about 1.33 bytes of log for each
  byte of image, so 0.5 MB of images a week add about 0.7 MB a week for each view.
  `priory log compact` deletes journal messages only.
- A machine on an older release records each part it reads as `ignored` in its inbox, with the
  part's bytes.
- A copy outlives a task that ended without its ask closing, since the post does not say when the
  task ended.

## Comments on a plan

A person can comment on a range of lines of the plan an open ask shows, in the web view of the
runner that holds the ask, with [`POST /api/asks/{id}/comments`](../reference/serve-writes.md#writes), or
with the answer itself: [`priory answer --comment FILE:LINES TEXT`](../reference/cli.md).

A comment quotes its lines, since the stored plan keeps only the latest revision. The daemon
refuses it when the revision is not current, the ask is closed, or the lines no longer match the
quote, and takes at most 20 per revision. A comment sent with `priory answer` takes its quote from
the answered revision's plan. When the daemon refuses one of those comments, or the answer itself,
it stores none of them.

A comment on another runner's ask goes through the log, as an answer does. The machine that sends it
checks it against that runner's posted plan, then publishes `priory.ask.commented` or
`priory.ask.uncommented`. The runner that holds the ask applies it with the same checks, and its
next post shows the change on every machine. See
[runners.md](runners.md#answering-another-runners-ask).

An answer to a step's ask carries one block with every comment of that revision, quoted:

- After an option, the block is the answer's note, after any note the person wrote, as in
  `approved: NOTE`. So `approved` carries the comments to the next model step, and `rejected` to
  the dropped task's reason. An option whose next step reads no note refuses the answer, as it
  refuses any note: delete the comments, or write an answer instead.
- After a written answer, the block follows the text back to the plan step.
- After the answer to an [attached plan's](#plans-an-asker-attaches) ask, the block follows the
  answer. An outside ask's block asks the session to act on each comment, since it has no result
  to reply in, and the `deliver` command passes it on with the answer.

The block gives each comment its number. The agent replies under each with the `replies` field of a
later [result](../reference/tools.md), each number mapped to what it changed or why it kept the
line. Priory refuses a number that no answer to the task's asks carried. `plan_file` shows each
reply under its comment. The comments of the task's earlier asks show in `earlier_comments`, since a
plan the agent rewrites after a written answer is a new ask.

A new revision keeps the earlier comments. The web view shows each under its lines while they
still hold its quote, else where the quote now matches once, else under "Resolved". Only the
answered revision's comments go with the answer.

Each comment and removal carries a call id, as an answer does. After a dropped connection the
person sends it again, and Priory applies it once.

In the block, each comment's lines start with `>` and the person's text starts each line with `| `.
So no line of a comment reads as another comment's header or as Priory's closing instruction.

A pull request's diff takes comments of its own, which go to the agent as a say and to GitHub as a
review: see [reviews.md](reviews.md). They reuse the call ids, the quote, the framing of the block
and the hold of an answer. They differ in four ways. They are keyed by pull request and head, not by
ask and revision. They survive a new head and are placed on it again. They go in a message of their
own, not in an answer's note. And they take a hold, which plan comments do not.

Known limits:

- The web view takes comments on this runner's asks only, and shows no reply or earlier comment.
  Another runner's ask takes comments through the endpoint and `priory answer` only.
- The GitHub extension neither shows nor takes comments. An answer from them
  still carries the comments of its revision.
- `priory answer --comment` to another runner's ask is refused while that runner's post carries no
  `comments`, as one from a release before them does, since that runner would drop them.
