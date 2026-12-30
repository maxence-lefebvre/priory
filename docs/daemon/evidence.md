# Evidence

A run's result can carry evidence: screenshots, terminal recordings and screen recordings that show
the change working, so a person sees it work before reading the diff. The design is in
[reviewer-evidence.md](../design/reviewer-evidence.md).

## An evidence item

An item is one file of a run, which its result carries beside its `evidence` text. Priory ships no
recorder: a factory's own script makes the screenshots and videos.

| Kind | What it is | Accepted as | Who may add it |
| ---- | ---------- | ----------- | -------------- |
| `image` | A screenshot | PNG, JPEG, WebP | The step's `record` command |
| `cast` | A terminal recording | asciicast v2 | The `record` command, or the agent |
| `video` | A screen recording | MP4, WebM | The `record` command |

Each item has a one-line caption and the commit it was made at. Its file lives at
`PRIORY_HOME/evidence/<task>/<sha256>.<ext>`, outside every worktree, so no worktree sweep removes
it and no commit picks it up. Nothing changes a stored item.

## A step's `record` command

A model step names a command of the factory as its
[`record`](../reference/workflows.md#step-keys), such as `record = "scripts/record-login"`.
`priory check` refuses a path that leads outside the factory folder, so the script changes only by
a pull request on the factory, never on a task's branch.

When the step's result is stored, the daemon owes the command a run at the result's `commit`, or
the head of the task's branch when the result names none, and runs it again after a restart. It
runs it in the background, as a [`command` scorer](score.md#a-command-scorers-checkout) runs: in a
detached worktree of that commit under `PRIORY_HOME/records/`, removed after. So a file the agent
saved and did not commit, such as a `.env` it wrote, is not there to be shown.

Before the command runs, the daemon searches every tracked file of the checkout for the
[secrets Priory knows](#never-secrets), since a token committed into a fixture would be drawn on the
page. When one holds a value, nothing is recorded, and the reason names the file and the secret's
variable, never the value.

The command runs in its own process group, bounded by `command_timeout`, as a run's own: see
[Who calls a person's tool](tools.md#who-calls-a-persons-tool). Its environment holds
`PATH`, `LANG` and `TERM` of the daemon's, a new empty `HOME`, `PRIORY_TASK`, `PRIORY_COMMIT`,
`PRIORY_COMMAND` and `PRIORY_EVIDENCE`, and the secrets the step's `secrets` names, each under its `as` variable
([secrets.md](secrets.md)). `PRIORY_EVIDENCE` is the folder it writes each item to, with its
caption in a file of the same name followed by `.caption`, such as `login.png.caption`. An item
without a caption file is left out. On exit 0, the daemon admits each item and stores the ones that pass; on any other exit, none. The
result's `record` in [the task's API](../reference/serve.md#task-in-detail) says how it went.

## What an item was made at

An item can carry its shot: the viewport it was made on, `light` or `dark`, and the item it
replaces, which a page shows beside it as its before. A `record` command declares it in a JSON file
beside the item, named after it with `.shot`, such as `login.png.shot`:

```json
{"viewport": {"width": 390, "height": 844}, "scheme": "dark", "replaces": "login-before.png"}
```

Each key is optional. `replaces` names another file of the same run, or the id of an earlier item
of the task, and the item it names must be of the same kind. A `.shot` file over 1 KB, one with an
unknown key, or one with a side outside 1 to 10,000 pixels or another scheme leaves its item out,
as a missing caption does. A `replaces` that names no stored item of the same kind, or one whose
own `replaces` leads back to the item, keeps the item without it, and the record's `reason` says
why. An agent gives the same three with
`priory evidence add`'s `--viewport WxH`, `--scheme` and `--replaces ID`, which refuse the cast
when one is wrong. The command still takes only casts, so an image's shot comes from the `record`
command alone. A shot never changes once stored.

## Before and after

A step that sets [`record_before = true`](../reference/workflows.md#step-keys) beside its `record`
command gets each picture with its before. The same job first runs the command at the merge-base
of the result's commit and the repository's default branch, then at the commit. Each run has a
detached worktree of its own under `PRIORY_HOME/records/`, so the task's worktree is never used,
and both runs get the checks and the environment above. `PRIORY_SIDE` tells the command where it
runs: `before` or `after`. Without the key, the command runs once and gets no `PRIORY_SIDE`.

An item made before the change carries the merge-base as its commit. It is kept only when the run
at the commit made an item of the same file name, and that item then replaces it, unless its own
`.shot` file names another `replaces`. So the review page shows the two side by side. An item made
before with no item of its name at the commit is left out, and the run before stores nothing when
the run at the commit fails. Items made before count against the task's budget too.

The result's `record` in [the task's API](../reference/serve.md#task-in-detail) then holds
`before`: the merge-base's `commit_sha`, and the `state` and `reason` of the run there.

## A cast the agent adds

An agent adds a terminal recording from its run's pane with
`priory evidence add session.cast --caption "The migration, run twice"`, as it runs `priory gate`.
It works only where `PRIORY_SESSION` names a live run, and only for a file inside the run's
worktree, followed through symbolic links. The worktree must be at the head of the task's branch,
which is the commit the item carries. The command refuses an image or a video: an agent's
screenshot can show anything its run could reach, and no check reads pixels.

## Never secrets

An item is checked before it is stored, or it is not stored. The checks, in order:

1. **Size.** A file over 10 MB is refused.
2. **Type.** The file's first bytes must match an accepted type, whatever its name. An SVG or an
   HTML file is refused, since it can carry script.
3. **The door.** An image or a video comes only from a `record` command. A picture an agent names
   in an ask is not evidence: it shows on that ask alone, with the size and type checks above
   ([asks.md](asks.md#pictures-in-an-ask)).
4. **The caption.** It is one line of at most 200 characters, and holds no secret.
5. **The cast's text.** Its output events are joined into one stream, and its input events into
   another, so a value split across two events is found. The streams, the header's strings and the
   whole file are searched.
6. **The task's budget.** A task holds at most 20 items and 50 MB.

The secrets Priory knows are the values of the factory's secret variables, such as `[serve]
token_env`, each webhook's `secret_env` and [`[serve] redact_env`](../reference/factory.md#serve). A
value is searched whatever its length, where the screen's redaction skips a value under 8 bytes: a
short value that matches by chance refuses an item, which is the safe mistake. The parts of a value
that the screen also hides, such as a URL's password, are searched when they are 8 bytes or more.

A match refuses the item, naming the secret's variable, never its value. Priory does not redact it
and keep it: a recording that printed one secret may hold a second one Priory does not know. A
`record` command whose last line of output holds a secret fails without that line. No check reads
pixels, and the search knows only the secrets the factory names. A `record` command
records the task's committed code, which an agent wrote, as the person's Unix user, so code written
to read `~/.ssh` and draw it could. So the guarantee has two parts: no text item holds a secret
Priory knows, and every image and video was made by the factory's own script, from a checkout
searched for those secrets, in a process that was given none.

## On the task page

[`GET /api/evidence/{id}`](../reference/serve.md#evidence) serves an item's file to a token holder,
with headers that keep a browser from running it. Captions are agent text: show them as text. The
web view does not draw items yet; `priory evidence TASK` lists them in a terminal.

## On the pull request

The body `open-pr` writes gains an Evidence section after the summary and the `evidence` text: one
line per item, with its caption, kind and short commit. When the factory names its server's
address in [`[serve] url`](../reference/factory.md#serve), each line links to the task page,
`<url>/tasks/<id>`. Without it, the section holds the captions alone, escaped to show as text. No
bytes leave the machine: GitHub gets the captions and the links. The section lists the items
that existed when a person approved the step, the ones the approval covers. An item made after the
answer, such as one from a `record` command that finished late, shows in the API with `approved`
false and is not listed. A step the factory marks `autonomous` has no approval, and its section
lists every item.

## How long items stay

[The sweep](sweep.md) removes a task's items once the task has been `done`, `failed` or `dropped`
for 30 days, and never an active or asleep task's. It moves the files to `PRIORY_HOME/reclaim/` and
deletes them on a thread.

## Links instead of files

Evidence is the one kind of file Priory stores. What else an agent makes for a person to read,
such as a review, a chart or screenshots, it publishes elsewhere and passes as a
[link](../reference/tools.md#links) on its result, report or ask. A link is a few hundred bytes on
the log, which deletes nothing, where carrying files would grow it by gigabytes a year and need a
viewer of Priory's own. Priory stores the link and never fetches, embeds or previews what it
points at, so the web view's CSP stays as it is. The factory's agent prompt decides where an agent
publishes, so the core knows no host beyond the label of a Claude artifact.

Links to Claude artifacts have limits. Only Claude agents publish them, the person needs a
claude.ai account on each device, the content lives outside the factory's machines, and an
artifact stays private to its owner until shared. Priory cannot read claude.ai, so a card does not
say whether its artifact is shared.

## Open questions

- Should `open-pr` list a result's links in the pull request body, as it lists evidence? A private
  artifact linked from a public pull request shows readers a page they cannot open.
