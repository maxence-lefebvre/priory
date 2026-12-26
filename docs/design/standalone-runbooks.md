# Runbooks that belong to no batch

A person often has a list to work through that no batch planned, such as "review these 19 pull
requests in this order, and run the backfill between the third and the fourth". They want to write
it in a minute and tick it off as they go. [cockpit-patterns.md](cockpit-patterns.md#a-runbook-belongs-to-a-batch)
ties every runbook to a batch, so that list has no home. This note designs a standalone runbook, pull
request steps that no task owns, and editing in the web view. It reuses the `priory.runbook.*`
messages, the Runbooks page and the cockpit note's slices wherever they fit.

Status: built. Slices 1 to 7 are built: the `runbook:` key, the `opened` and `closed`
messages, `priory runbook new` with a pasted list, `close`, `pull_request` steps, the holder's
watch list, the write endpoints, the page's editor, its keys, and the agents' `runbook` tool with Talk ([tools.md](../reference/tools.md#runbooktitle-key-issue-repo-lines-close-reason),[tools.md](../reference/tools.md#runbooktitle-key-issue-repo-lines-close-reason),
[watches.md](../intake/watches.md#what-it-watches), [events.md](../reference/events.md#runbooks),
[serve.md](../reference/serve.md#runbooks), [cli.md](../reference/cli.md#priory-runbook)). The
mockups are on the author's machine: the page empty, with one runbook of 19 pull requests, with a
blocked step, and with the editor open, each at 390 and 1280 px in Graphite light and dark. A
person reviewed them.

Out of scope: the Herdr panel that the issue also asks for. It reads the same endpoints once they
exist, and gets its own note.

## What stays and what changes

Today a runbook's key is its batch's key. The fold refuses a message whose `batch` does not start
with `batch:`, and `GET /api/runbooks` serves only going batches. Writes come from the 7 write
commands of `priory runbook`. The web view reads and never writes.

This design keeps that model and adds three things:

- **A second kind of key**, `runbook:<slug>`, for a runbook that no batch owns. Every message,
  table and command takes either key.
- **A `pull_request` step**, an operational step that names one pull request. Its status is read
  from the intake's events on each request, as a stack step's is.
- **Write endpoints** under `/api/runbooks`, one per `priory runbook` command, and an editor on the
  page that uses them.

A batch's runbook changes in one way only: it may hold `pull_request` steps too, since the step kind
is not tied to the key. Its stack steps, gates, page and messages stay as they are.

## A standalone runbook

### Its key

The key is `runbook:` and a slug of lowercase letters, digits and hyphens that starts with a letter,
at most 64 bytes, such as `runbook:invoice-api-review`. The person may pick it. Otherwise the slug
comes from the title, and a taken one gets `-2`, `-3` and so on. The page's URL is
`/runbooks/invoice-api-review`, beside `/runbooks/4` for batch 4. A slug that starts with a letter
can never be taken for a batch id.

A runbook may also name one issue as `issue`, such as `linear:ENG-412` or `github:acme/shop#90`. The
header links it, and the [palette](cockpit-patterns.md#the-ranked-changes) finds the runbook by it.
The issue is never the key: two runbooks may work on one issue, and an issue key would collide with
task keys on the desk.

### How it starts

Each way publishes one `priory.runbook.opened` message with every first step in it. A runbook of 19
pull requests is one message, not 20.

| From | How |
| ---- | --- |
| The web view | New runbook on the Runbooks page, or the empty page's form: a title, a box for the list, and the repository that `#12` means. A preview under the box shows each step it read. Start runbook sends `POST /api/runbooks` |
| The CLI | `priory runbook new [DIR] --title TEXT [--key SLUG] [--issue KEY] [--repo OWNER/NAME] [LINE...]`, or the lines on stdin. It prints the key |
| An agent | A `runbook` tool with the endpoint's fields. `by` is the task's person, as [Who owns it](#who-owns-it) says, and the runbook records the task's key as `task` so Talk can open it |
| A pasted list | The same box in the view, the same stdin in the CLI, and the same `lines` field in the tool, read by one parser |

The parser reads one step from each line that is not blank:

- A pull request link, `owner/name#12`, or `#12` with the repository given, becomes a
  `pull_request` step. A line may hold text after the reference; that text becomes the step's title.
- A line that starts with `$ ` becomes a `command` step. The rest of the line is its command and its
  title.
- Any other line becomes a `command` step with that line as its title and no command.
- A line that names a pull request already in the list is refused with its line number, as is a list
  of more than 500 steps, the order's limit.

The list's order is the runbook's order. No gate is added: the order is the plan, and a person adds
a gate where a step must wait, such as a review that waits on the backfill.

### The command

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
- `add` takes the step's id from the message's own id, so two adds never share one. `edit` changes
  the fields it names, and the step keeps its place: `--env ''` or `--command ''` clears that
  field. `remove` removes the step and its gates.
- `move` takes a step of either kind. Each runner places the one move in the order it holds, so a
  move made at the same time elsewhere keeps its place too.
- `gate` makes `STEP` wait on `OTHER`, at its start, or at its merge with `--merge`. A gate that
  closes a loop is refused. `done` marks a step done, with the version a deploy shipped.

### Who owns it

The owner is the person in the opening message's `by`: `me` from the view, `$USER` or `--by` from
the CLI, and the task's person from an agent: the person whose request created the task, or the
task's key when no person asked for it, as for a task from an issue label. The header shows "Opened by ana". Any person who can
write to the view may edit a runbook, as with a batch's runbook today. Only Close records who ended
it.

The **holder** is the runner in the `runner` of the message that first opened the key; a reopen
keeps it. From a view-only machine, it is the first runner by name in `runners/`. A factory with no
runner files has one runner, which holds every runbook. The holder posts the runbook's
pull requests on its watch list and sends the push for a ready step (cockpit slice 4), so no push is
sent twice. A holder whose file leaves `runners/` hands the runbook to the next by name.

### How it ends

`priory.runbook.closed` ends it, from Close runbook on the page, `priory runbook close`, or the
agent's tool. A closed runbook leaves the tabs and the desk, and the holder drops its pull requests
from its watch list. Opening the same key again reopens it with its steps.

A runbook whose steps are all done or merged does not close by itself. Its header says "All 19
done." with Close runbook as the primary button, since the person may still add a step.

### What every runner and the diocese read

Every runner and view-only machine already reads `factory.intake` and applies `priory.runbook.*`
in log order, so each one holds every standalone runbook. Each one has the intake's pull request
events in its inbox too, so each machine shows the same live status. A batch's runbook keeps showing
its stack steps on the batch's own runner only, as today.

### The messages

Subject: the runbook's key. Every message keeps its fields and gains one rule: it carries exactly one
of `batch`, a batch's key, or `runbook`, a standalone key. The tables keep the key in their `batch`
column, which a later migration may rename.

| Message | Change |
| ------- | ------ |
| `priory.runbook.opened` | New. `runbook`, `title` (at most 200 bytes), `issue` (optional), `task` (optional, the agent's task key) and `steps`, each as an add of `priory.runbook.step` carries it. A first step's id is `s`, the message id's last 6 hex digits, then `-` and its 1-based place, such as `s3f9a1c-4`, so the rule for an operational step's id widens to take that suffix. Without `known`, it opens a new runbook and is refused on a key that exists, so two opens of one new slug never merge. With `known` true, on an open key it changes the title only, and on a closed key it reopens the runbook with the steps it had and the new title; both ignore `steps` |
| `priory.runbook.closed` | New. `runbook`, and `reason`, optional text |
| `priory.runbook.step` | Gains the kind `pull_request` and the field `pull_request`, such as `github:acme/shop#301`. Its `title` becomes optional: without one, the page shows the pull request's title |
| `priory.runbook.done` | Gains `undo`, a boolean: true clears who and when, so a step ticked by mistake can be unticked |
| `priory.runbook.order` | Gains `step` and one of `top`, `before` or `after`: the one step a person moved, which each machine places in the order it holds. `steps` stays, as the publisher saw it with the move made |
| `priory.runbook.gate`, `.note` | No change beyond the key |

A message that names a closed runbook, other than `opened`, is `refused`. An `opened` with the key
of a batch is `refused`.

## Pull request steps

### Live status

A `pull_request` step stores only its pull request. Its status is read on each request by
`pull_request_at`, the query that already gives a task's pull request summary from the inbox's
`github.pull_request*` and `github.check_run*` events. Nothing new is stored, and no new call goes to
GitHub.

| `status` | When |
| -------- | ---- |
| `merged`, `closed` | The newest `github.pull_request.closed` event, with `merged` true or false |
| `done` | A person marked it done while it is open, such as after their own review |
| `waits on step N` | A gate before it holds |
| `<name> failing`, `changes requested`, `CI running`, `ready to merge`, `ready to review` | As the [pull request summary](../../DESIGN.md#pull-request-summary) reads its checks and latest review |
| `not seen yet` | The inbox has no event for it yet, such as in the first minute after a repository joins the watch list |

A `pull_request` step counts as done once it is `merged` or `done`, and drops out of the count when
`closed`. The issue asks for no manual ticking of what Priory can see, but "review these 19" ends at
the person's review, which may come long before the merge. So Done stays available. A merge
overrides it.

### What polls it, and at what cost

The holder adds each open runbook's pull requests that are not merged or closed to its watch list, as
a subscription adds a resource (see [watches.md](../intake/watches.md#what-it-watches)). The
intake then polls their repositories as it polls any watched repository: 4 REST requests and 1
GraphQL query a poll, with one more GraphQL page for each 25 open pull requests (see
[github-polling.md](../intake/github-polling.md#calls-and-cost)). That query already reads every
open pull request of the repository, so a runbook's pull requests cost nothing on top of their
repository.

| Runbook | Extra calls |
| ------- | ----------- |
| 19 pull requests in a repository a trigger or task already watches | none |
| 19 pull requests in 1 repository no one watches | 5 a poll: at one poll a minute, 240 REST and 60 GraphQL requests an hour, against 5,000 of each |
| 19 pull requests across 3 repositories no one watches | 15 a poll: 720 REST and 180 GraphQL requests an hour |

A merge reaches the step through the closed event on the `issues/events` stream. Reviews and checks
on a closed pull request are read for 7 days when a task owned it. A runbook's pull requests join
that set, so a late check after a merge still shows.

A first poll reads only the newest page of events, so a pull request that closed before its
repository joined the list would stay "not seen yet". The intake reads each runbook pull request
that is not open by number, once while it runs: 2 REST requests for a closed one, 1 for a number
GitHub does not know (see [github-polling.md](../intake/github-polling.md#runbook-pull-requests)).
A repository that only runbook steps name, such as a mistyped one, fails on those steps as
"repository read failing", and raises no alarm. A repository a trigger or task names keeps its
alarm.

## Editing in the view

### The endpoints

Each write mirrors one `priory runbook` command, as the other [writes](../reference/serve.md#writes)
do. The server checks it against this machine's state and publishes it on the log itself, as
`POST /api/memories/{id}/accept` does, so it needs no daemon. `{key}` is a batch id or a slug, as in
the page's URL. `by` is `me`. Each answers `{"ok": "<what the CLI prints>"}`, with the new id for an
add or a note. A malformed body gets `400`, an unknown runbook or step `404`, and a write the fold
would refuse, such as a gate that closes a loop, `422`.

| Endpoint | CLI | Body |
| -------- | --- | ---- |
| `POST /api/runbooks` | `priory runbook new` | `title`, then optionally `key`, `issue`, `repo` and `lines`, an array of strings |
| `POST /api/runbooks/{key}/steps` | `priory runbook add` | `kind`, `title`, `pull_request`, `environment`, `command` and one of `"top": true` or `after` |
| `POST /api/runbooks/{key}/steps/{step}/edit` | `priory runbook edit` | the fields to change |
| `POST /api/runbooks/{key}/steps/{step}/remove` | `priory runbook remove` | `{}` |
| `POST /api/runbooks/{key}/steps/{step}/move` | `priory runbook move` | one of `"top": true`, `before` or `after` |
| `POST /api/runbooks/{key}/steps/{step}/done` | `priory runbook done` | optionally `version`, or `"undo": true` |
| `POST /api/runbooks/{key}/gates` | `priory runbook gate` | `step`, `after`, and `moment` or `"remove": true` |
| `POST /api/runbooks/{key}/notes` | `priory runbook note` | `text`, or `remove`, a note id |
| `POST /api/runbooks/{key}/close` | `priory runbook close` | optionally `reason` |

A move sends one place, not the whole order, so two people who move different steps at once both
keep their move. The server and the CLI publish it as a `priory.runbook.order` that names the one
step and its place, and each machine places it in the order it holds when it folds the message. An
order that carried only the whole list, as before slice 4, made the second of two moves undo the
first. The message still carries `steps`, the order the publisher saw with the move made, for a
release that reads only that, and for a step, such as a stack step, that the order held here lacks.

### Each action on a phone and with the keys

The editor is one form for add and edit. On a phone it is a sheet over the page, with Cancel and
Save step side by side at its foot. On a wide screen it takes the 340 px step panel at the right,
in place of the step's detail. The form has the kind as a segmented control (Pull request,
Command, Other…), the title, the pull request or the command, where it runs, its place, and a box
"Step N, title, waits on this step" that adds the gate.

Each row ends in a menu button. Its menu holds Edit, Add after, Move up, Move down, Move to…, Add a
gate and Remove. On a phone, Move to… opens a list of the steps to pick the new place, since a drag
would fight the page's scroll. A wide screen may add a drag handle in a later slice.

| Action | Phone | Wide | Keys |
| ------ | ----- | ---- | ---- |
| Add | Add step in the header, or Add after in a row's menu, opens the sheet | the same, in the step panel | `a` adds after the step under the cursor |
| Edit | Edit in the step's page or menu | Edit in the step panel | `e` |
| Move | Move up, Move down or Move to… in the menu | the same | `Shift+J` and `Shift+K` move the step one place |
| Remove | Remove in the menu, which arms first | the same | in `m`, the menu |
| Done | Done in the step page's sticky bar, which arms first | Done at the step panel's foot | `x` arms, a second `x` sends |
| Note | Add a note under the steps | the same | none: Tab reaches it |
| Close | Close runbook in the header, which arms first | the same | `Shift+D` arms, as Delete does in the cockpit note |

`Enter` opens the picked step's page on a phone and focuses its main action on a wide screen. `/`
focuses the filter, and `j`, `k`, `[` and `]` move as the cockpit note says. The key hint bar reads
`j k` move, `a` add, `e` edit, `x` done, `Shift J K` reorder, `m` menu, `/` filter and `?` all keys.
Every single key follows the shortcut rules: none fires in a field or an open sheet, and the device
setting turns them all off.

### How it maps to the cockpit slices

| Cockpit slice | Here |
| ------------- | ---- |
| 3: operational steps, gates and notes in the view | Replaced by slices 4 and 5 below, which build the same actions on both kinds of runbook |
| 4: ready steps on the desk | Kept as it is. A standalone runbook puts at most its first ready step on the desk, so 19 pull requests ready to review make one item, not 19 |
| 8: the keys and the key hint bar | Reused, with `Shift+J` and `Shift+K` added. Built in slice 6 below |

## The page

The mockups show each of these.

- **Tabs**: batches and standalone runbooks together, in the order they started. A standalone
  runbook's tab is its title and "16 to do".
- **Header**: the title and the key in mono `--text-3`, then "3 of 19 done, updated 16:35. Opened by
  ana." and the issue as a mono link. Add step and Close runbook sit beside it as `.btn secondary`.
- **Rows**: as today, with a menu button at the end. A `pull_request` row shows the pull request's
  title, then its name as a mono link to GitHub, then its review and checks, such as "approved,
  4/4". A `command` row shows its command in mono on `--raised` and its environment as a tag.
- **A gate** that holds is a row of its own between the two steps, with the `lock` icon in
  `--warn-text`: "Step 5 waits on step 4, the backfill". The waiting step's pill says "waits on step
  4" in `--warn-text`. A gate that is met turns `--text-3`.
- **The step panel**, on a wide screen: "Step 4 of 20", the title, its status and environment, the
  command in a block with Copy and Edit, the steps that wait on it, its kind, why it is ready, and
  who wrote it. Run… and Done sit at its foot, Done as the primary.
- **The empty page** is the New runbook form, since a person who opens an empty page came to start
  one. It ends with the CLI line and "A batch gets its own runbook once it goes."

| State | What it shows |
| ----- | ------------- |
| Empty | The New runbook form: title, list, repository, the preview, and Start runbook |
| A list that reads nothing | "No step in this list. Paste a pull request link, owner/name#12 or #12, one per line." |
| A refused line | Under the box: "Line 7 names acme/shop#304 again." Start runbook stays off |
| All done | "All 19 done." with Close runbook as the primary |
| Not seen yet | The pill "not seen yet" in `--text-3`, and in the step panel "The intake has not read this pull request yet." |

## Decisions

- **One step kind for any pull request.** `pull_request` names a pull request no task owns, in a
  standalone runbook or a batch's. A stack step stays the batch's own.
- **Status is read, not stored.** A pull request step reads the same inbox events as the pull
  request summary, so no new store or poll exists to go stale.
- **The watch list pays for polling.** A runbook's pull requests join the holder's watch list, so a
  watched repository costs nothing more, and a closed runbook stops its polling.
- **One message opens a runbook with all its steps.** A pasted list of 19 lands at once, and every
  machine mints the same ids from the one message.
- **Writes go to the log, not the daemon.** The server publishes each write itself, as the memory
  verdicts do, so editing works while the daemon restarts.
- **No drag on a phone.** Move up, Move down and Move to… do the same work without fighting the
  scroll.

## Open questions

1. **A task per runbook, or a store next to tasks?** The issue asks this. Recommendation: the store
   on the log that runbooks already use. A task would bring a workflow, a lane and a run that a
   checklist does not need, and the desk already shows a ready step without one.
2. **Is the key a slug or an issue?** Recommendation: a slug, with the issue as a link. An issue key
   would collide with task keys, and one issue may need two runbooks.
3. **Does Done stay on a pull request step?** Recommendation: yes, since a review ends before the
   merge. A merge or close overrides it.
4. **How many ready steps of one runbook reach the desk?** Recommendation: the first by place. A
   person who reviews in order wants the next one, not 19 items.
5. **Does a closed runbook stay readable?** Recommendation: yes, under Every runbook (cockpit slice
   9), read from the log. It never comes back to the tabs unless reopened.
6. **May an agent close a runbook it did not open?** Recommendation: no. An agent may close only a
   runbook its own task opened. A person may close any.
7. **Does the paste read Linear issues?** Recommendation: not in these slices. A Linear line becomes
   a plain step titled with the line, and a later slice can show the issue's state.

## Later slices

Each slice is one pull request of at most about 500 changed lines, with its tests and docs. The
standalone runbook comes first, then editing.

1. Built. The `runbook:` key and the `opened` and `closed` messages in the fold;
   `GET /api/runbooks` and `priory runbook show` serve standalone runbooks; `priory runbook new`
   with `--title`, `--key` and `--issue`, and `close`. Steps are operational steps only. The page
   shows a standalone runbook read-only, with its tab and header, so it does not break on one. A
   release before schema 222 ignores `opened` and `closed` and refuses the other writes to a
   standalone runbook. Each start of a release with that schema rebuilds, from all its messages in
   log order, each runbook that has a message above its mark, whatever its outcome, so writes a
   rollback refused or applied in part apply in full on the next upgrade. A message once noted
   skips the runner check, so a runner file removed since does not empty its runbook. A later slice that makes the fold
   apply a message it refused before raises `FOLD` in `runbook/fold.rs`, and adds any new table of
   a runbook's rows to `ROWS`. It needs no mark of its own. Nothing prunes runbook messages from
   the inbox, so a rebuild finds them all.
   `priory runbook new` and `close` are person verbs, so a run cannot use them. Slice 7 gives
   agents their own tool.
2. Built. The `pull_request` step kind and its status from `pull_request_at`; the list parser
   behind `new`'s lines and stdin; the page shows the pull request's title, name and status. The
   pull request sits in a side table, `runbook_pull_requests`, as the state's migrations need to
   run again. The fold version is 2, so the first start after an upgrade from a release before
   schema 223 rebuilds each runbook from its messages, with the `pull_request` steps that release
   refused, and the pull request an edit there left in place.
3. Built. The holder, its watch list entries for open runbooks' pull requests, and their 7 days
   of re-reads after a merge. The runner of the first `opened` sits in a side table,
   `runbook_holders`, at schema 224, and the fold version is 3, so the first start after an upgrade
   rebuilds each runbook and gives it its holder. Each machine works the holder out from that
   runner and the runner files, so a hand-off needs no message. An open pull request is watched at
   rank 1; one merged or closed under 7 days ago at rank 3, which keeps its reviews, comments and
   merge-commit checks read; a closed runbook watches none. Only a standalone runbook has a holder:
   a `pull_request` step in a batch's runbook is not watched yet. Under two runner files, the
   machine goes by its hostname, so it holds every runbook. Each watch of a step is marked
   `runbook`: a repository that only such watches name keeps its fetch error on its steps, out of
   the source's health, and a pull request that is not open is read by number once. A pull request
   key may not name `.` or `..` as its owner or repository.
4. Built. The write endpoints of [the table above](#the-endpoints), each with its test, and
   `done`'s `undo`, in `serve/runbooks.rs`. They share `runbook/write.rs` with the CLI, whose
   refusals now say which answer they get: `404`, `422`, or `503` for a log that cannot be reached.
   A move names its one step, as [the endpoints](#the-endpoints) say. The fold version is 4, after
   the holder's 3, so the first start after an upgrade rebuilds each runbook, with the moves and
   undos an older release folded as a whole order and as a done.
5. Built, in two parts. Part A: New runbook and the empty page's form, whose preview comes from
   `POST /api/runbooks` with `"preview": true`, so one parser reads the list and the inbox titles
   its pull requests. Each row's menu holds Move up, Move down, Move to… and Remove, inline under
   the row as the batch page's entry menu is. Move to… is a native list of places, which a phone
   opens as its own picker. New runbook sits beside the tabs, since the mockups draw no place for
   it. The list changes only once the daemon folds a write, so each write answers the id of its
   message, and `GET /api/runbooks?folded=` says when this machine folded it, `noted` or
   `refused`. The fold records the message in the inbox even when it changes nothing, so the
   revision moves and the page reads again. Until then the page draws each move and removal over
   the list it read. A move is drawn at once and the next press works from that order, rather than
   holding the menu, so quick presses each send their own place and the fold applies them in
   order. 10 s after the answer the page reads once more, then says the list has not caught up,
   until the fold lands, and draws the list read again. A 504 that has not folded by then leaves
   the wait, and its warning stays as a note. A write kept on the device an hour leaves too. A write that answers 504 makes the page read the runbooks again and say
   so, and it never sends the write again by itself.
   Part B: Add step and Close runbook in the header, and Edit, Add after and Add a gate… in the
   row's menu. A row's title opens the step panel, which a phone shows as a sheet. The step form
   takes the panel's place. Its box "Step N, title, waits on this step" names the step after the
   form's place, and starts as the list has it, again whenever the place or that step changes. An
   edit sends its gate once the edit and its move have answered. An add sends it once this machine
   has folded the add, since the server knows the new step only then. The add stays on the device
   until that gate is sent, so a reload sends it. A save holds the page's writes from its first to
   its last, so a gate that waited never goes in between. An add or edit that is refused, or that
   Priory does not confirm, says what it did not send, and gives its words back to the form. One
   that Priory confirms only by its fold still says what it did not send, and an add with no id
   from the server sends no gate. An edit sent again with this machine's unfolded edits leaves
   out the fields its kind does not have. A save goes on to its gate only once its move answered
   200. Notes said within a second of each other join, and only a press clears one. Add a gate…
   is a native list of steps, like Move to…, and names a step the row already waits on as "Stop
   waiting on step N". Done and Close arm first, as Remove does. A step marked
   done offers Undo done, which needs no arming. Notes sit under the steps, with a field and a
   Remove that arms. A gate is a row of its own before the step it holds, and an operational step
   to do that a gate holds shows "waits on step N", as a pull request step does. Each new write
   goes through the same path as part A's, so it is drawn at once, waits for its fold, and says
   when it is late or refused. A refused add or edit opens its form again with its words. One
   refused while another form is open waits behind it, oldest first, and opens with its own note
   once the person saves or closes the open one. A refused note puts its text back in an empty
   field, and otherwise quotes it in its note. The open form, the forms that wait, each unsent
   note and the last note stay on the device, the last note until the next press. Forms that wait
   are kept as long and as many as the writes the page waits for. A step shows when it was written, and an edit that sends `environment` or `command`
   empty clears it. The panel has no Run… and no "why it is ready" line: Run… is cockpit slice 6,
   and an operational step's status is only "to do" or "done" until cockpit slice 4.
6. Built. The keys and the key hint bar, as cockpit slice 8 says, with `Shift+J` and `Shift+K`
   ([DESIGN.md](../../DESIGN.md#runbooks-page)). `x` opens the step's panel on a wide screen as it
   arms Done, since Done and its armed state are drawn there. Close takes `Shift+D`, the `D` of
   the table above. `r`, `t`, `R`, `v` and `Ctrl+P` wait on Run…, Talk's key, Refresh, a picked
   step apart from the cursor, and the palette.
7. Built. The agent's `runbook` tool, with the body and limits of `POST /api/runbooks` through
   one `New` type, or `key` and `close`. It is offered where `notify` is: a task run and a jam
   agent's run. A run closes, retitles or reopens only a runbook whose `task` is its own. Talk sits
   in the header of a runbook that a task opened: `GET /api/runbooks` gives its head `talk`, the
   newest task here with that key, and Talk opens its page at Say while it is active, or Add about
   the runbook once it ended. The fold signs an opening's first steps with its `task` when it has
   one. Each other write of the tool is signed with the task's key, and only the opening names the
   person. A run reopens only a runbook that its task closed, and a task holds at most 5 open
   runbooks, since the holder polls each repository they name. The daemon checks who may write as
   it sends the message, and the fold does not check it again, so anyone who can write to the log
   can still forge a close.

Then the cockpit note's slices 4 (ready steps), 6 (Run…) and 9 (Every runbook) apply to both kinds
of runbook.
