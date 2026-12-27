# Review comments

A person can comment on the lines of a pull request's diff and pin notes on its screenshots inside
Priory. This was decided by the person: they wanted the diff beside the review, with the comments
on code copied to GitHub so that teammates see them. This page explains how the comments are kept,
sent, told to the task's agent and copied to GitHub. The endpoints are in
[serve.md](../reference/serve.md#reviews).

## Drafts

A draft is one comment. It sits on a range of lines of a file at a head, on the base's side
(`LEFT`) or the head's side (`RIGHT`), or on a point of one of the task's screenshots. A comment on
lines keeps the text of its lines as its quote. The daemon stores drafts in the state file, so they
survive a reload and show on every device that reads the task.

Drafts are keyed by the repository, the pull request, the head and the person. The task is only a
link, so a teammate's pull request that no task holds uses the same drafts, which was also decided
by the person. See [A pull request no task holds](#a-pull-request-no-task-holds).

A person keeps at most 200 drafts on one pull request. Each comment, quote and summary holds at most
4 KB. A draft past a cap is refused with `422`, and nothing is stored.

A review is a draft of the pull request of the task's own branch. In a stack, the task's other
branches have their own pull requests, and a task on a branch with no pull request yet has none to
review.

## Sending is one act

`POST /api/tasks/{id}/review` sends the drafts the page showed, with an optional summary and an
optional answer to the task's open ask. The daemon applies both or neither:

- The answer goes through the same checks as an answer on its own. A refused answer stores no
  review, and the drafts stay drafts.
- With `hold_ms`, the answer is held in `pending_answers` under the review's call id, as a
  [held answer](waits.md#held-answers) is. When the hold ends, the daemon applies the answer and
  the review in one transaction.
- An answer that cannot be held, such as one that lets an irreversible step or a command run, needs
  a send with no `hold_ms`. It also needs the head the person read. The daemon compares it with
  the head that the diff's last fetch pinned, which is the head the page shows. Before any fetch,
  it compares with the head the intake last read. When the two differ, or neither knows a head,
  the review is refused with `409`, so no merge goes out on a diff the person never saw.
- When the intake's newest head differs from the pinned one, the review is refused with `409`
  and the diff is fetched again. The exception is a fetch that started once the intake already
  knew that head: its pinned head is the newer one. An event's time cannot order the two, since
  a polled comment carries the time it was written and the head at the poll.
- A review is refused with `422` when its body on GitHub, with every comment in it, would pass
  60,000 bytes. That count holds the summary and each comment's file, lines, quote and text, since
  a refused line puts them all in the body, and GitHub takes 65,536 characters there.
- With no answer while an ask waits, the read says that the comments go with the answer. A review
  sent anyway shows on that ask, and the next agent run reads it, as a [say](desk.md#say) does.

Each draft names the drafts it sends by id. A draft that another review took is refused with `409`,
so when two devices send at once, one review goes and the other gets `409`. A person has at most one
held review on a pull request.

## The undo

The web view holds a review for 5 s. Until the hold ends, nothing goes to the agent or to GitHub.
The hold lives in the state file, so a daemon that stops during it sends the review on its first
tick after it starts. An undo and the end of the hold take the same write lock, so exactly one of
them happens. An undo turns the comments back into drafts, and undoes the held answer too. An undo
that arrives before its review leaves a mark, and the review is refused when it arrives.

A review with an answer goes only when that answer applied. When a release before reviews ends the
held answer alone, the next tick of this release reads how it ended: an undone answer undoes the
review, and a refused one turns the comments back into drafts.

## To the agent

A sent review reaches the task's agent once, in one message, as a say does. It wakes a sleeping
agent, waits on an open step ask, and reopens a done task whose pull request is open. The message
names each comment's file, lines, side and the head it was written on, with the quoted code, or the
screenshot and the point. Quoted lines start with `>`, and the person's lines with `| `, so no line
of theirs reads as a header. A line ends at each newline, carriage return, vertical tab, form feed
or Unicode line break, so no quoted line can hold a line that starts with `| `. Each file's name
is quoted, with a newline or a quote in it escaped, so a name never passes as the person's words. When no agent can take the message, the review still
goes to GitHub, and a report line on the desk says why the agent did not hear it.

Notes on screenshots go to the agent only.

## To GitHub

The comments on code of a task's review are posted as one review on the pull request, always as
`COMMENT`, never as an approval or a request for changes. A pull request no task holds may also be
approved or asked for changes, as [below](#a-pull-request-no-task-holds). The daemon posts with the `gh` login of the runner that holds the
task, which it asks `gh` for again before each post, since a person can switch it. The read names
the login `gh` gave when the daemon started, so the page can show it before the person sends. The
review's body holds the summary. Its body and each of its comments end with the line
`<!-- priory-review:CALL -->`, where `CALL` is the review's call id.

Each read of GitHub and each post runs on a thread of its own, as a step's `record` command does,
so a GitHub that hangs holds up no send, undo or answer. At most three copies run at once. A read
for a copy takes at most 2 minutes in all: each page's `gh` call gets what is left of them, up to
30 s. A post takes at most the factory's `command_timeout`, up to 30 s.

The post never loses the comments and never posts twice:

1. Before the post, the review is marked `posting` in the state file, with the login it posts as.
2. A post that GitHub answers with a review marks it `posted`.
3. A post that runs past its time, or whose answer is unclear, marks it `unsure`.
4. A stop or an upgrade waits for each running post, within its limit, and stores what it did.
   After a crash, the next daemon finds the review `posting`, which counts as unsure. It reads
   only 35 s after the post started, past the post's limit. On Linux, the post's `gh` also ends
   when the daemon does.
5. Before any new try of an unsure post, the daemon reads every page of the pull request's reviews.
   A review with the mark from the login that posted is the copy, and nothing more is posted.
6. A try that does not reach GitHub waits 5 s, then twice as long after each next one, up to
   10 minutes.
7. After 30 minutes, the review is `failed`. The read of step 5 comes first, so a desktop that
   slept after GitHub took the post finds its copy. A report line on the desk says that the review
   did not reach GitHub, or that it may have when no read could say. It also says whether its
   comments reached the agent. The comments stay with the review, and
   `POST /api/tasks/{id}/review/{call}/retry` tries again, reading first.

A clear refusal from GitHub, such as `403`, marks the review `failed` at once. A `422` on a
comment's line makes the next try put every comment in the body. A `422` on that try fails it.

A post goes to the review's own pull request, on that pull request's branch, even after the task
moves on to another branch of its stack. The diff's record names the pull request it pinned, so a
record of the task's next pull request never gives a review another pull request's head.

## A moved head

The diff a comment was written on may move after a push. At the read and at the post, each comment
on lines is placed on the diff as it is now:

| Placement | When | On GitHub |
| --------- | ---- | --------- |
| `same` | It was written at this head on lines the diff shows, or its quote still reads on its lines | On its lines |
| `moved` | It was written at an older head, and its quote reads at exactly one other place | On those lines |
| `outside` | It was written at this head on lines the diff does not show | In the body, with its file and line |
| `older` | It was written at an older head, and its quote reads nowhere or in several places | In the body, marked "on an older commit" |

GitHub refuses a comment on a line outside the diff, so those go in the body.

## No echo

The intake reads the copy back as a review by the login `gh` runs as. It marks a review or a comment
`copy` when that login wrote it and it holds the review mark. A `copy` is also `agent`, so it starts
no task, wakes nothing, reopens nothing and gets no triage class. The intake decides from the event
alone, so this holds on a machine with no stored copy, and for every task that follows the pull
request. The mark from another login proves nothing: that review stays feedback. No review is held
back while its copy is unsure, since the event alone tells the copy apart.

The intake keeps the login it read when it started, so after a person switches `gh`, it no longer
knows the copy as its own. The daemon then reads the mark itself: GitHub feedback whose mark names a
review it posted, written by the login that posted it, is a `copy` too. Only GitHub's reviews and
comments can be a copy: any other event with `copy` reaches its tasks as before.

## A pull request no task holds

A person can review a teammate's pull request, or any pull request of a repository that the factory
names, that no task holds. Its review uses the same drafts, send, hold, undo and post as a task's,
under `/api/pulls/{owner}/{name}/{number}/review` ([serve.md](../reference/serve.md#a-pull-requests-review)).
A review row with no task is a pull request's. It has no agent, no ask and no answer, so its
comments go to GitHub alone, and a comment on a screenshot is refused.

A send names its event: `COMMENT`, `APPROVE` or `REQUEST_CHANGES`, and the `gh` login the page
named on its ends. `review_events` keeps both beside the review, with the second tap of an approval
that may merge, and the post sends the event to GitHub. Each event is public and in the person's
name, so these rules hold:

- **What the run check is.** The web view's token is what keeps other people out. The run check
  stops a run that sends a review by accident, or through a plain script: a run that holds the
  token and reaches the server through a proxy of another user, or from another machine, is not
  seen. No agent tool sends, approves or requests changes, and autopilot answers asks only.
- **How it tells a run.** The server refuses a send or a retry with `403` when a run sent it. It
  reads the connection's addresses when it accepts it, before the request, so a client that resets
  the connection is still checked. It finds the client's socket in `/proc/net/tcp` and the process
  that holds it, and refuses that process when it sets `PRIORY_SESSION`, descends from a run's
  process, or runs in a run's slice, as the daemon's socket refuses a run's `Person` lines. A
  browser first started from inside a run descends from it, so its sends are refused too.
- **When it cannot tell, it refuses.** A client at one of this machine's addresses, IPv6
  link-local ones included, is refused when no live socket holds its end, as when it hung up, or
  when no process of the daemon's user can be found holding it, as when it passed the socket on.
  A connection that names no address is refused the same way. The `403` says that Priory could
  not tell which program sent it, and how to send it instead.
- **A send through `ssh -L` is refused.** `sshd` holds the tunnel's end of the connection, and the
  daemon's user cannot read which socket it holds, so the server cannot tell the tunnel from a run
  that hides its socket. Send from the page on the machine itself, or through
  [`tailscale serve`](../using-the-web-view.md#3-reach-it-from-a-phone), whose proxy runs as another user and
  passes. A read through `ssh -L` works as before.
- **What it cannot see.** The server reads only this machine's processes. A request from another
  machine, such as a phone, passes with the token alone, and so does one through a proxy that
  another user runs, such as root's. Off Linux, the server reads no peer and refuses only a
  connection that names no address.
- **A task's pull request is reviewed on its page.** When a task's own branch opened the pull
  request, its review goes through that task, at `/review/{id}`. The send is refused with `409`,
  naming the task and that address. A task can take the pull request during the hold, so the
  daemon looks again right before the post, and gives the drafts back when one did.
- **The login the page named posts it.** The send is refused with `409` when `gh` names another
  login than the one the page showed. Right before the post, the daemon asks `gh` again. When a
  person switched the login during the hold, nothing is posted, and the drafts come back.
- **What GitHub takes.** The read asks GitHub once per minute, in one GraphQL query of 1 point,
  whether the repository is archived, whether the conversation is locked and what this login may
  do there. With the pull request's state and author, it says for each event whether it can go,
  and why not: an archived repository and a locked conversation take none, a merged or closed pull
  request takes a comment and no verdict, and GitHub takes no verdict from the pull request's own
  author. With no `gh` login, nothing can go. The page draws only the events that can go.
- **Approve covers the head the person read.** A send of `APPROVE` reads the pull request from
  GitHub, and is refused with `409` when GitHub's head, or the head the diff's last fetch pinned,
  is not the one the page sent. Right before the post, the daemon reads the pull request and its
  gates from GitHub again. A push that came during the hold stops the approval: nothing is posted,
  and the review gives its drafts back with the push's head as its why. A pull request merged or
  closed during the hold stops an approval and a request for changes the same way. A lock or an
  archive stops every event.
- **An approval that may merge takes a second tap.** When auto-merge is on, the pull request is in
  a merge queue, or GitHub did not answer, an approval may merge it at once. The page reads that
  fresh at the first tap on Approve and arms it with the reason. The send carries `merges`, and the
  server refuses an approval that may merge without it. Right before the post, an approval sent
  without the second tap stops when auto-merge or a merge queue came on during the hold. It waits
  while GitHub does not say.
- **A refused review gives its drafts back.** When GitHub refuses the post, or the approval stops,
  the review ends `refused` with GitHub's words, and its comments turn back into drafts, as they
  were. A desk report says so. The page keeps the summary until GitHub has the review, so a
  refusal after the hold keeps it too. A post that failed for any other reason keeps its comments
  with the review, as a task's does.
- **One review on its way at a time.** While the last review of a pull request is `due`,
  `posting` or `unsure` on GitHub, for up to 30 minutes when GitHub is down, a send of that pull
  request gets `409` from any device. The page shuts its ends and says the last review is still on
  its way, since a second send would post the same review twice. A post that stopped with no read
  able to say whether GitHub took it ends `failed`. The ends open again, and beside them the page
  says GitHub may have the review, with a link to the pull request to look before a second send.

The send happens once in the same ways as a task's: the call id makes a resend reply the same, the
mark finds a post that timed out after GitHub took it, a restart during the hold sends it on the
first tick, and two tabs or devices that send the same drafts send one review.

## Another runner's task

A task another runner holds keeps its drafts and its diff on that runner. Its review read and
writes answer `404`, naming the runner. No diff, file content or draft goes over the log. The
person can still read the task, say to it and answer its asks.

## Text Priory does not trust

The diff, GitHub's answers and the agent's text are untrusted. A person's comment is posted as
written, inside a JSON body on `gh`'s stdin. No text reaches a shell.

In the review's body, each file's name is escaped and set as code, and each quote sits in a fenced
block longer than any run of backticks in it. So a name or a line of code that holds `@name`
mentions nobody, and none of it renders as the person's Markdown.

## Cost

Each read and post costs what its diff costs, plus small reads of the state file:

- `GET /api/tasks/{id}/review` reads the drafts by `review_drafts_of_pull`, the held review by
  `reviews_held` and the last 10 reviews by `reviews_of_pull`. It reads the diff's file list once,
  which the diff reads share, and the hunks of every file that holds a draft on lines with one
  `git diff`.
- A send reads each draft it names by its id, and the open ask by its task.
- A post reads the reviews page by page when its last try was unsure, then the file list and the
  hunks of the files with a comment in one `git diff`, then runs one `gh api` call. All of it runs
  off the daemon's loop, which only reads and writes the state file.

On a debug build, with 300 changed files and 200 drafts on 150 of them, the read took 0.38 to
0.66 s, beside seven other tests. Reading each file's hunks on its own took 7.0 to 8.2 s, since
each file started three git processes. A send of the 200 drafts took 73 ms, and its post reached
the fake GitHub 0.58 s after the send.

## Releases before this one

The migration only adds `review_drafts` and `reviews`. A release before it opens the file, shows
no review, applies no held review and posts nothing to GitHub. A held review's answer waits in
`pending_answers`, which such a release applies or undoes alone. A release after it then sends the
review's comments late when that answer applied, and turns them back into drafts otherwise.

Version 258 only adds `review_events`. A release before it posts every review as a comment, and
one on a pull request no task holds not at all.

Reviews and drafts stay in the state file: nothing prunes them yet.
