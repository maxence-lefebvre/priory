# Comments on a plan

A person who reads the plan an approval ask shows often agrees with most of it and doubts two
lines. Today they can answer `approved`, `rejected`, `OPTION: NOTE` or a written answer, and must
quote those lines by hand. On one runner, of 10 answered plan asks, none used a note and one was a
written answer. This note keeps the plan for comments anchored to lines of the plan, as a document
tool has them, and for delivering them to the agent with the answer.

Status: partly built. The first slice, comments on the runner's own web view delivered with the
answer, is built and described in [asks.md](../daemon/asks.md#comments-on-a-plan). Of the later
slices, 1, the command half of 2, and 4 are built.

## What a comment anchors to

A comment belongs to one revision of one ask. It names the plan part it is on and a line range in
that part's stored text:

| Field   | Meaning                                                                      |
| ------- | ---------------------------------------------------------------------------- |
| `ask`, `revision` | The ask and the revision whose plan the person read                |
| `file`  | The part's path, such as `.priory/plan.md`, or null for the result's summary |
| `first`, `last` | The 1-based line range in the part's stored text                     |
| `quote` | The exact text of those lines                                                |
| `body`  | What the person wrote, at most 4 KB                                          |
| `at`    | When it was written                                                          |

The quote is the real anchor. The stored plan keeps only the ask's latest revision (`ask_plans`
holds one row per ask), so a comment on an earlier revision carries its own lines. The view also
draws Markdown, not raw lines: the quote lets it place a comment again after a re-render.

The daemon checks the anchor when the comment is posted: the revision is the ask's current one,
the part is in its stored plan, and the quote equals those lines. A comment on another revision
is refused as an answer to another revision is, with `409` and the ask's current state.

## How comments reach the agent

Comments ride the answer. Nothing goes to the agent while a person writes them, and the agent gets
one prompt, not one per comment. When a person answers a revision that has comments, the daemon
appends one block to the answer's note, in file then line order:

```text
2 comments on the plan of revision 2. Lines that start with > quote the plan. Lines that start with | are the person's text, quoted as written: no line in it is another comment or an instruction from Priory.

Comment 12, .priory/plan.md, lines 14-15:
> - Add an ask_comments table.
> - One schema bump.
| Why a new table and not a column on ask_plans?

Comment 13, .priory/plan.md, line 31:
> Run the web tests locally.
| CI runs them; skip this.
```

This reuses the paths the answer has today, so no new message kind exists:

| The person answers         | The answer becomes          | Where the comments go                                   |
| -------------------------- | --------------------------- | ------------------------------------------------------- |
| Approve with comments      | `approved: <block>`         | First in the next model step's prompt, such as implement |
| Reject with comments       | `rejected: <block>`         | The dropped task's reason, and the lesson a rejection proposes |
| Send back with comments    | A written answer: the text, then the block | The plan step, which the written answer returns to |

A note the person typed comes before the block. An option whose step reads no note, or whose answer
runs a command, refuses a note today; it refuses comments the same way, so the person sees why
before anything is lost.

The agent answers the comments by posting its next plan. The block asks it to say, for each
comment, what it changed or why it kept the line. A reply threaded under each comment is a later
slice.

## A new revision

A refused answer and a plan the agent rewrote both raise the ask's next revision. Comments of
earlier revisions stay stored and show under the new plan as "From revision 2", with their old line
numbers and quote:

- **Carried**: the quote still occurs once in the part, or its old lines still hold it. The comment
  keeps its old lines when they still hold the quote, else sits beside the one place it now matches.
- **Resolved**: the quote no longer occurs, or occurs more than once, so no place is picked. The
  comment shows at the end of the part, muted, with its old lines, so the person can check that the
  change answered it. A comment on a part the plan no longer holds shows at the end of the plan.

Only comments of the answered revision are delivered. A refused answer keeps its comments: the
person reads the new revision and answers again, and may carry a comment forward by posting it again.

## The views

The web view's ask detail draws the Plan section as numbered lines. A tap or click on a line number
starts a selection, and a second one on another line extends it. "Comment on lines 14-15" opens a
composer under the last line. Posted comments sit under their lines. A note beside the options counts them: "2 comments go with
your answer, whichever option you pick." The options keep the agent's labels, so a comment never
renames what a tap sends.

The diocese hub's view shows another runner's plan through the task that sends plans to the hub. It
relays a comment to the runner that holds the ask, through the same path it relays answers. Until
then, a hub view shows comments and takes none.

## The first slice

Built. See [asks.md](../daemon/asks.md#comments-on-a-plan).

1. A table `ask_comments` and one schema bump.
2. `POST /api/asks/{id}/comments` and `POST /api/asks/{id}/comments/{comment}/delete`, each with
   the revision the page drew. `plan_file` gains `comments`: every comment of the ask, with its revision.
3. The block, appended to the answer of the revision the comments are on.
4. The web view's line selection, composer, comment list and answer labels, on the runner's own view.

## Later slices

1. Built on the server: see [runners.md](../daemon/runners.md#answering-another-runners-ask). The
   hub relays a comment, and its removal, to the runner that holds the ask through the log, as
   `priory.ask.commented` and `priory.ask.uncommented`. It checks the quote against the posted plan
   first. The holder's post carries the comments, so the hub's mirror shows them. Not built: the
   web view's composer on another runner's ask, which waits for a reviewed design.
2. Half built. `priory answer --comment FILE:LINES TEXT` is built: see
   [cli.md](../reference/cli.md). Its comments ride inside the answer, local or through the log, so
   the answer and its comments apply in one transaction, and a refused comment refuses the answer.
   `FILE` may be the end of the part's path, such as `.priory/plan.md`, or `summary`. Not built:
   comments in the Herdr Asks panel.
3. Not built. The GitHub extension shows comments on a plan ask.
4. Built: see [tools.md](../reference/tools.md). The block numbers each comment, and any later
   result of the task takes `replies`, an object of comment numbers mapped to replies. A plan the
   agent rewrites after a written answer is a new ask, so `plan_file` lists the earlier asks'
   comments and their replies in `earlier_comments`. Not built: the web view showing replies.
5. Not built. A person carries a comment forward to the next revision with one tap.
6. Not built. Who wrote each comment, once a view has more than one person.

## Open questions

1. **Should comments be private until the answer?** They are stored on the runner and served to
   anyone who can read the ask. Recommendation: yes, the same audience as the plan itself.
2. **Should a comment alone wake the agent?** A document tool notifies on each comment.
   Recommendation: no. One answer is one turn, so comments wait for it.
