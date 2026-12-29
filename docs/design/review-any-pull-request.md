# The review page on a teammate's pull request

This note plans the [review page](review-page.md) for a pull request that no Priory task holds,
such as a teammate's. A person reviews those as often as their agents' work, and wants the same
diff, guide and comments there. It says how a person opens one, how the review ends, what starts
the guide, who may open what, and what the server changes.

Status: all four slices, the width rule, Read, the three acts and the guide, are on `main`. The design page with the mockups is a
private artifact that the person reviewed.

Decided by the person, after the design review:

- The guide starts on a press, never on open.
- Approve and Request changes ship with Comment, in slice 3. Where an approval can merge, Approve
  takes a second tap.
- The diff beside the end is always readable: no line of code is cut without a way to read it.
  Split is the desktop default at 1440 px, with wrapped lines.
- The diff's width rule ships first, by itself, for a task's page.

## What the page has today

The page reads 13 endpoints, all under `/api/tasks/{id}/`: `files`, `diff`, `description`, four
for the guide and six for the review ([serve.md](../reference/serve.md#diff)). Their state is
keyed in two ways:

| Part | Keyed by | Where |
| ---- | -------- | ----- |
| Guide and quiz answers | repository, pull request and head; the task is optional | `guides`, `guide_answers` |
| Drafts and reviews | repository, pull request, head and person; the task is optional | `review_drafts`, `reviews` |
| Diff | the task: its repository, its branch and its pull request rows | `diff::located`, refs under `refs/priory/tasks/<id>/`, a record in `priory/<id>.json` |
| Description | the task's own pull request | `own_pull_request` |
| Screenshots | the task's evidence | `evidence` rows of the task's runs |

So drafts, reviews and guides need no schema change. The diff, the description and the routes
do.

## Ways in

The page's address is `/review/<owner>/<name>/<number>`. It has three segments, so it never
collides with `/review/<task>`. When an active task's own branch opened the pull request, the
address opens `/review/<task>` instead, so its asks and its agent stay in reach. A task that only
reviews the pull request, waits on it or subscribes to it, or a stack's task that moved on, leaves
the page as it is.

| Way in | What it does | GitHub reads before the page opens |
| ------ | ------------ | ---------------------------------- |
| Ctrl K | A pasted address, `owner/name#12`, or `#12`, gets a row in Do: "Review owner/name#12". `#12` alone gives one row per repository the factory names. | None. The row is built from the text. |
| The GitHub extension | On a pull request no task holds, the strip keeps Add a task… and adds "Review in Priory", a link to the address. | None. The strip already asks the daemon whether a task holds it. |
| A list of review requests | Rows on the Desk for each pull request that asks this person for a review. | One search per poll, or none when a `pull_request.review_requested` trigger already polls the person's requests. |

Opening the page then costs what a task's review costs: one `git fetch` into the mirror, 0.27 s
on this repository after the first, and one `gh` read of the pull request for its description,
base and head, kept 60 s per head.

Decided:

- Ctrl K and the extension are in slice 2, Read. Both cost nothing until a person opens a
  page.
- The list is not in the first slices. The intake's [review request
  stream](../intake/review-requests.md) already runs the search for a person who has a trigger,
  so the list could show those rows for free. Without a trigger, it adds a polled search, against
  GitHub's 30 searches a minute.

Rejected:

- A new place for the list beside Desk, Work, History and Flows. A request for a review waits on
  the person, so it belongs on the Desk, as an ask does.
- A search over every open pull request of the named repositories in Ctrl K. Ctrl K would then
  read GitHub on each key press.

## The end of a review with no ask

A teammate's pull request has no ask and no agent. The end, "What your review sends", holds one
box, "To GitHub", and three acts. Each posts one review with `gh api` on
`repos/<owner>/<name>/pulls/<number>/reviews`, as the login the runner's `gh` uses, with
`commit_id` set to the head the person read:

| Act | GitHub `event` | It sends |
| --- | -------------- | -------- |
| Comment | `COMMENT` | The summary as the body, and each draft as a comment on its lines. It needs a summary or one draft. |
| Approve | `APPROVE` | The same, and an approval of that head. A summary and drafts are optional. |
| Request changes | `REQUEST_CHANGES` | The same, and a request for changes. GitHub needs a body, so it needs a summary or one draft. |

Every button names the login: "Approve as octocat". The page shows the login before any press,
as the end does today.

The 5 s of undo cover all three acts. During the hold, nothing leaves the machine: Undo brings
the drafts back as they were. Once the hold ends, the review is on GitHub, and Priory cannot take
it back. A person removes an approval on GitHub by sending another review.

A push during the review:

- The page keeps the diff it opened on, and the bar offers the new push, as today.
- Comment and Request changes go on the head the person read. Each draft is placed on the new
  diff as [reviews.md](../daemon/reviews.md#a-moved-head) says, before the post.
- Approve is refused when the head the person read is not the newest head that the last fetch
  pinned. The page then says "A push came: head abc1234. Show it before you approve." The check
  runs at the press and again when the hold ends, so a push during the 5 s refuses it too, and
  the drafts come back.

A closed or merged pull request keeps Comment only, since approving a merged change gates
nothing. GitHub refuses an approval of a person's own pull request, so the page offers no
Approve on a pull request the login wrote.

### An approval that can merge

On a pull request with auto-merge on, or one in a merge queue, an approval can be the last thing
GitHub waits for. Approve then merges once the hold ends, and the 5 s hold is the only stop. So
there Approve takes a second tap, as Merge does. The first tap arms it, and the button reads
"Tap again: approve as octocat. This may merge it at once." The 5 s hold still follows.

The page reads both facts from one GraphQL query on the pull request, `autoMergeRequest` and
`isInMergeQueue`. It costs 1 point of GraphQL's 5,000 an hour. The query runs when the page
opens, beside the description's read, and is kept 60 s as that read is. It runs again at the
first tap, since a teammate can turn auto-merge on during the review. When the query fails, the
page counts the approval as one that may merge.

Rejected: a second tap for every Approve. On a pull request with no auto-merge and no merge
queue, the hold makes Approve undoable for 5 s, which Merge's single send is not. One tap and the
hold follow [principle 8](../../DESIGN.md#principles) there.

### The diff beside the end

The end takes 640 px in place of both left columns, the head's 376 px and the tree's 264 px
(`.review.wide3.ending` in `app.css`). So the diff keeps the width it had while the person read.
Measured on the demo's review page with the end open, the diff column and each file card are:

| Window | Diff column | File card | Each side in split, numbers included |
| ------ | ----------- | --------- | ------------------------- |
| 1280 px | 576 px | 536 px | 266 px |
| 1440 px | 736 px | 696 px | 346 px |
| 1920 px | 1216 px | 1176 px | 586 px |

A side's line numbers and bars take 62 px of it, and a character of the code is 7.5 px wide, so
346 px holds 38 characters of code. Today's page for a task
already cuts code there: in split at 1280 and 1440 px, the demo's 57-character lines need 430 px
and stop at the column's edge. Unified cuts a line longer than its column in the same way. The cut
part scrolls sideways only with a trackpad or Shift and the wheel, and no scrollbar shows. The
same widths hold while the person reads, with no end open.

The rule, for both pages:

- Lines wrap in both layouts, always. No line of code is cut without a way to read it. The 4 KB
  cut of a very long line stays, with its mark.
- Split is the desktop default while each side, its numbers included, is at least 320 px.
  That holds at 1440 px, at 346 px, and at 1920 px. Below it the default is unified, as at
  1280 px, at 266 px, and on a phone. Before this rule, unified was the default at every width
  until a person pressed Split.
- A kept choice of either layout wins at any wide width, wrapped. A person who pressed Unified
  before keeps unified. The device keeps that choice, as it does today.

Rejected: unified below 480 px, 64 characters. It took the side by side diff away at 1440 px,
which the person asked for on a desktop.

The rule ships first, by itself, for a task's page. The page of a teammate's pull request uses it
from its Read slice.

## The guide

A guide costs one run per head: 58 s, about 18k tokens in and 14k out, $0.0104 with haiku in the
one measured run ([guides.md](../daemon/guides.md#cost)). One guide runs at a time on a machine.

| Start | Cost | What the person sees |
| ----- | ---- | -------------------- |
| On open | A run for each pull request opened, also the one closed after a glance. Each holds the one guide slot, so a task's guide waits behind it. | The guide is often ready by the time the description is read. |
| On a press | A run only when the person asks. | A wait of about a minute after the press. |

Decided: a press. The guide panel's idle state says "No guide yet. A guide is one run of
haiku, about a minute." with a primary "Write a guide". A [review guide
block](../adapters/github.md#the-review-guide-block) in the description for this head needs no
run, so it shows on open. The run reads the diff and the description only: there is no task's
request or result. A closed pull request starts no guide.

## Who may open what

- Only a repository the factory names: a `[repos]` key, the sweeper's repository or a trigger's
  `repo`, as `names_repo` reads them. Any other answers `404` with "Priory does not know
  other/name: no factory names it." before any GitHub read or fetch.
- The server reads with the credentials it uses for a task's diff: the daemon's git config for
  the fetch and the intake's `gh` login for the description. It asks for no new token.
- The title, the description, the diff, the author's login and every comment are untrusted text.
  They follow the page's [hostile content](../../DESIGN.md#review) rules, and the guide's run
  keeps them between its markers, as for a task.
- The page lives on the runner that serves it. A pull request with no task belongs to no runner,
  so its drafts and its guide stay where the person opened it.

## What the server changes

Each endpoint gets a twin under `/api/pulls/<owner>/<name>/<number>/` that shares its handler.
The handlers take a subject, a task or a pull request, in place of a task id.

| Part | The smallest change |
| ---- | ------------------- |
| Diff | `diff::located` takes a pull request: the repository from the address, the base branch and head from the description's `gh` read. The mirror pins its commits under `refs/priory/pulls/<number>/`, with a record in `priory/pull-<number>.json`. The prune keeps them while the pull request is open or holds a draft or a held review. |
| Description | The read takes the repository and number. A closed pull request's body comes from GitHub, since the intake may hold no event of it. |
| Drafts and reviews | A review posts with the act's `event` in place of the fixed `COMMENT`. The event needs one side table, `review_events`, since a column added to `reviews` would not re-run idempotently. `waits` is null, there is no "To the agent" box, and drafts are only `line`. |
| Guide | No schema change: rows have a null `task`. Stop and answer check the guide's repository and number in place of its task. |
| Screenshots | None. With no task, there is no evidence, and the Screenshots tab does not show. |

## Teammates' comments

The first slices show none of them. The page shows the person's own drafts, and the end links to
"Others' comments on GitHub". Showing them on their lines needs a read of every page of
`pulls/<number>/comments` on each open, their placement after each push, and one more kind of
untrusted text between the lines.

## Slices

1. Built. The diff's width rule, for a task's page, by itself: lines always wrap, and split
   is the default while each side, its numbers included, is at least 320 px.
2. Built. Read: the address, the `/api/pulls/` reads of files, diff and description, the
   mirror's pull request pins, Ctrl K's row, the extension's link, and the closed and unknown
   repository states. No comments, no guide.
3. Built. Comment, Approve and Request changes: drafts and the three acts through the
   `/api/pulls/` review endpoints, the 5 s hold, the placement after a push, the head check for
   Approve at the press and at the hold's end, and the second tap where an approval can merge.
4. Built. The guide on a press, and a description's block on open: the `/api/pulls/` guide
   endpoints, a block-only start, the cost and the five-hour window before the press, and a trace
   record with the repository and number in place of a task.

Later, not planned here: the list of review requests on the Desk, and teammates' comments on
their lines.
