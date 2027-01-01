# `serve` writes

The HTTP server's writes and webhooks: each `POST` and `DELETE` endpoint, its body and its reply.
[serve.md](serve.md) holds the reads, the status codes and the [`/api/events`](serve.md#apievents)
wait, and [serve-web.md](serve-web.md) the web view's files and its notifications.
[The server](../daemon/serve.md) explains where it runs, its token and its limits.

Each one under `/api` needs `Authorization: Bearer <token>`. A webhook under `/hooks` takes no
token: its signature, key or passcode is its authentication. [Status codes](serve.md#status-codes)
lists every code a write can get.

| Endpoint | CLI | Returns |
| -------- | --- | ------- |
| `POST /api/asks/{id}/answer` | `priory answer ID TEXT --revision N` | `{"ok": "<what the CLI prints>"}`. See [Writes](#writes) |
| `DELETE /api/asks/{id}/answer/{call}` | | as above, for a [held answer](#held-answers) |
| `POST /api/asks/{id}/dismiss` | `priory dismiss --expected N ID` | as above |
| `POST /api/asks/{id}/handover` | `priory handover --revision N ID [--person NAME]` | as above |
| `DELETE /api/asks/{id}/handover/{call}` | | as above, for a [held act](#held-seen-and-hand-over) |
| `POST /api/asks/{id}/takeback` | | as above |
| `POST /api/handovers` | | `{"handed": [...], "refused": [...], "unknown": [...], "unsent": [...]}`. See [Writes](#writes) |
| `POST /api/asks/{id}/overturn` | `priory overturn ID TEXT` | `{"ok": "<what the CLI prints>"}` |
| `POST /api/asks/{id}/comments` | | as above. See [Comments on a plan](../daemon/asks.md#comments-on-a-plan) |
| `POST /api/asks/{id}/comments/{comment}/delete` | | as above |
| `POST /api/tasks/{id}/review/drafts` | | `{"ok": "draft N kept on owner/repo#7"}`. See [Reviews](serve.md#reviews) |
| `POST /api/tasks/{id}/review/drafts/{draft}/delete` | | `{"ok": "..."}`. See [Reviews](serve.md#reviews) |
| `POST /api/tasks/{id}/review` | | `{"ok": "..."}`: the review is sent, or held until its undo ends. See [Reviews](serve.md#reviews) |
| `DELETE /api/tasks/{id}/review/{call}` | | `{"ok": "..."}`: the review is undone. See [Reviews](serve.md#reviews) |
| `POST /api/tasks/{id}/review/{call}/retry` | | `{"ok": "..."}`: a copy that did not reach GitHub tries again. See [Reviews](serve.md#reviews) |
| `POST /api/pulls/{owner}/{name}/{number}/review...` | | The same five writes for a pull request no task holds. See [A pull request's review](serve.md#a-pull-requests-review) |
| `POST /api/tasks/{id}/guide`, `POST /api/tasks/{id}/guide/stop`, `POST /api/tasks/{id}/guide/answers` | | The guide's read, or the stop or the graded answer. See [Guide](serve.md#guide) |
| `POST /api/pulls/{owner}/{name}/{number}/guide...` | | The same three writes for a pull request no task holds. See [A pull request's guide](serve.md#a-pull-requests-guide) |
| `POST /api/snooze` | `priory snooze KIND ID (--for D \| --until T \| --clear)` | as above |
| `POST /api/ack` | `priory ack KIND ID [--person NAME]` | as above |
| `DELETE /api/ack/{call}` | | as above, for a [held act](#held-seen-and-hand-over) |
| `POST /api/quiet` | `priory quiet (--for D \| --off)` | `{"ok", "quiet_until"}`. See [Writes](#writes) |
| `POST /api/request` | `priory add TEXT` | `{"key": "<task key>", "id": <task id>, "outcome": "<what it did>"}`. See [Writes](#writes) |
| `POST /api/tasks/{id}/resume` | `priory resume ID` | `{"ok": "<what the CLI prints>"}`. See [Writes](#writes) |
| `POST /api/tasks/{id}/revive` | `priory revive ID [--step STEP]` | as above |
| `POST /api/tasks/{id}/cancel` | `priory cancel ID [--expected N]` | as above |
| `POST /api/tasks/{id}/release` | `priory release ID [--expected N]` | as above |
| `POST /api/inbox/{seq}/read` | `priory inbox read SEQ` | as above |
| `POST /api/memories/{id}/accept` | `priory memories accept [DIR] ID` | `{"ok": "<what the CLI prints>"}`. See [Writes](#writes) |
| `POST /api/runbooks` | `priory runbook new`, and under `/api/runbooks/{key}/` `add`, `edit`, `remove`, `move`, `done`, `gate`, `note` and `close` | `{"ok": "<what the CLI prints>"}`. See [Writes](#writes) |
| `POST /api/memories/{id}/drop` | `priory memories drop [DIR] ID` | as above |
| `POST /api/tasks/{id}/say` | `priory say ID TEXT` | as above |
| `POST /api/tasks/{id}/unsay` | `priory unsay ID PROMPT` | as above |
| `POST /api/tasks/{runner}:{key}/{act}` | `priory ACT [DIR] RUNNER:KEY [--generation N]` | `202` `{"sent", "submission"}`: resume, revive, cancel, release or say on another runner's task. See [Writes](#writes) |
| `POST /api/tasks/{runner}:{key}/give` | `to`, a string: the runner to give the task to, and optionally `call`. It takes no `force`. See [Giving another runner's task](#giving-another-runners-task) |
| `POST /api/tasks/{id}/move` | `priory move ID --expected N [--band BAND] [--top \| --before TASK \| --after TASK]` | as above |
| `POST /api/tasks/{id}/label` | `priory label TASK wrong (--evidence URL [--happened DATE] \| --clear)` | as above |
| `POST /api/subscribe` | `priory subscribe TASK RESOURCE [--expected N]` | `{"ok": "<what the CLI prints>"}`. See [Writes](#writes) |
| `POST /api/unsubscribe` | `priory unsubscribe TASK RESOURCE` | as above |
| `POST /api/todos` | `priory todo add TEXT [--band B] [--due TIME]` | See [Writes](#writes) |
| `POST /api/todos/{id}/done` | `priory todo done ID` | See [Writes](#writes) |
| `POST /api/seen` | `priory seen --at TIME` | See [Writes](#writes) |
| `POST /api/abbots/order` | | `{"ok": ...}`. See [Abbot order](serve.md#abbot-order) |
| `POST /api/autopilot/off` | `priory autopilot off` | `{"ok", "untold"}`. See [Writes](#writes) |
| `POST /api/push/subscribe`, `POST /api/push/unsubscribe` | | See [Notifications](serve-web.md#notifications) |
| `POST /api/batches/{id}/edit` | `priory batch edit ID --expected N ...` | as above |
| `POST /api/reports/pick` | `priory report pick PICK OPTION --expected N [--task TASK]` | `{"ok": "<what the CLI prints>"}`, or `202` `{"sent", "submission"}` on another runner's report |
| `POST /api/reports/comment` | `priory report comment ROW --expected N TEXT`, or `--anchor KIND ...` | as above |
| `POST /api/reports/comments` | `priory report comment --batch FILE` | as above. A refusal of one comment is `422` `{"error", "comment"}`, with that comment's place from 1 |
| `POST /api/reports/reply` | `priory report reply COMMENT TEXT` | as above |
| `POST /api/reports/resolve` | `priory report resolve COMMENT` | as above |
| `POST /api/reports/reopen` | `priory report reopen COMMENT` | as above |
| `POST /api/reports/read` | | `{"ok": ...}`. See [Writes](#writes) |
| `POST /api/runs/{id}/keyboard` | | `{"grant", "ends", "secret"}`, with `[serve] terminal = "type"`. See [Keyboard](#keyboard) |
| `POST /api/runs/{id}/keyboard/return` | | `{"ok": "<what happened>"}`. See [Keyboard](#keyboard) |
| `POST /api/runs/{id}/keys` | | `{"outcome"}`. See [Keyboard](#keyboard) |
| `POST /hooks/github` | | `202` for a signed GitHub delivery, with `[webhooks.github]`. See [below](#post-hooksgithub) |
| `POST /hooks/linear` | | `200` for a signed Linear delivery, with `[webhooks.linear]`. See [below](#post-hookslinear) |
| `POST /hooks/sentry` | | `202` for a signed Sentry delivery, with `[webhooks.sentry]`. See [below](#post-hookssentry) |
| `POST /hooks/cloudwatch` | | `202` for an EventBridge delivery with the API key, with `[webhooks.cloudwatch]`. See [below](#post-hookscloudwatch) |
| `POST /hooks/honeycomb` | | `202` for a Honeycomb delivery with the Shared Secret, with `[webhooks.honeycomb]`. See [below](#post-hookshoneycomb) |
| `POST /hooks/figma` | | `200` for a Figma delivery with the webhook's passcode, with `[webhooks.figma]`. See [below](#post-hooksfigma) |
| `POST /hooks/intercom` | | `202` for a signed Intercom notification, with `[webhooks.intercom]`. `HEAD` gets `200`. See [below](#post-hooksintercom) |

## Writes

Each write sends the daemon the same line as its CLI verb, and the daemon applies it.
[serve.md](../daemon/serve.md#writes) explains why. Each needs the token, `Content-Type:
application/json` and a JSON body of at most 16 KiB with exactly the fields below.

| Endpoint | Body |
| -------- | ---- |
| `POST /api/asks/{id}/answer` | `revision`, an integer, and one of `option` or `text`, a string. Both become the answer: a human step's ask and a `plan` task's approval take one of their options, `OPTION: NOTE` or a written answer, and a score gate's ask takes one of its options or a written answer (see [waits.md](../daemon/waits.md#asks-and-answers)). `run`, a boolean, default `false`: `true` confirms an answer that runs the ask's command, as `priory answer --run` does. Without it, that answer gets `422`. A `text` that answers an option of an irreversible ask outside its `undoable`, as words equal to the option or a step's `OPTION: NOTE`, gets `422` too: the page sends it as `option` on a second press of Send, as a second tap sends the option. `call`, optional, as below. `hold_ms`, optional, an integer from 1 to 10000, with `call`: the daemon holds the answer that long before it applies it, as [Held answers](#held-answers) says |
| `DELETE /api/asks/{id}/answer/{call}` | No body. Withdraws the held answer sent with `call`, before it applies. See [Held answers](#held-answers) |
| `POST /api/asks/{id}/dismiss` | `revision`, an integer, and optionally `call` |
| `POST /api/asks/{id}/handover` | `revision`, an integer, and optionally `person`, a string, `me` by default. A refusal gets `422`, and an ask whose revision moved or that closed `409`. `call` and `hold_ms`, optional, hold it as [Held Seen and hand-over](#held-seen-and-hand-over) says. See [tools.md](../daemon/tools.md#hand-an-ask-to-the-lead) |
| `DELETE /api/asks/{id}/handover/{call}` | No body. Withdraws the held hand-over sent with `call`, before it applies |
| `POST /api/asks/{id}/takeback` | `revision`, an integer, and optionally `person`, `me` by default, and `call`. Takes a routed ask back from its lead. Each lead task of the ask with no live run is dropped, and a running one goes on but its answer is refused. A hand-over held on the ask is refused. The ask keeps its revision, and autopilot leaves it to the person until it is handed over again. An ask with no lead gets `422`, and one whose revision moved `409` |
| `POST /api/handovers` | `asks`, an array of 1 to 50 `{"id", "revision", "call"}`, with `call` optional, and optionally `person` and `hold_ms`, which hold each one. Each ask is handed over as `POST /api/asks/{id}/handover` would hand it, one by one. The reply is `200` with `handed`, each `{"id", "ok"}`, and `refused`, each `{"id", "status", "error"}` with the status that endpoint would give it. No refusal stops another ask. A `504` stops the rest: its ask is in `unknown`, `{"id", "error"}`, since it may still apply. A `503` stops them too, and its ask and the rest are ids in `unsent`, which were not sent |
| `POST /api/asks/{id}/overturn` | `text`, a string: what the ask's task hears. Only an auto answer can be overturned, once, as `priory overturn` says. A refusal gets `422`. A History item's `overturn_refusal` says the same before a press (see [serve.md](serve.md#history)) |
| `POST /api/asks/{id}/comments` | `revision`, an integer; `file`, the path of a part of `plan_file`, or null for the result's summary; `first` and `last`, its 1-based line range; `quote`, the text of those lines joined by newlines, of at most 4 KB; and `body`, a string that is not blank, of at most 4 KB. `call`, optional, as below |
| `POST /api/asks/{id}/comments/{comment}/delete` | `revision`, an integer, and optionally `call` |
| `POST /api/snooze` | `kind` (`ask`, `blocked`, `failed` or `prompt`) and `id`, an integer, or for an ask also its name, such as `review-7`, then one of: `for`, a duration such as `1h`; `until`, an RFC 3339 time; or `"clear": true` |
| `POST /api/ack` | `kind`, a string, and `id`, an integer or a name, as the desk lists the item. Optionally `person`, a string, `me` by default. Optionally `mark`, the item's `mark` as the page showed it: an alarm or a warning that came back since gets `422`, so a page acknowledges only what it shows. `call` and `hold_ms`, optional, hold it as [Held Seen and hand-over](#held-seen-and-hand-over) says. See [desk.md](../daemon/desk.md#acknowledge) |
| `DELETE /api/ack/{call}` | No body. Withdraws the held Seen sent with `call`, before it applies |
| `POST /api/quiet` | One of `for`, a duration such as `2h`; `until`, an RFC 3339 time or `HH:MM`, the next such time in the server's zone; or `"off": true`. The reply's `quiet_until` is when the quiet ends, or null. Another combination gets `400`. See [desk.md](../daemon/desk.md#quiet) |
| `POST /api/request` | `text`, a string, then optionally `workflow`, `band`, `lane` and `repo`, strings, `intervention`, `plan` or `hands-off`, and `auto_answer`, `high` or `medium`. Optionally `relates`, an array of `{"kind", "task"}` with `kind` one of `builds-on`, `fixes`, `takes-up` or `relates`, as `--relates KIND:TASK`, and `labels`, an array of `key=value` strings, as `--label`. What it leaves unset comes from `[request]` and the URLs in `text`, as for [`priory add`](../intake/cli.md#priory-add) |
| `POST /api/tasks/{id}/resume` | `{}` |
| `POST /api/tasks/{id}/revive` | optionally `step`, a string: the step to restart at, as `--step` |
| `POST /api/tasks/{id}/cancel` | optionally `revision`, an integer: the state's revision the client showed, as `--expected`. A newer state gets `409` |
| `POST /api/tasks/{id}/release` | optionally `revision`, an integer, as `--expected`. A newer state gets `409` |
| `POST /api/tasks/{id}/say` | `text`, a string: what the task's agent hears. Optionally `pull_request`, a resource such as `github:owner/repo#7`: the pull request a done task reopens on. An active task ignores it. Optionally `resume`, a boolean: with `true`, a blocked task is also resumed in the same act, and a text still queued for the task, typed and not yet submitted, or in the copy a cut run left is not queued again |
| `POST /api/tasks/{id}/unsay` | `prompt`, an integer: the kept say to take back, as `priory unsay ID PROMPT`. Another runner's task gets `400` (see [desk.md](../daemon/desk.md#say)) |
| `POST /api/tasks/{runner}:{key}/{act}` | `generation`, an integer: the task's `generation` the client showed. Then, as for the same action on a task here, `text` for `say` and optionally `step` for `revive`. It takes no `revision` |
| `POST /api/tasks/{id}/move` | `revision`, an integer: the state's revision the client showed, as `--expected`. Then `band`, one of the factory's bands, a place, or both. The place is one of `"top": true`, `before` or `after`, a task's id, as `--top`, `--before` and `--after`. A body with two places, or with neither a band nor a place, gets `400`, a newer state `409`, and a band the factory lacks or a task that is not active `422` |
| `POST /api/subscribe` | `task`, an integer, and `resource`, a string such as `github:owner/name#7`, `linear:ENG-7` or `slack:C0123:1763500000.000100`, as `priory subscribe TASK RESOURCE`. Optionally `revision`, an integer, as `--expected`: a newer state gets `409`. A resource it cannot name gets `400`, a missing task `404`, and a resource another active task owns `422`, naming that task |
| `POST /api/unsubscribe` | `task`, an integer, and `resource`, a string, as for `POST /api/subscribe`, as `priory unsubscribe TASK RESOURCE`. It takes no `revision`, as the CLI takes no `--expected`. A resource it cannot name gets `400`, a missing task `404`, and a task that does not subscribe to the resource `422` |
| `POST /api/tasks/{id}/label` | `evidence`, an `http://` or `https://` URL, and optionally `happened`, an RFC 3339 instant or a date such as `2026-10-02`, to mark the task wrong; or `"clear": true` alone to withdraw its marks. As `priory label TASK wrong --evidence URL [--happened DATE]` and `--clear` (see [label.md](label.md)). A body with both or neither gets `400`, a missing task `404`, and evidence that is not a URL, a date after now or a clear with no mark `422` |
| `POST /api/batches/{id}/edit` | `revision`, the plan revision the client showed, then one edit: `drop`, an entry id, with optionally `"with_successors": true`; or `move`, an entry id, with one of `"top": true`, `before` or `after`, an entry id; or `moment`, an object of `entry`, `other` and `moment`, which sets the moment of the edge from `entry` to `other`. A body with no edit, two edits, or a field its edit does not take gets `400`, a plan whose revision moved `409`, and an edit the plan refuses `422`. See [batches.md](../daemon/batches.md#editing-a-plan) |
| `POST /api/inbox/{seq}/read` | `{}`: marks the report read, so its row leaves the desk. A sequence number that is not a report gets `422` |
| `POST /api/abbots/{id}/say` | `text`, a string that is not blank: a person's message to the abbot, as `priory abbot say ID TEXT`, and optionally `key`, a random (version 4) UUID the client picks once per message. The server publishes it on the factory's log itself, so it needs no daemon. With `key`, the `heard` entry's id is `key`, so a retry of the same message is the same message: a `key` this machine already holds publishes nothing and answers the same `heard`. Optionally `about` names the report the person reads, as `/api/reports/{task}` takes it: a task number here, or `RUNNER:TASK` for another runner's. The message then carries the report, and its wake reads it first ([abbots.md](abbots.md#messages)). It answers `{"ok": "<what the CLI prints>", "heard": "<id>"}`, where `heard` is the id of the `heard` entry the abbot's journal lists once a runner applies the message. An unknown abbot gets `404`. A blank text, a `key` of another UUID version, an abbot with no message trigger, an `about` that names no report (`no report 9: ...`) and an `about` the abbot may not be asked about (`report 2 is not one of abbot lark's reports: ...`) get `400`, and a log that cannot be reached `500`. See [abbots.md](abbots.md#messages) |
| `POST /api/memories/{id}/accept`, `POST /api/memories/{id}/drop` | `{}`. The server publishes the verdict on the factory's log itself, as the CLI does, so it needs no daemon; every runner's daemon applies it as it reads the log, and the candidate stays on the desk until then. `drop` of an accepted candidate retires it. A candidate this runner never read gets `404`, one not on the log yet or already decided `409`, and a log that cannot be reached `503`. A publish that failed gets `504`: the log may hold the verdict, so read the candidates before you retry. See [memories.md](memories.md#candidates) |
| `POST /api/runbooks` | `title`, then optionally `key`, a slug, `issue`, `repo`, the repository that `#12` means, and `lines`, an array of strings, as [`priory runbook new`](cli.md#asking-for-work). It answers `{"ok": "<key>"}`. With `"preview": true` it publishes nothing and answers `{"steps": [...]}`, the steps `lines` reads, each untitled pull request with its title from the inbox, or `422` with the line it refuses. See [Runbook writes](#runbook-writes) |
| `POST /api/runbooks/{key}/steps` | optionally `kind`, `title`, `pull_request`, `environment` and `command`, and one of `"top": true` or `after`, a step's id, as `priory runbook add`. It answers the new step's `id` beside `ok` |
| `POST /api/runbooks/{key}/steps/{step}/edit` | the fields of `add` to change, without a place, as `priory runbook edit`. A field it leaves out keeps its value, and an `environment` or `command` sent empty clears it |
| `POST /api/runbooks/{key}/steps/{step}/remove` | `{}`, as `priory runbook remove` |
| `POST /api/runbooks/{key}/steps/{step}/move` | one of `"top": true`, `before` or `after`, a step's id, as `priory runbook move`. The message names the one move, so two people who move different steps at once both keep theirs |
| `POST /api/runbooks/{key}/steps/{step}/done` | optionally `version`, or `"undo": true` alone, which unmarks a step marked done, as `priory runbook done` |
| `POST /api/runbooks/{key}/gates` | `step`, `after`, and one of `moment`, `start` or `merge`, or `"remove": true`, as `priory runbook gate` |
| `POST /api/runbooks/{key}/notes` | one of `text` or `remove`, a note's id, as `priory runbook note`. A new note's `id` comes beside `ok` |
| `POST /api/runbooks/{key}/close` | optionally `reason`, as `priory runbook close` |
| `POST /api/reports/pick` | `pick`, the pick's id, `option`, one of its options, `revision`, the report's revision the client showed, and optionally `report`, the report's `task` as a string. Each report verb takes `report`. Name the report with it whenever the client knows it. Ids are unique on one machine only, so without it, a pick or row on reports of more than one machine gets `422` |
| `POST /api/reports/comment` | `row`, the row's id or key, or `anchor`, the part, `text`, a string, and `revision`, the report's revision the client showed. `anchor` is an object of `kind` and the fields that find a part of it, `section`, `row`, `label` or `index`, as [reports.md](../daemon/reports.md#what-names-a-part) lists them, and needs `report`. A body with both `row` and `anchor` gets `400`. A comment verb takes `text` only with `comment` and `reply`, and `revision` only with `comment` |
| `POST /api/reports/comments` | `report`, the report's `task` as a string, `revision`, the report's revision the client showed, `comments`, 1 to 20 objects of `text` and one of `row` or `anchor`, as `POST /api/reports/comment` takes them, and optionally `call`, a UUID that a resend repeats. Each text holds at most 4 KB. It stores all the comments or none, and wakes the report's agent once ([reports.md](../daemon/reports.md#send-several-comments-at-once)). A stale `revision` gets `409`. A refused comment gets `422` with its place from 1 in `comment`, and a refusal of the whole send `422` with none |
| `POST /api/reports/reply` | `comment`, an integer, or `<runner>:<id>` for a comment on another runner's report, and `text`, a string |
| `POST /api/reports/resolve`, `POST /api/reports/reopen` | `comment`, an integer, or `<runner>:<id>` as for `reply` |
| `POST /api/reports/read` | `report`, the report's `task` as a string: its number, or `<runner>:<number>`. It records that `me` opened the report, once: a second read keeps the first time. A report this server does not hold gets `404`. A view-only machine takes it too. See [reports.md](../daemon/reports.md#which-reports-the-person-opened) |
| `POST /api/push/subscribe` | the browser's `PushSubscription.toJSON()`: `endpoint`, a string, `keys`, an object of `p256dh` and `auth`, base64url strings, and optionally `expirationTime`, which is ignored, and `kinds`, an object of booleans. An unknown kind gets `400`. See [Notifications](serve-web.md#notifications) |
| `POST /api/push/unsubscribe` | `endpoint`, a string |
| `POST /api/todos` | `text`, one line, then optionally `band`, one of the factory's bands, and `due`, an RFC 3339 time, as `priory todo add`. The reply's `ok` is the new to-do's id |
| `POST /api/todos/{id}/done` | `{}`, as `priory todo done`. A to-do already done gets `422` |
| `POST /api/seen` | `at`, an RFC 3339 time: the visit to the desk to record for `me`, as `priory seen --at` records it, to the second, at `at` or now, whichever is earlier. With `task`, an integer, the visit to that task instead, as `priory seen --task`. `active`, a boolean, false by default, says a person was behind the look: only an active look moves the line [History](serve.md#history) counts from |
| `POST /api/autopilot/off` | `{}`. Ends [autopilot](../daemon/waits.md#autopilot) here first, then tells the other runners, as `priory autopilot off` does. A view-only machine takes it too. The reply's `ok` is what the CLI prints, and `untold` is null, or why no other runner was told, such as a log it cannot reach |

In `/api/asks/{id}`, `{id}` is the ask's `id` as `/api/asks` lists it: its number, an outside
ask's name, or `<runner>:<ask>` for another runner's ask, and `revision` is the ask's `revision` the
client showed. `call` is a UUID the client makes once per press and repeats on a resend. A resend of
the same write gets the first reply and changes nothing, for 7 days. The same `call` with another
write gets `422`, and a `call` that is no UUID gets `400`. The `200` of an answer or a dismiss also
carries `ask`, the stored ask.

A write to another runner's ask is not applied here. The server checks it against that runner's last
post: an ask the post shows closed or at another revision gets `409` with the ask, and an answer that
runs the ask's command without `run: true` gets `422`, whose error says `Runs on <runner>`. Otherwise
it publishes the write on the log for that runner and replies `202`. The runner applies it when it
reads the log, even after time away, and the ask's `submissions` then show the outcome. See
[runners.md](../daemon/runners.md#every-runners-asks). A comment on that runner's plan, or the
removal of one, is checked the same way. A comment gets `422` when its lines differ from its quote
in the posted plan, when its `body` is blank or its `body` or `quote` is over 4 KB, and when the
posted plan already holds 20 comments on that revision. It shows in the ask's `plan_file` once that
runner posts the ask again, and the ask's `comment_submissions` show a refusal. In `/api/tasks/{id}`, `{id}` is
the task's number.

In `/api/tasks/{runner}:{key}/{act}`, `{act}` is `resume`, `revive`, `cancel`, `release` or `say`,
and `{key}` is the task's key, percent-encoded: `a:github%3Aowner%2Frepo%2342` for `github:owner/repo#42`
on runner `a`. The action is not applied here either. The server checks this runner's copy of the
key's claim: no claim gets `404`, and a claim of another runner, or at another generation than
`generation`, gets `409`. Otherwise it publishes the action on the log for that runner and replies
`202`. The runner applies it only while it holds the key at that generation, and the task's
`submissions` then show the outcome. See
[runners.md](../daemon/runners.md#acting-on-another-runners-task).

```sh
curl -X POST http://127.0.0.1:7340/api/asks/42/answer -H "Authorization: Bearer $PRIORY_TOKEN" \
  -H 'Content-Type: application/json' -d '{"option": "merge", "revision": 3}'
```

| Reply | When |
| ----- | ---- |
| `200` `{"ok": "ask 42 answered"}` | The daemon applied it |
| `202` `{"sent": "desktop", "submission": "<id>"}` | For another runner's ask or task: the write is on the log for that runner, which applies it when it reads it. `submission` names it in the ask's or task's `submissions`. For another runner's report: the pick or comment verb is on the log for that runner, which applies it or refuses it when it reads it. The server waits for neither: an applied write shows as the report's next revision |
| `200` `{"key": "cli:2026-11-20-1", "id": 7, "outcome": "created"}` | For `/api/request`: the daemon published the request and task `id` holds `key`. `id` is `null` when no task took the key. `outcome` is `created` for a new task; `said` when the text joined an active task that hears it now, or that shows it on its open step's ask; `kept` when it joined a task with no run yet, which reads it in its first prompt; `null` while the log has not handed the request back |
| `200` `{"key": "cli:2026-11-20-1", "id": null, "outcome": "published"}` | For `/api/request` on a [view-only daemon](../daemon/runners.md#a-machine-that-only-views): the daemon published the request, and the runner whose filters accept it claims it. `reason`, such as `no runner accepts it until 18:00`, says when no runner accepts it yet |
| `409` `{"error", "ask"}` | The ask's revision is no longer the one sent, or it was answered, dismissed or withdrawn. `ask` is its current state |
| `409` `{"error"}` | Another runner's task is held by a third runner, or is at another generation than the one sent. Or a cancel's or a move's `revision` is no longer the state's. Or a pick's report is at another revision than the one sent, or the pick already holds that choice or an applied one: read the report again |
| `400` `{"error"}` | For `/api/request`: `workflow` names a workflow of the factory that is not [requestable](workflows.md#top-level-keys), so nothing was sent. The daemon answers a name the factory lacks |
| `409` `{"error", "key", "id"}` | For `/api/request`: the same text already went to `key`, so nothing was added. `id` is the active task that holds `key`, or `null` |
| `404`, `422` `{"error"}` | The ask, task or pick is gone, or the daemon refused for another reason, such as a resume of a task that is not blocked, a say to a task with no run yet, or a comment on a stale report revision. `error` is the CLI's sentence |
| `503` `{"error"}` | No daemon listens on the socket, or the log cannot be reached for another runner's ask or task, so nothing was sent. Reads keep working |
| `504` `{"error"}` | The daemon took the line but did not reply within 10 seconds, or the publish of a write for another runner's ask or task failed. It may have applied it: read the state before you retry. The error of the second ends `The log may hold it: read the ask before you retry`, or `the task` |

### Giving another runner's task

`POST /api/tasks/{runner}:{key}/give` does what `priory give KEY TO` does without `--force`, where
`{runner}` is the runner the client showed holding the key. The server publishes the claim on the
log itself, so it needs no daemon, and answers `{"ok": "<what the CLI prints>"}`. The claim's `by`
is `serve`. A give is refused with:

- `400` for a body with `force`. Run `priory give --force` on a runner to give a task whose owner
  may still run it.
- `404` for a runner with no runner file, or a key no runner holds or whose task ended.
- `409` when another runner than `{runner}` holds the key now, or while the owner's lease is live,
  with the CLI's sentence: `runner a's lease lasts until <time>, and a may still run <key>: give it
  then, or pass --force`.
- `422` for a lead or consult task, a runner that holds the key already, a retired runner (one this
  machine saw alive whose runner file is gone), or a runner whose filters refuse the task now, with
  the filter's sentence, such as `runner desktop's filter !project=oss holds it until 18:00`.
- `503` when nothing was sent, and `504` when the log may hold the claim: read the task before you
  retry.

With `call`, a resend of the same give gets the first reply and publishes no second claim, since
the claim's id comes from `call`, the key and `to`. Two people who give one task at once both get
`200`: the first claim on the log wins and every runner refuses the other, so the task's `runner`
shows which one took it. The server judges `to` and its filters by the runner files as the daemon's last reload read them, as it does for every write to another runner. See
[runners.md](../daemon/runners.md#giving-a-task-to-another-runner).

### Held answers

An answer with `hold_ms` waits in the daemon until `due`, then applies as an answer with no hold
does. [waits.md](../daemon/waits.md#held-answers) explains what holds it and what refuses it.

| Request | Reply |
| ------- | ----- |
| The answer, with `hold_ms` and `call` | `200` with `ok`, the answer and `due`, and `ask`, whose `pending` holds it. A resend with the same `call` gets the same reply. An answer the daemon would refuse now gets the refusal it would get with no hold |
| An answer that cannot be held, with `hold_ms`: the list is in [waits.md](../daemon/waits.md#held-answers) | `422`, and nothing is held: send it with no hold. An answer to an ask that is already answered gets `409` |
| An answer with a `call` that already held one, or that a withdraw named first | `409` when the ask closed since, else `422`. Nothing is held |
| `hold_ms` without `call`, or outside 1 to 10000 | `400` |
| `hold_ms` on another runner's ask, `<runner>:<ask>` | `422`: that runner applies its own answers |
| Any other answer or a dismiss while one is held on the ask's current revision | `409` with the ask. `priory answer` and `priory dismiss` get the same refusal |
| `DELETE` before the answer applies | `200` with `ok` and `ask`. A resend gets the same reply |
| `DELETE` after the answer applied or was refused | `409` with the ask |
| `DELETE` before its answer arrived | `200`: the answer is refused when it arrives |
| `DELETE` with a `call` that held an answer to another ask | `404`. A `call` that is not a UUID gets `400` |

### Held Seen and hand-over

A Seen or a hand-over with `hold_ms` waits in the daemon until `due`, then applies as one with no
hold does. A stopped daemon applies it after its restart. While it waits, the desk shows it on the
item: `pending_seen` or `pending_handover` (see [serve.md](serve.md#desk)).

| Request | Reply |
| ------- | ----- |
| The act, with `hold_ms` and `call` | `200` with `ok`, which says what applies and when. A resend with the same `call` gets the same reply. An act the daemon would refuse now gets the refusal it would get with no hold. A Seen of an item someone already saw gets that reply, and nothing is held |
| The same act on the same item while another device holds it | `409`: the reply names who holds it and when it applies |
| `hold_ms` without `call`, or outside 1 to 10000 | `400` |
| An act with a `call` that already held one, or that an undo named first | `422`, and nothing is held. A hand-over of an ask that moved gets `409` |
| `DELETE` before the act applies | `200` with `ok`. A resend gets the same reply |
| `DELETE` after the act applied or was refused | `409` |
| `DELETE` before its act arrived | `200`: the act is refused when it arrives |
| `DELETE` with a `call` that held another act, or the hand-over of another ask | `409`. A `call` that is not a UUID gets `400` |
| An act refused at its deadline, such as a Seen of an item that left the desk | The held act ends as `refused`, and the reason goes to the report as a line |
| A held Seen whose item came back as a new alarm or warning before its deadline | Refused at the deadline: the Seen keeps the `mark` it saw |
| A held hand-over of an ask that a take-back or another hand-over moved first | Refused when that one applies |

A blank `person` in any of these writes gets `400`: leave it out to mean `me`.

Each write here, and the take-back, the overturn and the bulk hand-over, refuses another runner's
ask, `<runner>:<ask>`, with `422`: only that runner routes and overturns its own asks.

### Runbook writes

Each runbook write checks its body against this machine's state with the code that `priory runbook`
runs, then publishes the write on the factory's log itself, so it needs no daemon. Every runner
applies it as it reads the log. `{key}` is a batch id, a standalone runbook's slug, or its whole key,
and `by` is `me`. See [runbooks.md](../daemon/runbooks.md#the-endpoints).

| Reply | When |
| ----- | ---- |
| `200` `{"ok": "<what the CLI prints>", "message"}` | The write is on the log, as the message `message` names. An add and a new note carry its `id` too |
| `400` `{"error"}` | The body is malformed: a field it does not take, or two places for one move |
| `404` `{"error"}` | The runbook, or the step, gate or note it names, is not here |
| `422` `{"error"}` | The fold would refuse it, such as a gate that closes a loop, a write to a closed runbook, or an undo of a step that is not done |
| `503` `{"error"}` | The log cannot be reached, so nothing was sent |
| `504` `{"error", "message"}` | The publish failed, and the log may hold the write as the message `message` names. The error ends `The log may hold it: read the runbook before you retry`, since a retry of an add or a note would add a second one |

A write shows in `/api/runbooks` only once this machine's daemon folds its message, often a second
later. `/api/runbooks?folded=` with its `message` says when: the fold records each message in the
inbox, also one it refused or one that changed nothing, so the revision moves and the
[`/api/events`](serve.md#apievents) wait wakes a waiting read.

`POST /api/runbooks` takes a body of at most 256 KiB, so a list of 500 lines fits. Every other
runbook write takes at most 16 KiB.

## Keyboard

With [`[serve] terminal = "type"`](factory.md#serve), a token holder can take a live run's keyboard
and send its pane text and keys. [serve.md](../daemon/serve.md#a-runs-keyboard) explains the grant
and what typing bypasses. Under `"watch"` and `"off"`, each path below gets `404`. Each is a write:
it needs the token, passes the Origin rule and reaches the daemon on its socket.

| Endpoint | Body | Reply |
| -------- | ---- | ----- |
| `POST /api/runs/{id}/keyboard` | None. A `revision` an older page sends is not checked | `{"grant": N, "ends": TIME, "secret": "<32 hex digits>"}`. The grant lasts 15 minutes, and ends the run's grant before it. The secret is in this reply only |
| `POST /api/runs/{id}/keyboard/return` | `secret` | `{"ok": "run N's keyboard returned"}` |
| `POST /api/runs/{id}/keys` | `secret`, `request`, an id of 1 to 64 bytes the page picks, and exactly one of `text` or `key` | `{"outcome": "sent" \| "failed" \| "uncertain"}`, with `error` when it failed and `"repeated": true` for a request id already sent under this grant |

- `text` is 1 to 1,024 bytes with no control character: a newline, Escape, Tab or any other gets
  `400`. The daemon pastes it into the pane without pressing Enter.
- `key` is one of `Enter`, `Escape`, `Tab`, `BTab`, `Up`, `Down`, `Left`, `Right`, `PageUp`,
  `PageDown`, `C-c`, `C-d`, `y`, `n` and `1` to `9`. Anything else gets `400`.
- A repeated `request` gets the first outcome and sends nothing, even once the grant ended.
  `uncertain` means the daemon stopped between storing the request and its outcome, or tmux did
  not answer within the command timeout: it may have reached the pane, and it is never sent again.
- A grant follows a run carried into the next step on the same pane, so the earlier run's id
  still reaches it.
- A secret of an expired, returned or replaced grant gets `403`, naming why it ended. A run that
  ended gets `404`.

```sh
curl -X POST http://127.0.0.1:7340/api/runs/12/keys -H "Authorization: Bearer $PRIORY_TOKEN" \
  -H 'Content-Type: application/json' -d '{"secret": "'"$SECRET"'", "request": "r1", "key": "Escape"}'
```

## `POST /hooks/github`

Served only with [`[webhooks.github]`](factory.md#webhooksgithub). It takes no token: the
signature is its authentication. [webhooks.md](../intake/webhooks.md) explains what a delivery
publishes.

| Header | Meaning |
| ------ | ------- |
| `X-Hub-Signature-256` | `sha256=` and the hex HMAC-SHA256 of the raw body under the secret. Missing or wrong: `401`, and the body is never parsed |
| `X-GitHub-Event` | The event, such as `issues`. Missing: `400` |
| `X-GitHub-Delivery` | The delivery's GUID, copied into `delivery`. Missing: `400` |
| `Content-Length` | Required, at most 1 MiB. Over it: `413` before the body is read |

The reply is `202` with `{"outcome": "published"}`, or `{"outcome": "dropped"}` for a delivery
Priory does not take or already holds. A body that is not JSON, or lacks a field its event needs,
gets `400`.

## `POST /hooks/linear`

Served only with [`[webhooks.linear]`](factory.md#webhookslinear). It takes no token: the
signature is its authentication. [webhooks.md](../intake/webhooks.md#linear) explains what a
delivery publishes.

| Header | Meaning |
| ------ | ------- |
| `Linear-Signature` | The hex HMAC-SHA256 of the raw body under the signing secret, with no prefix. Missing or wrong: `401`, and the body is never parsed |
| `Linear-Delivery` | The delivery's UUID, copied into `delivery`. Optional |
| `Content-Length` | Required, at most 1 MiB. Over it: `413` before the body is read |

The body's `webhookTimestamp`, in milliseconds, must be within 60 seconds of now, as Linear
documents: else `401`. Linear retries any reply but `200`, so the reply is `200` with
`{"outcome": "published"}`, or `{"outcome": "dropped"}` for a delivery Priory does not take or
already holds. A body that is not JSON, lacks `webhookTimestamp`, or lacks a field its event needs
gets `400`.

## `POST /hooks/sentry`

Served only with [`[webhooks.sentry]`](factory.md#webhookssentry). It takes no token: the
signature is its authentication. [sentry.md](../intake/sentry.md) explains what a delivery
publishes.

| Header | Meaning |
| ------ | ------- |
| `Sentry-Hook-Signature` | The hex HMAC-SHA256 of the raw body under the Client Secret, with no prefix. Missing or wrong: `401`, and the body is never parsed |
| `Sentry-Hook-Resource` | The resource, such as `issue`. Only `issue` publishes |
| `Request-ID` | The request's id, copied into `delivery`. Optional |
| `Content-Length` | Required, at most 1 MiB. Over it: `413` before the body is read |

The reply is `202` with `{"outcome": "published"}`, or `{"outcome": "dropped"}` for a delivery
Priory does not take or already holds. A body that is not JSON, or an issue that lacks a field its
event needs, gets `400`.

## `POST /hooks/cloudwatch`

Served only with [`[webhooks.cloudwatch]`](factory.md#webhookscloudwatch). It takes no token: the
API key header is its authentication. [cloudwatch.md](../intake/cloudwatch.md) explains what a
delivery publishes and how to set up the EventBridge rule, API destination and connection.

| Header | Meaning |
| ------ | ------- |
| `X-Priory-Webhook-Token` | The value of the variable that `secret_env` names, sent by the connection's API key authorization. Missing or wrong: `401`, and the body is never parsed |
| `Content-Length` | Required, at most 1 MiB. Over it: `413` before the body is read |

The body is the EventBridge event, with no input transformer. The reply is `202` with
`{"outcome": "published"}`, or `{"outcome": "dropped"}` for an event Priory does not take or
already holds. A body that is not JSON, or an alarm state change that lacks a field its event
needs, gets `400`.

## `POST /hooks/honeycomb`

Served only with [`[webhooks.honeycomb]`](factory.md#webhookshoneycomb). It takes no token: the
Shared Secret is its authentication. [honeycomb.md](../intake/honeycomb.md) explains the payload
template and what a delivery publishes.

| Header | Meaning |
| ------ | ------- |
| `X-Honeycomb-Webhook-Token` | The recipient's Shared Secret, as plain text. Missing or wrong: `401`, and the body is never parsed |
| `X-Honeycomb-Webhook-Delivery-ID` | The delivery's id, the same across retries, copied into `delivery`. Optional |
| `Content-Length` | Required, at most 1 MiB. Over it: `413` before the body is read |

The reply is `202` with `{"outcome": "published"}`, or `{"outcome": "dropped"}` for an `OK` or
test alert, one no trigger matches, or one Priory already holds. A body that is not JSON, or a
payload that lacks a field of the template, gets `400`. When the event log cannot take the
message, the reply is `503` with `Retry-After`, so Honeycomb retries.

## `POST /hooks/figma`

Served only with [`[webhooks.figma]`](factory.md#webhooksfigma). It takes no token: the passcode in
the body is its authentication. [figma.md](../intake/figma.md) explains what the passcode proves and
what a delivery publishes.

| Part | Meaning |
| ---- | ------- |
| `passcode` in the JSON body | The passcode the webhook was created with. The body is parsed to read it, and no other field is mapped first. Not JSON, missing or wrong: `400`, as Figma's docs ask |
| `Content-Length` | Required, at most 1 MiB. Over it: `413` before the body is read |

The reply is `200`, which Figma needs to count a delivery as received, with
`{"outcome": "published"}`, or `{"outcome": "dropped"}` for a `PING`, another event type, a comment
no trigger matches, or one Priory already holds. A comment that lacks its file key, comment id or
time gets `400`.

## `POST /hooks/intercom`

Served only with [`[webhooks.intercom]`](factory.md#webhooksintercom). It takes no token: the
signature is its authentication. [intercom.md](../intake/intercom.md) explains what a notification
publishes. `HEAD /hooks/intercom` gets `200` with no body, which Intercom asks before it saves the
URL.

| Header | Meaning |
| ------ | ------- |
| `X-Hub-Signature` | `sha1=` and the hex HMAC-SHA1 of the raw body under the app's client secret. Missing, wrong or without the prefix: `401`, and the body is never parsed |
| `Content-Length` | Required, at most 1 MiB. Over it: `413` before the body is read |

The reply is `202` with `{"outcome": "published"}`, or `{"outcome": "dropped"}` for a notification
of another workspace or topic, or one Priory already holds. A body that is not JSON, or a
conversation that lacks its `id` or `created_at`, gets `400`.
