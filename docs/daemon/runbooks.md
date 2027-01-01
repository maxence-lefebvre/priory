# Standalone runbooks

A standalone runbook is a checklist that belongs to no batch, such as "review these 19 pull
requests in this order, and run the backfill between the third and the fourth". A person, or an
agent, opens it with a pasted list, and people tick its steps off on the Runbooks page. This page
explains its key, its owner and holder, how a pull request step gets its status, and what a write
does. A [batch](batches.md)'s own runbook keeps its stack steps and gates, and may hold
`pull_request` steps too.

For lookup: the messages are in [events.md](../reference/events.md#runbooks), the commands in
[cli.md](../reference/cli.md#asking-for-work), the agent's tool in
[tools.md](../reference/tools.md#runbooktitle-key-issue-repo-lines-close-reason), the replies in
[serve-writes.md](../reference/serve-writes.md#runbook-writes), and the page in
[DESIGN.md](../../DESIGN.md#runbooks-page).

## Its key

| Part | Rule |
| ---- | ---- |
| Key | `runbook:` and a slug, such as `runbook:invoice-api-review` |
| Slug | Lowercase letters, digits and hyphens, starting with a letter, at most 64 bytes. A slug that starts with a letter can never be taken for a batch id |
| Who picks it | The person, with `--key`. Otherwise the slug comes from the title, and a taken one gets `-2`, `-3` and so on |
| URL | `/work/runbooks/invoice-api-review`, beside `/work/runbooks/4` for batch 4 |
| `issue` | Optional, one issue such as `linear:ENG-412` or `github:acme/shop#90`. The header shows it in mono. The issue is never the key: an issue key would collide with task keys on the desk, and two runbooks may work on one issue |

Every `priory.runbook.*` message carries exactly one of `batch`, a batch's key, or `runbook`, a
standalone key. The tables keep the key in their `batch` column, which a later migration may
rename.

## How it starts

Each way publishes one `priory.runbook.opened` message with every first step in it. A runbook of 19
pull requests is one message, not 20, so every machine mints the same step ids from it.

| From | How |
| ---- | --- |
| The web view | New runbook on the Runbooks page, or the empty page's form: a title, a box for the list, and the repository that `#12` means. The preview under the box comes from `POST /api/runbooks` with `"preview": true`, so one parser reads the list and the inbox titles its pull requests. Start runbook sends `POST /api/runbooks` |
| The CLI | `priory runbook new [DIR] --title TEXT [--key SLUG] [--issue KEY] [--repo OWNER/NAME] [LINE...]`, or the lines on stdin. It prints the key. `new` and `close` are person verbs, so a run cannot use them |
| An agent | The `runbook` tool, with the body and limits of `POST /api/runbooks` through one `New` type, or `key` and `close`. It is offered where `notify` is: a task run and a jam agent's run. The runbook records the task's key as `task`, so Talk can open it |

One parser reads the list in all three, one step from each line that is not blank:

| Line | Step |
| ---- | ---- |
| A pull request link, `owner/name#12`, or `#12` with the repository given | A `pull_request` step. Text after the reference becomes the step's title. A pull request key may not name `.` or `..` as its owner or repository |
| Starts with `$ ` | A `command` step. The rest of the line is its command and its title |
| Anything else, a Linear issue included | A `command` step with that line as its title and no command. The paste does not read the issue's state |

The parser refuses the whole list, and names the first line it cannot take:

| Case | Message |
| ---- | ------- |
| A pull request already in the list, in any case | `Line 3 names acme/shop#301 again, after line 1.` |
| `#12` with no repository | `Line 3 names #12 with no repository: give one, as owner/name.` |
| A number that is no pull request, such as a leading zero | `Line 1 names acme/shop#012, which is no pull request.` |
| A title over 200 bytes | `Line 1 is longer than a title's 200 bytes.` |
| A repository that is not `owner/name` | `acme is no repository: write it as owner/name` |
| A 501st step: 500 is the order's limit | `The list has 501 steps, and a runbook holds at most 500.` |

The list's order is the runbook's order, and no gate is added: the order is the plan. A person adds
a gate where a step must wait, such as a review that waits on the backfill.

A first step's id is `s`, the message id's last 6 hex digits, then `-` and its 1-based place, such
as `s3f9a1c-4`. An `opened` without `known` opens a new runbook and is refused on a key that exists,
so two opens of one new slug never merge. With `known` true, on an open key it changes the title
only, and on a closed key it reopens the runbook with the steps it had and the new title. Both
ignore `steps`. An `opened` with the key of a batch is `refused`. The title takes at most 200 bytes.

## The command

`priory runbook` writes a runbook from a shell. Its verbs follow these rules beside the ones above.

- `show RUNBOOK [--json]` prints one row per step in order: its number, id, kind, environment,
  status, title and the steps it waits on. A closed standalone runbook still shows, and without
  `--json` a line on stderr says when it closed, by whom and why. On a machine that does not hold
  the batch, it lists only the operational steps. When this machine holds batches and none has
  that key, it also warns that the key matches no batch here: `priory batch show` lists the
  batches.
- `new` reads stdin only for a new key, with no `LINE` and stdin not a terminal. It waits until
  stdin ends, so a script or a `while read` loop that runs it with no list gives it `</dev/null`.
  A pull request line takes `https://github.com/owner/name/pull/12`, `owner/name#12`, or `#12` in
  the repository `--repo` names. `#12` without `--repo` and a title over 200 bytes are refused,
  and the error names the line.
- `new` takes `DIR` only as a folder with a `factory.toml`; any other first word is a line. A key
  this machine knows that is open takes the new title, and one that is closed reopens with its
  steps; either refuses lines, since `priory runbook add` adds a step.
- `new` prints the key before the daemon folds the open, so it cannot say whether the open held:
  when two `new` pick one key before either folds, the later one is `refused` on the log, its
  runbook is not opened, and `priory runbook show KEY` shows the first one's title and issue.
- `close` makes the runbook leave `/api/runbooks`, and every write to it but `new` is refused. A
  batch's runbook ends with its batch.
- `add` takes the step's id from the message's own id, so two adds never share one. With
  `--pull-request` and a link or `owner/name#12`, it adds a `pull_request` step, `--title` left
  out or not. That step reads its status from the inbox from then on, as a pasted line's does, and
  the holder watches it. `add` refuses a pull request that any step of the runbook already names,
  in any case, as `POST /api/runbooks/{key}/steps` does: `runbook:review already has
  acme/shop#301, at step 4`. `#12` is refused, since `add` takes no `--repo`. `edit` changes
  the fields it names, and the step keeps its place: `--env ''` or `--command ''` clears that
  field. `remove` removes the step and its gates.
- `move` takes a step of either kind. Each runner places the one move in the order it holds, so a
  move made at the same time elsewhere keeps its place too.
- `gate` makes `STEP` wait on `OTHER`, at its start, or at its merge with `--merge`. A gate that
  closes a loop is refused. `done` marks a step done, with the version a deploy shipped.

## Who owns it

The owner is the person in the opening message's `by`, at most 100 bytes. Any person who can write
to the view may edit a runbook. Only Close records who ended it.

| Opened from | `by` |
| ----------- | ---- |
| The view | `me` |
| The CLI | `$USER`, or `--by` |
| An agent | The person whose request created the task, or the task's key, cut to 100 bytes on a character's edge, when no person asked for it, as for a task from an issue label |

An agent's run closes, retitles or reopens only a runbook whose `task` is its own, and reopens only
one that its task closed. It may not write to a batch's runbook. A person may close any. A task
holds at most 5 open runbooks, counting those it sent that this machine has not read yet, since the
holder polls each repository they name. The fold signs an opening's first steps with its `task`.
Each other write of the tool is signed with the task's key, and only the opening names the person.
The daemon checks who may write as it sends the message. The fold does not check it again, so
anyone who can write to the log can forge a close.

Talk sits in the header of a runbook that a task opened. `GET /api/runbooks` gives its head `talk`,
the newest task here with that key. Talk opens the task's page at Say while it is active, or Add
about the runbook once it ended.

### The holder

The holder is the one runner that watches the runbook's pull requests. It is also the one that is
to send the push for a ready step, so no push is sent twice, once that push is built.

| Case | Holder |
| ---- | ------ |
| Opened on a runner | The runner in the `runner` of the message that first opened the key, kept in `runbook_holders`. A reopen keeps it |
| Opened from a view-only machine | Its message has no `runner`, so the first runner by name in `runners/` |
| Fewer than two runner files | Each machine goes by its hostname, which no file needs to match, and holds every runbook |
| The holder's file leaves `runners/` | The next runner by name after it, else the first. Each machine works the holder out from that runner and the runner files, so a hand-off needs no message |

The fold refuses a runbook message whose `runner` has no runner file. Only a standalone runbook has
a holder. A `pull_request` step in a batch's runbook is not watched yet.

## How it ends

`priory.runbook.closed` ends it, from Close runbook on the page, `priory runbook close`, or the
agent's tool. A closed runbook leaves the tabs, and the holder drops its pull requests
from its watch list. Opening the same key again reopens it with its steps. A message that names a
closed runbook, other than `opened`, is `refused`.

A runbook whose steps are all done or merged does not close by itself, since the person may still
add a step. Its header says "All 19 done." with Close runbook as the primary button.

## Pull request steps

A `pull_request` step stores only its pull request, such as `github:acme/shop#301`, in the side
table `runbook_pull_requests`. Its status is read on each request by `pull_request_at`, the query
that gives a task's pull request summary, from the inbox's `github.pull_request*` and
`github.check_run*` events. Nothing new is stored, and no new call goes to GitHub. Without a
`title`, the page shows the pull request's title.

| `status` | When |
| -------- | ---- |
| `merged`, `closed` | The newest `github.pull_request.closed` event, with `merged` true or false |
| `done` | A person marked it done while it is open, such as after their own review. `undo` on `priory.runbook.done` clears who and when |
| `waits on step N` | A gate before it holds |
| `draft` | The newest `github.pull_request.draft_state` event says it is a draft, whatever its checks and review say |
| `<name> failing`, `changes requested`, `CI running`, `ready to merge`, `ready to review` | As the [pull request summary](../../DESIGN.md#pull-request-summary) reads its checks and latest review |
| `not seen yet` | The inbox has no event for it yet, such as in the first minute after a repository joins the watch list |

A step counts as done once it is `merged` or `done`, and drops out of the count when `closed`. A
merge overrides Done. A `draft` step is never ready for a person: it shows as a step to come, as
`to do` does, and stays out of the page's ready count. A stack step whose lowest open pull request
is a draft reads `draft` too. The intake publishes the draft state from the query it already runs,
at no extra request, when a pull request opens as a draft and at each change either way
([pull-requests.md](../intake/pull-requests.md#drafts)). A change shows at the next poll, a minute
at most.

Every runner and view-only machine reads `factory.intake` and applies `priory.runbook.*` in log
order, so each one holds every standalone runbook and shows the same live status. A batch's
runbook shows its stack steps on the batch's own runner only.

### What polls it, and at what cost

The holder adds each open runbook's pull requests to its
[watch list](../intake/watches.md#what-it-watches), each watch marked `runbook`.

| Pull request | Watched |
| ------------ | ------- |
| Open | At rank 1 |
| Merged or closed under 7 days ago | At rank 3, which keeps its reviews, comments and merge-commit checks read |
| In a closed runbook | Not watched |

The intake polls a watched repository with 4 REST requests and 1 GraphQL query a poll, and one more
GraphQL page for each 25 open pull requests
([github-polling.md](../intake/github-polling.md#calls-and-cost)). That query reads every open pull
request of the repository, so a runbook's pull requests cost nothing on top of their repository.

| Runbook | Extra calls |
| ------- | ----------- |
| 19 pull requests in a repository a trigger or task already watches | none |
| 19 pull requests in 1 repository no one watches | 5 a poll: at one poll a minute, 240 REST and 60 GraphQL requests an hour, against 5,000 of each |
| 19 pull requests across 3 repositories no one watches | 15 a poll: 720 REST and 180 GraphQL requests an hour |

A merge reaches the step through the closed event on the `issues/events` stream. A first poll reads
only the newest page of events, so the intake reads each runbook pull request that is not open by
number, once while it runs: 2 REST requests for a closed one, 1 for a number GitHub does not know
([github-polling.md](../intake/github-polling.md#runbook-pull-requests)). A repository that only
runbook steps name, such as a mistyped one, keeps its fetch error on those steps as "repository
read failing". It stays out of the source's health and raises no alarm. A repository a trigger or
task names keeps its alarm.

## What a write does

Each write on the page mirrors one `priory runbook` command. Its endpoint, in `serve/runbooks.rs`,
shares `runbook/write.rs` with the CLI.
The server checks the write against this machine's state and publishes it on the log itself, as
`POST /api/memories/{id}/accept` does, so editing works while the daemon restarts.

```mermaid
sequenceDiagram
    accTitle: What a runbook write does
    participant P as The page
    participant S as serve
    participant L as The log
    participant D as Each machine's daemon
    P->>S: POST /api/runbooks/{key}/steps/{step}/move
    S->>S: check against this machine's state
    S->>L: publish priory.runbook.order
    S-->>P: 200, with the id of the message
    P->>P: draw the move over the list it read
    L->>D: the message, in log order
    D->>D: fold it, and record it in the inbox
    P->>S: GET /api/runbooks?folded=<message>
    S-->>P: noted, or refused
    P->>P: draw the list read again
```

In words: the page sends one write. The server checks it, publishes it and answers the id of its
message. The page draws the change at once, over the list it read. Each machine's daemon folds the
message when it reads the log, and records it in the inbox even when it changes nothing, so the
revision moves. The page asks `GET /api/runbooks?folded=`, with at most 64 message ids, whether this
machine folded each one, `noted` or `refused`, and then draws the list read again.

| Case | What happens |
| ---- | ------------ |
| Two people move different steps at once | Both keep their move. A move sends one place, as a `priory.runbook.order` with `step` and one of `top`, `before` or `after`, and each machine places that step in the order it holds. `steps` stays in the message, as the publisher saw it with the move made, for a release that reads only that and for a step, such as a stack step, that the order held here lacks. An order that carried only the whole list made the second of two moves undo the first |
| Quick presses | A move is drawn at once and the next press works from that order, so each press sends its own place and the fold applies them in order |
| The fold is late | 10 s after the answer the page reads once more, then says the list has not caught up, until the fold lands |
| The write answers 504 | The page reads the runbooks again and says so. It never sends the write again by itself. A 504 that has not folded leaves the wait, and its warning stays as a note |
| A write kept on the device an hour | It leaves the wait too |
| An add with a gate | The gate is sent once this machine has folded the add, since the server knows the new step only then. The add stays on the device until then, so a reload sends it. An add with no id from the server sends no gate |
| An edit with a gate | The gate is sent once the edit and its move have answered, and only once the move answered 200 |

[DESIGN.md](../../DESIGN.md#runbooks-page) says what the page shows in each case.

## The endpoints

`{key}` is a batch id or a slug, as in the page's URL, and `by` is `me`. Each answers
`{"ok": "<what the CLI prints>"}` and the id of the message it published as `message`, with the new
id for an add or a note. A malformed body gets `400`, an unknown runbook, step, gate or note `404`,
a write the fold would refuse, such as a gate that closes a loop, `422`, a log that cannot be
reached `503`, and a log that may hold the write `504`, with `message`. The CLI's refusals say which
of these they match. [serve-writes.md](../reference/serve-writes.md#runbook-writes) lists each reply.

| Endpoint | CLI | Body |
| -------- | --- | ---- |
| `POST /api/runbooks` | `priory runbook new` | `title`, then optionally `key`, `issue`, `repo` and `lines`, an array of strings. `"preview": true` answers `{"steps": [...]}`, or `422` with the line it refuses, and publishes nothing |
| `POST /api/runbooks/{key}/steps` | `priory runbook add` | `kind`, `title`, `pull_request` (as `--pull-request`, such as `github:acme/shop#301`), `environment`, `command` and one of `"top": true` or `after`. A pull request the runbook already has gets `422` |
| `POST /api/runbooks/{key}/steps/{step}/edit` | `priory runbook edit` | the fields to change. `environment` or `command` sent empty clears it |
| `POST /api/runbooks/{key}/steps/{step}/remove` | `priory runbook remove` | `{}` |
| `POST /api/runbooks/{key}/steps/{step}/move` | `priory runbook move` | one of `"top": true`, `before` or `after` |
| `POST /api/runbooks/{key}/steps/{step}/done` | `priory runbook done` | optionally `version`, or `"undo": true` |
| `POST /api/runbooks/{key}/gates` | `priory runbook gate` | `step`, `after`, and `moment` or `"remove": true` |
| `POST /api/runbooks/{key}/notes` | `priory runbook note` | `text`, or `remove`, a note id |
| `POST /api/runbooks/{key}/close` | `priory runbook close` | optionally `reason` |

## After an upgrade

Each start rebuilds, from all its messages in log order, each runbook that has a message above its
mark, whatever its outcome. So writes that a rollback refused or applied in part apply in full on
the next upgrade. The mark and the fold version of the release that last started sit in
`runbook_backfill`. After an upgrade to a higher fold version, every message counts, since the
older build moved the mark past messages it folded only in part. Nothing prunes runbook messages
from the inbox, so a rebuild finds them all. A message once noted skips the runner check, so a
runner file removed since does not empty its runbook.

| Fold version | State schema | What its rebuild adds |
| ------------ | ------------ | --------------------- |
| 1 | 222: `runbooks` and `runbook_backfill` | Standalone runbooks. A release before 222 ignores `opened` and `closed` and refuses the other writes to one |
| 2 | 223: `runbook_pull_requests` | `pull_request` steps that an older release refused, and the pull request an edit there left in place |
| 3 | 224: `runbook_holders` | Each runbook's holder |
| 4 | none | Moves folded as one step's place, and `done`'s `undo`, which an older release folded as a whole order and as a done |

A change that makes the fold apply a message it refused, ignored or left out before raises `FOLD` in
`runbook/fold.rs`, and adds any new table of a runbook's rows to `ROWS`. It needs no mark of its
own.

## Why it works this way

| Decision | Reason |
| -------- | ------ |
| A store on the log, with no task per runbook | A task would bring a workflow, a lane and a run that a checklist does not need, and the desk already shows a ready step without one |
| The key is a slug, and the issue is a link | An issue key would collide with task keys on the desk, and one issue may need two runbooks |
| One message opens a runbook with all its steps | A pasted list of 19 lands at once, and every machine mints the same ids from the one message |
| One step kind for any pull request | `pull_request` names a pull request no task owns, in a standalone runbook or a batch's. A stack step stays the batch's own |
| Status is read from the inbox | No new store or poll exists to go stale |
| The watch list pays for polling | A watched repository costs nothing more, and a closed runbook stops its polling |
| Writes go to the log, not the daemon | The server publishes each write itself, as the memory verdicts do, so editing works while the daemon restarts |
| Done stays on a pull request step | "Review these 19" ends at the person's review, which may come long before the merge |
| Only the first ready step is to reach the desk | A person who reviews in order wants the next one, not 19 items |
| An agent closes only its own task's runbook | A person may close any |
| No drag on a phone | Move up, Move down and Move to… do the same work without fighting the page's scroll |

## What is not built

- The Herdr panel. It would read the same endpoints.
- A closed runbook is not readable under Every runbook yet. It never comes back to the tabs unless
  reopened. See [cockpit-patterns.md](../design/cockpit-patterns.md#later-slices), slices 4 (ready
  steps), 6 (Run…) and 9 (Every runbook), which apply to both kinds of runbook.
- Ready steps on the desk and the holder's push. A standalone runbook is to put at most its first
  ready step on the desk, so 19 pull requests ready to review make one item. A `draft` step is
  never ready, so it is never that item.
- The step panel has no Run… and no "why it is ready" line, and an operational step's status is
  only "to do" or "done", until those slices.
- A drag handle on a wide screen.
- The paste does not read a Linear issue's state.
- The header does not link the issue, and no palette finds a runbook by it yet.
- `r`, `t`, `R`, `v` and `Ctrl+P` wait on Run…, Talk's key, Refresh, a picked step apart from the
  cursor, and the palette.
