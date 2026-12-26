# `serve` endpoints

The HTTP server's endpoints and the JSON they return. [serve.md](../daemon/serve.md) explains where
the server runs, its token and its limits.

Every endpoint takes `GET`, except the [writes](#writes), `POST /hooks/github`, `POST /hooks/linear`, `POST /hooks/sentry`, `POST /hooks/honeycomb`, `POST /hooks/intercom`, `POST /hooks/cloudwatch` and `POST /hooks/figma`, which take
`POST`. Each one under `/api` needs `Authorization: Bearer <token>`; the web view's files do not.
Each listing returns the same JSON as
the CLI command with `--json`, with the state's `revision`, an integer, read in the same
transaction. A listing that is an object has a `revision` field. A listing that is a list comes as
`{"revision": N, "<name>": [...]}`, where `<name>` is `inbox` or `tasks`. `/api/runbooks` comes as
`{"revision": N, "runbooks": [...]}`. A report carries a
`revision` of its own, so `/api/reports/latest` and `/api/reports/{task}` come as
`{"revision": N, "report": {...}}`. `/api/runs` comes as
`{"revision": N, "runs": [...], "older": N}`.
`/api/costs`, `/api/attention`, `/api/grades` and the [journal](#journals) endpoints are reports rather than listings: they have no `revision`.

`/api/asks`, `/api/tasks` and `/api/runs` leave out the rows that closed over a week ago, and add
`older`, the number they left out: see [Asks](#asks), [Tasks](#tasks) and [Runs](#runs). `?all=1` returns every row, as the CLI
does, with every count in `older` at 0. Their rows match the CLI's JSON only with `?all=1`.

| Endpoint | CLI | Returns |
| -------- | --- | ------- |
| `/api/desk` | `priory desk --json` | an object: [Desk](#desk) |
| `/api/inbox` | `priory inbox --json` | `inbox`: an array of [inbox messages](#inbox) |
| `/api/inbox?unrouted=1` | `priory inbox --unrouted --json`, over the last 24 hours | `unrouted`: the [unrouted groups](#unrouted), and `outsider`: the comments from outside the repository, of the 24 hours the desk counts them over. The command lists every one |
| `/api/asks?band=BAND&risk=RISK&all=1` | `priory asks --json --band BAND --risk RISK` | an object: `asks`, an array of [asks](#asks), `bands` and `older` |
| `/api/tasks?all=1` | `priory tasks --json` | `tasks`: an array of [tasks](#tasks), and `older` |
| `/api/tasks?pr=RESOURCE` | | `tasks`: the active tasks that hold a pull request, else the done tasks `say` reopens on it. See [Tasks that hold a pull request](#tasks-that-hold-a-pull-request) |
| `/api/tasks/{id}` | `priory task ID --json` | one [task in detail](#task-in-detail) |
| `/api/tasks/{runner}:{key}` | | another runner's task, as [its page reads it](#another-runners-task-in-detail). `404` when no post or claim names it |
| `/api/runs?all=1` | `priory runs --json` | `runs`: an array of [runs](#runs), newest first, and `older` |
| `/api/runs?live=1` | | `runs`: the live [runs](#runs) only, newest first, with no `older`. It reads no trace, so each run's `outcome`, `model`, `tokens` and `usage` are null. Each run also has `signaled`, `usual_ms` and `tail`, see [Live runs](#live-runs) |
| `/api/queue` | `priory queue --json` | an object: [Queue](#queue) |
| `/api/batches` | `priory batch show --json` | `batches`: every batch, newest first, without its entries and closes. See [batches.md](../daemon/batches.md#priory-batch-show) |
| `/api/batches/{id}` | `priory batch show ID --json` | one batch with its entries, closes and splits. `ID` is the batch's id or its key |
| `/api/runbooks` | | `runbooks`: the [runbook](#runbooks) of each going batch and each open standalone runbook, in the order they started |
| `/api/runbooks?folded=ID,ID` | | the same, and `folded`: for each of at most 64 message ids that this machine has folded, `noted` or `refused`. An id it has not folded is left out. See [Runbook writes](#runbook-writes) |
| `/api/views` | `priory views --json` | an object: [Views](#views) |
| `/api/request` | | what the web view's Add prefills: `workflow` and `band`, the [`[request]`](factory.md#request) defaults, each `null` when unset; `workflows`, the names of its [requestable](workflows.md#top-level-keys) workflows, sorted; `opted_out`, the names of its other workflows, sorted; and `bands`, its bands in order |
| `/api/links` | `priory links --json` | an object: [Links](#links) |
| `/api/flows` | `priory flows --json` | an object: [Flows](#flows) |
| `/api/reports` | `priory report list --json` | `reports`: each task's report on any runner as `task`, `date`, `greeting`, `put`, `runner` and `key`, newest first. A report of this machine has its task's number as `task` and null `runner` and `key`; another runner's has `<runner>:<number>`. See [runners.md](../daemon/runners.md#every-runners-reports) |
| `/api/reports/latest` | `priory report show --json` | the [report](#report) written last on any runner, this machine's on a tie. With no report yet it answers `200` with `report` set to `null` and the state's `revision`, where `priory report show` fails; the web view draws an empty Reports panel |
| `/api/reports/{task}` | `priory report show TASK --json` | the task's [report](#report). `task` is a number of this machine, or `<runner>:<number>` for another runner's report |
| `/api/usage` | | `accounts`: the daemon's Claude account with its plan windows against the factory's usage caps. See [Usage](#usage) |
| `/api/costs?since=WINDOW&by=SPLIT` | `priory costs --json --since WINDOW --by SPLIT` | an object: [Costs](#costs) |
| `/api/grades?since=WINDOW` | `priory grades --json --since WINDOW` | an object: [Grades](#grades) |
| `/api/attention?since=WINDOW&by=SPLIT` | `priory report attention --json --since WINDOW --by SPLIT` | an object: [Attention](#attention) |
| `/api/history?since=TIME&before=CURSOR&limit=N` | | a page of what was done for `me`, newest first. See [History](#history) |
| `/api/search?q=TEXT&limit=N` | | what `TEXT` names: tasks first, then abbots, runbooks and workflows. See [Search](#search) |
| `/api/journals` | | `journals`: each trigger whose journal holds an entry or a document. See [Journals](#journals) |
| `/api/journals/{trigger}?before=SEQ&kind=KIND` | `priory journal read --trigger NAME --json` | a page of the trigger's entries, newest first. See [Journals](#journals) |
| `/api/journals/{trigger}/documents` | `priory journal get --trigger NAME --json` | the trigger's documents, without their bodies. See [Journals](#journals) |
| `/api/journals/{trigger}/documents/{name}` | `priory journal get NAME --trigger NAME --json` | one document with its body. See [Journals](#journals) |
| `/api/abbots` | | `abbots`: every abbot's panel, by id, as `/api/abbots/{id}` gives each one. See [Abbots](#abbots) |
| `/api/abbots/order` | | `order`: the abbot ids `me` saved, in their order. See [Abbot order](#abbot-order) |
| `/api/abbots/{id}` | `priory abbots --json` | one abbot with what needs you, what it closed and its automations. See [Abbots](#abbots) |
| `/api/abbots/{id}/avatar` | | the abbot's avatar, a PNG or an SVG. See [Abbots](#abbots) |
| `/api/evidence/{id}` | | the evidence item's file. See [Evidence](#evidence) |
| `/api/tasks/{id}/review` | | the person's drafts on the task's pull request, the held review and the reviews sent. See [Reviews](#reviews) |
| `/api/runs/{id}/screen?have=HASH&history=N` | `priory screen [DIR] --run ID --history N --json` | the run's screen in colour, after up to 2,000 rows of scrollback, with secrets hidden. See [Run screen](#run-screen) |
| `/api/events?since=REV` | `priory wait --since REV` | `{"revision": N}` once it differs from `REV`. See [below](#apievents) |
| `/api/push/key` | | `{"key": "<base64url>"}`, the daemon's VAPID public key. See [Notifications](#notifications) |
| `POST /api/asks/{id}/answer` | `priory answer ID TEXT --revision N` | `{"ok": "<what the CLI prints>"}`. See [Writes](#writes) |
| `DELETE /api/asks/{id}/answer/{call}` | | as above, for a [held answer](#held-answers) |
| `POST /api/asks/{id}/dismiss` | `priory dismiss --expected N ID` | as above |
| `POST /api/asks/{id}/handover` | `priory handover --revision N ID [--person NAME]` | as above |
| `POST /api/asks/{id}/comments` | | as above. See [Comments on a plan](../daemon/asks.md#comments-on-a-plan) |
| `POST /api/asks/{id}/comments/{comment}/delete` | | as above |
| `POST /api/tasks/{id}/review/drafts` | | `{"ok": "draft N kept on owner/repo#7"}`. See [Reviews](#reviews) |
| `POST /api/tasks/{id}/review/drafts/{draft}/delete` | | `{"ok": "..."}`. See [Reviews](#reviews) |
| `POST /api/tasks/{id}/review` | | `{"ok": "..."}`: the review is sent, or held until its undo ends. See [Reviews](#reviews) |
| `DELETE /api/tasks/{id}/review/{call}` | | `{"ok": "..."}`: the review is undone. See [Reviews](#reviews) |
| `POST /api/tasks/{id}/review/{call}/retry` | | `{"ok": "..."}`: a copy that did not reach GitHub tries again. See [Reviews](#reviews) |
| `POST /api/snooze` | `priory snooze KIND ID (--for D \| --until T \| --clear)` | as above |
| `POST /api/ack` | `priory ack KIND ID [--person NAME]` | as above |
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
| `POST /api/abbots/order` | | `{"ok": ...}`. See [Abbot order](#abbot-order) |
| `POST /api/autopilot/off` | `priory autopilot off` | `{"ok", "untold"}`. See [Writes](#writes) |
| `POST /api/push/subscribe`, `POST /api/push/unsubscribe` | | See [Notifications](#notifications) |
| `POST /api/batches/{id}/edit` | `priory batch edit ID --expected N ...` | as above |
| `POST /api/reports/pick` | `priory report pick PICK OPTION --expected N [--task TASK]` | `{"ok": "<what the CLI prints>"}`, or `202` `{"sent", "submission"}` on another runner's report |
| `POST /api/reports/comment` | `priory report comment ROW --expected N TEXT` | as above |
| `POST /api/reports/reply` | `priory report reply COMMENT TEXT` | as above |
| `POST /api/reports/resolve` | `priory report resolve COMMENT` | as above |
| `POST /api/reports/reopen` | `priory report reopen COMMENT` | as above |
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
| any other path | | the web view, with `web = true`: see [Web view files](#web-view-files) |

Times are RFC 3339 strings in UTC. A field with no value is `null`. Agent text, such as a question
or a reason, is untrusted: render it as text.

## Status codes

| Code | When |
| ---- | ---- |
| `200` | The endpoint answered |
| `202` | A signed webhook delivery was taken: published, or dropped on purpose |
| `400` | The request does not parse, or its target does not start with `/`; `/api/events` lacks `since` or has a parameter out of range; `/api/desk` has a parameter other than `person`, or a broken escape; `/api/asks` has a parameter other than `band`, `risk` and `all=1`, a band the factory does not have, or a risk other than the eight [below](#asks); `/api/tasks` has a parameter other than `all=1`, or a `pr` that is not a pull request such as `github:owner/repo#7`; `/api/runs` has a parameter other than `all=1`; `/api/runbooks` has a parameter other than `folded`, or more than 64 ids or one that is not a message id; a run screen's `history` is not a whole number; `/api/costs` has a parameter other than `since` and `by`, a broken escape, a `since` that cannot form a window (see [trace.md](../daemon/trace.md#costs)), or a `by` other than the six [below](#costs); `/api/grades` has a parameter other than `since`, a broken escape, or a `since` that does not parse; `/api/attention` has the same faults, with a `by` other than the three [below](#attention); `/api/journals/{trigger}` has a parameter other than `before` and `kind`, a `before` that is not a whole number, or a broken escape; a journal's documents path has any parameter; `/api/search` lacks `q` or has a parameter out of range, as [Search](#search) lists; a write's body is not the shape [below](#writes); a keys body whose text or key the [Keyboard](#keyboard) section refuses; for a webhook, it sends two `Content-Length`, or its payload lacks a field its event needs |
| `401` | The token is missing or wrong on a path under `/api`; for a webhook, the signature is |
| `403` | A `POST` or `DELETE` carries an `Origin` whose host and port differ from its `Host`, such as a page on another site, and that is not one of [`[serve] extension_origins`](factory.md#serve). Or a keys or keyboard return request whose secret matches no open grant of the run |
| `404` | No such path, task, report, ask, batch, memory candidate, evidence item, abbot, avatar or web view file; a run screen whose run ended or does not exist; any run screen with `[serve] terminal = "off"`; any [keyboard](#keyboard) path, for any method, unless `[serve] terminal = "type"` |
| `405` | `POST` on a path that reads, `GET` on a write, or the wrong one of `POST` and `DELETE` on a write. The `Allow` header names the method |
| `408` | The request sent no byte within 1 second, or took over 5 seconds in all |
| `409` | A write names an ask whose revision moved or that closed, or that holds another person's [held answer](#held-answers). The body adds the ask as `/api/asks` lists it. Or a withdraw comes after its held answer applied or was refused. Or `/api/request` repeats a text already sent for the same linked issue. Or a cancel's, release's, move's or subscribe's `revision` is no longer the state's. Or a pick's report moved past its `revision`, or the pick already holds that choice or an applied one. Or a batch edit's `revision` is no longer the plan's revision. Or a memory candidate is not on the log yet, or a person already decided it |
| `411` | A `POST` has no `Content-Length`, or uses `Transfer-Encoding` |
| `413` | A `GET` has a body; a write's body is over 16 KiB, or 256 KiB for `POST /api/runbooks`; a webhook's is over 1 MiB |
| `415` | A write's `Content-Type` is not `application/json` |
| `422` | The daemon refused a write for another reason, such as an option a step does not take, or a request's unknown workflow or bad `repo`, or a push subscription it does not take. A request the bus could not take gets `422` too, with the bus's error |
| `431` | The request head is over 8 KiB or 32 headers |
| `500` | The state could not be read, a delivery could not be published, or Priory failed while answering. The server keeps serving |
| `503` | 128 requests already wait on `/api/events` and this one would wait too; or every worker of the request's kind stayed busy for 10 seconds, or 64 requests already wait for one; or a write found no daemon on its socket, as under `priory serve` alone; or `/api/push/key` before a daemon made the key pair; or 2 run screens are already being read; or a search ran past 200 ms; or a memory verdict could not be published because the log cannot be reached; or a live run's screen whose pane this server cannot find or read within 2 seconds, or that holds a secret redaction cannot hide. It comes with `Retry-After: 1` |
| `504` | A write reached the daemon, which did not reply within 10 seconds. It may have applied it. Or a write for another runner's ask or task failed as it was published, and the log may hold it |

An error's body is `{"error": "<why>"}`.

## `/api/events`

Waits for the state to change. [serve.md](../daemon/serve.md#waiting-for-a-change) explains the
revision.

| Parameter | Meaning |
| --------- | ------- |
| `since` | Required. The revision the client last read |
| `timeout` | Seconds to hold the request without a change, from 0 to 25. 25 by default |

The reply is `200` with `{"revision": N}`: at once when `N` differs from `since`, else after the
first change, or after `timeout` with `N` equal to `since`. `priory wait --since REV [--timeout D]`
prints `N` the same way, and waits 25 seconds by default. `D` is a duration such as `90s` or `2m`.

## Run screen

`/api/runs/{id}/screen` returns what the run's agent pane shows now, read with tmux's
`capture-pane -e`. [serve.md](../daemon/serve.md#a-runs-screen) explains what it hides and why. The
reply carries `Cache-Control: no-store`.

| Parameter | Meaning |
| --------- | ------- |
| `have` | The `hash` the client holds. When it equals the current one, the reply is `{"hash": "<HASH>", "same": true, "scrollback": N}` |
| `history` | Rows of scrollback to send above the screen, 0 by default. The server sends at most 2,000, however many are asked. A value that is not a whole number gets `400` |

| Field | Meaning |
| ----- | ------- |
| `run`, `task` | The run and its task |
| `width`, `height` | The pane's size, in columns and rows |
| `cursor` | `{"x", "y"}`, on the screen from the top left at 0, or `null` when the cursor is hidden |
| `lines` | `earlier` rows of scrollback, then the screen's `height` rows, blank rows kept and trailing spaces trimmed, with each secret replaced by `[redacted]`. Each row keeps tmux's SGR colour codes (`ESC [ … m`); the style carries from one row to the next. tmux's hyperlink codes are dropped |
| `earlier` | How many rows of scrollback `lines` starts with: `history`, or fewer when tmux keeps fewer |
| `cut` | How many top rows the server left out to keep `lines` under 256 KiB of JSON, 0 on a usual screen |
| `redacted` | How many secrets the server replaced |
| `hash` | 16 hex digits, a hash of the fields above after redaction. A hidden value never changes it |
| `scrollback` | How many rows of scrollback tmux keeps for the pane. The hash leaves it out |
| `keyboard` | `true` under `[serve] terminal = "type"`, when a token holder may take the run's [keyboard](#keyboard); absent otherwise. The hash leaves it out |

`priory screen [DIR] (TASK | --run RUN) [--history N] [--json]` prints the same screen as rows of
text or, with `--json`, as this object. `--history N` takes `N` rows of scrollback, as `history`
does, with the same cap of 2,000; without it there is none. Its rows keep their colours on a
terminal and drop them when the output goes to a file or a pipe. It hides the secret shapes and,
from its own environment, the values of the secret variables of the factory in `DIR`, as `serve`
does. Without `DIR` it hides only the default ones, such as `PRIORY_TOKEN`. A factory that fails
to load prints its problems and exits 1. Like the endpoint, it gives tmux 2 seconds.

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

## Writes

Each write sends the daemon the same line as its CLI verb, and the daemon applies it.
[serve.md](../daemon/serve.md#writes) explains why. Each needs the token, `Content-Type:
application/json` and a JSON body of at most 16 KiB with exactly the fields below.

| Endpoint | Body |
| -------- | ---- |
| `POST /api/asks/{id}/answer` | `revision`, an integer, and one of `option` or `text`, a string. Both become the answer: a human step's ask and a `plan` task's approval take one of their options, `OPTION: NOTE` or a written answer, and a score gate's ask takes one of its options or a written answer (see [waits.md](../daemon/waits.md#asks-and-answers)). `run`, a boolean, default `false`: `true` confirms an answer that runs the ask's command, as `priory answer --run` does. Without it, that answer gets `422`. `call`, optional, as below. `hold_ms`, optional, an integer from 1 to 10000, with `call`: the daemon holds the answer that long before it applies it, as [Held answers](#held-answers) says |
| `DELETE /api/asks/{id}/answer/{call}` | No body. Withdraws the held answer sent with `call`, before it applies. See [Held answers](#held-answers) |
| `POST /api/asks/{id}/dismiss` | `revision`, an integer, and optionally `call` |
| `POST /api/asks/{id}/handover` | `revision`, an integer, and optionally `person`, a string, `me` by default. A refusal gets `422`, and an ask whose revision moved or that closed `409`. See [tools.md](../daemon/tools.md#hand-an-ask-to-the-lead) |
| `POST /api/asks/{id}/comments` | `revision`, an integer; `file`, the path of a part of `plan_file`, or null for the result's summary; `first` and `last`, its 1-based line range; `quote`, the text of those lines joined by newlines, of at most 4 KB; and `body`, a string that is not blank, of at most 4 KB. `call`, optional, as below |
| `POST /api/asks/{id}/comments/{comment}/delete` | `revision`, an integer, and optionally `call` |
| `POST /api/snooze` | `kind` (`ask`, `blocked`, `failed` or `prompt`) and `id`, an integer, or for an ask also its name, such as `review-7`, then one of: `for`, a duration such as `1h`; `until`, an RFC 3339 time; or `"clear": true` |
| `POST /api/ack` | `kind`, a string, and `id`, an integer or a name, as the desk lists the item. Optionally `person`, a string, `me` by default. See [desk.md](../daemon/desk.md#acknowledge) |
| `POST /api/request` | `text`, a string, then optionally `workflow`, `band`, `lane` and `repo`, strings, `intervention`, `plan` or `hands-off`, and `auto_answer`, `high` or `medium`. Optionally `relates`, an array of `{"kind", "task"}` with `kind` one of `builds-on`, `fixes`, `takes-up` or `relates`, as `--relates KIND:TASK`, and `labels`, an array of `key=value` strings, as `--label`. What it leaves unset comes from `[request]` and the URLs in `text`, as for [`priory add`](../intake/cli.md#priory-add) |
| `POST /api/tasks/{id}/resume` | `{}` |
| `POST /api/tasks/{id}/revive` | optionally `step`, a string: the step to restart at, as `--step` |
| `POST /api/tasks/{id}/cancel` | optionally `revision`, an integer: the state's revision the client showed, as `--expected`. A newer state gets `409` |
| `POST /api/tasks/{id}/release` | optionally `revision`, an integer, as `--expected`. A newer state gets `409` |
| `POST /api/tasks/{id}/say` | `text`, a string: what the task's agent hears. Optionally `pull_request`, a resource such as `github:owner/repo#7`: the pull request a done task reopens on. An active task ignores it |
| `POST /api/tasks/{id}/unsay` | `prompt`, an integer: the kept say to take back, as `priory unsay ID PROMPT`. Another runner's task gets `400` (see [desk.md](../daemon/desk.md#say)) |
| `POST /api/tasks/{runner}:{key}/{act}` | `generation`, an integer: the task's `generation` the client showed. Then, as for the same action on a task here, `text` for `say` and optionally `step` for `revive`. It takes no `revision` |
| `POST /api/tasks/{id}/move` | `revision`, an integer: the state's revision the client showed, as `--expected`. Then `band`, one of the factory's bands, a place, or both. The place is one of `"top": true`, `before` or `after`, a task's id, as `--top`, `--before` and `--after`. A body with two places, or with neither a band nor a place, gets `400`, a newer state `409`, and a band the factory lacks or a task that is not active `422` |
| `POST /api/subscribe` | `task`, an integer, and `resource`, a string such as `github:owner/name#7`, `linear:ENG-7` or `slack:C0123:1763500000.000100`, as `priory subscribe TASK RESOURCE`. Optionally `revision`, an integer, as `--expected`: a newer state gets `409`. A resource it cannot name gets `400`, a missing task `404`, and a resource another active task owns `422`, naming that task |
| `POST /api/unsubscribe` | `task`, an integer, and `resource`, a string, as for `POST /api/subscribe`, as `priory unsubscribe TASK RESOURCE`. It takes no `revision`, as the CLI takes no `--expected`. A resource it cannot name gets `400`, a missing task `404`, and a task that does not subscribe to the resource `422` |
| `POST /api/tasks/{id}/label` | `evidence`, an `http://` or `https://` URL, and optionally `happened`, an RFC 3339 instant or a date such as `2026-10-02`, to mark the task wrong; or `"clear": true` alone to withdraw its marks. As `priory label TASK wrong --evidence URL [--happened DATE]` and `--clear` (see [label.md](label.md)). A body with both or neither gets `400`, a missing task `404`, and evidence that is not a URL, a date after now or a clear with no mark `422` |
| `POST /api/batches/{id}/edit` | `revision`, the plan revision the client showed, then one edit: `drop`, an entry id, with optionally `"with_successors": true`; or `move`, an entry id, with one of `"top": true`, `before` or `after`, an entry id; or `moment`, an object of `entry`, `other` and `moment`, which sets the moment of the edge from `entry` to `other`. A body with no edit, two edits, or a field its edit does not take gets `400`, a plan whose revision moved `409`, and an edit the plan refuses `422`. See [batches.md](../daemon/batches.md#editing-a-plan) |
| `POST /api/inbox/{seq}/read` | `{}`: marks the report read, so its row leaves the desk. A sequence number that is not a report gets `422` |
| `POST /api/abbots/{id}/say` | `text`, a string that is not blank: a person's message to the abbot, as `priory abbot say ID TEXT`, and optionally `key`, a random (version 4) UUID the client picks once per message. The server publishes it on the factory's log itself, so it needs no daemon. With `key`, the `heard` entry's id is `key`, so a retry of the same message is the same message: a `key` this machine already holds publishes nothing and answers the same `heard`. It answers `{"ok": "<what the CLI prints>", "heard": "<id>"}`, where `heard` is the id of the `heard` entry the abbot's journal lists once a runner applies the message. An unknown abbot gets `404`, a blank text, a `key` of another UUID version or an abbot with no message trigger `400`, and a log that cannot be reached `500`. See [abbots.md](abbots.md#messages) |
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
| `POST /api/reports/comment` | `row`, the row's id, `text`, a string, and `revision`, the report's revision the client showed. A comment verb takes `text` only with `comment` and `reply`, and `revision` only with `comment` |
| `POST /api/reports/reply` | `comment`, an integer, or `<runner>:<id>` for a comment on another runner's report, and `text`, a string |
| `POST /api/reports/resolve`, `POST /api/reports/reopen` | `comment`, an integer, or `<runner>:<id>` as for `reply` |
| `POST /api/push/subscribe` | the browser's `PushSubscription.toJSON()`: `endpoint`, a string, `keys`, an object of `p256dh` and `auth`, base64url strings, and optionally `expirationTime`, which is ignored, and `kinds`, an object of booleans. An unknown kind gets `400`. See [Notifications](#notifications) |
| `POST /api/push/unsubscribe` | `endpoint`, a string |
| `POST /api/todos` | `text`, one line, then optionally `band`, one of the factory's bands, and `due`, an RFC 3339 time, as `priory todo add`. The reply's `ok` is the new to-do's id |
| `POST /api/todos/{id}/done` | `{}`, as `priory todo done`. A to-do already done gets `422` |
| `POST /api/seen` | `at`, an RFC 3339 time: the visit to the desk to record for `me`, as `priory seen --at` records it, to the second, at `at` or now, whichever is earlier. With `task`, an integer, the visit to that task instead, as `priory seen --task`. `active`, a boolean, false by default, says a person was behind the look: only an active look moves the line [History](#history) counts from |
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

### Runbook writes

Each runbook write checks its body against this machine's state with the code that `priory runbook`
runs, then publishes the write on the factory's log itself, so it needs no daemon. Every runner
applies it as it reads the log. `{key}` is a batch id, a standalone runbook's slug, or its whole key,
and `by` is `me`. See [standalone-runbooks.md](../design/standalone-runbooks.md#the-endpoints).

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
[`/api/events`](#apievents) wait wakes a waiting read.

`POST /api/runbooks` takes a body of at most 256 KiB, so a list of 500 lines fits. Every other
runbook write takes at most 16 KiB.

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

## Desk

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `paused` | string or null | `paused since <time>: <reason>` while admissions are paused, or `paused since <time> until <end>: <reason>` for a pause with an end |
| `paused_until` | string or null | The pause's end, an RFC 3339 UTC time, while a pause with an end holds |
| `quiet_until` | string or null | The end of [`priory quiet`](../daemon/desk.md#quiet), an RFC 3339 UTC time, while it holds |
| `log` | object or null | While this runner cannot reach its log: `line`, the log's part of `intake`; `since`, when the cut began; and `folded`, the `queue` items of the tasks whose reason is `waits for its claim to reach the log`, which then leave `items`. Null while the log answers. See [desk.md](../daemon/desk.md#the-logs-fold) |
| `pause` | object or null | While a pause holds: `line`, the same text as `paused`; `until`, the same time as `paused_until`; and `folded`, the `queue` items of the tasks whose reason is `waits: priory is paused`, which then leave `items`. Null while no pause holds. See [desk.md](../daemon/desk.md#pause) |
| `autopilot` | object or null | While [autopilot](../daemon/waits.md#autopilot) is on: `window`, `since`, `until`, `level`, `lanes`, and how many asks it `answered` and `left` here |
| `caps` | array of strings | One line per spend cap reached whose new runs wait, such as `spend cap reached: lane core/intake spent $12.40 of its day cap of $10.00; its new runs wait for the next day` (see [spend.md](../daemon/spend.md)), then one line per lane or trigger whose `max_running` holds a task, such as `lane core/intake at max_running: 2 of 2 running; 3 tasks wait` (see [runs.md](../daemon/runs.md#at-most-so-many-running)) |
| `spend_caps` | array of objects | One per day or week spend cap reached: `cap`, its id, such as `lane:core/intake.day`; `line`, the same text as its line in `caps`; and `folded`, the `queue` items of the tasks that wait on it, which then leave `items`. See [spend.md](../daemon/spend.md#new-runs-wait) |
| `reviews` | array of strings | One line per lane or batch whose review limit holds a queued task, such as `review limit reached: lane core/intake has 5 pull requests waiting for a person, at the limit of 5; its new runs wait` (see [runs.md](../daemon/runs.md#review-limit)), then one per batch whose rollout window holds one, such as `rollout window reached: batch 4 opened 3 pull requests in the last day, at the window of 3; its new runs wait` (see [runs.md](../daemon/runs.md#rollout-window)) |
| `keep_busy` | object or null | The picker's last pass, from the last 5 minutes: `items` and `pools`, the items that wait in the pools that are on and how many pools hold them; `idle`, why the picker requested nothing, or null; `skipped_pools`, each pool off or down as `name`, `reason` and `folded`, where a down pool's source has failed its polls for longer than `[intake] alarm_after` and `folded` holds that pool's `waiting` entry; `waiting`, one entry per pool in the walk that holds items, as `pool` and `items`; `green`, who `[zones.green]` trusts, `person` or `any`, or null without `[zones.green]`; and `lines`, what `priory desk` prints, such as `keep busy: 14 items wait in 2 pools; idle: priory is paused`. Null without `keep-busy.toml`, or while no line applies and green does not trust `any`. See [runs.md](../daemon/runs.md#keep-busy) |
| `banner` | string or null | `stalled since <time>: short of <resource> by <missing>; task <task> waits for room` while the queue is stalled, else null. The `stall` item in `items` stands for the stall: `priory desk` and the web Desk show that row and not this line |
| `reclaim` | string or null | `reclaimed <n> GB of build output from <n> folders in the last 24 hours, last at <time>` when the sweep deleted build output in the 24 hours before now (`PRIORY_NOW` when set), else null. See [sweep.md](../daemon/sweep.md#reclaiming-build-output) |
| `intake` | string or null | The intake banner: `the intake has not polled since <time>: ...` when no source polled in the last 5 minutes, else `the intake on <host> fails to poll <source> since <time>: <error>` for each source that reported, or `the intake on <host> retries <source> since <time>: <error>` for one that has failed for less than `[intake] alarm_after`, joined by `; `. It also carries, joined by `; `, the log's, the kit's and the memories repository's fetch failures, clones that fail to fetch, the agents slice's limits, what a stop of the daemon's unit would kill, a removal that moved files, and the last long tick. Null while none applies. See [desk.md](../daemon/desk.md#intake-banner) |
| `counts.asleep` | integer | Tasks asleep on a wait |
| `counts.snoozed` | integer | Items snoozed now, which `items` leaves out |
| `counts.unrouted` | integer | [Unrouted](#unrouted) events from the 24 hours before now (`PRIORY_NOW` when set). See [desk.md](../daemon/desk.md#unrouted-events) |
| `counts.unheard` | integer | [Unheard](#unrouted) events from the 24 hours before now (`PRIORY_NOW` when set): kept by a task that is not running, and read by no agent. See [desk.md](../daemon/desk.md#unrouted-events) |
| `counts.dropped` | integer | Requests a trigger's `pre` script dropped in the 24 hours before now (`PRIORY_NOW` when set), as [`dropped`](#unrouted) lists them. See [desk.md](../daemon/desk.md#unrouted-events) |
| `counts.outsider` | integer | The comments and reviews from outside the repository in the 24 hours before now (`PRIORY_NOW` when set). See [desk.md](../daemon/desk.md#unrouted-events) |
| `items` | array | What waits on a person, then the queue, then worktrees that stay. `priory desk --all --json` keeps the snoozed items |
| `snoozed` | array | The stopped tasks and prompts snoozed now, as desk items with their snooze: `items` leaves them out, and with `--all` keeps them too. A snoozed ask is in [Asks](#asks) |
| `aggregates` | array | One entry per human step where two or more open asks wait, oldest first: `kind` (`aggregate`), `priority` (`warning`), `workflow`, `step`, `count`, `title` (such as `2 plans wait at approve-plan`, the title a new member's push carries before `; task <key>`), `since` (its oldest member's), `members`, the asks' ids oldest first, and `questions`, each member's question cut to its first line and 60 characters, in the same order. An ask only a person answers joins none. Each member stays in `items` and `ranked`. See [desk.md](../daemon/desk.md#aggregates) |
| `planned` | array | One entry per chain of [planned holds](../daemon/desk.md#planned-holds), in the order of its oldest `held` item: `root`, what the chain waits on (a task's key without its source, a pull request such as `owner/name#12`, an issue such as `ENG-7`, or `time`); `task`, the root's task when it is one of this runner's, else null; `line`, such as `4 tasks wait on cli:42`; `since`, its oldest member's; and `tasks`, the held tasks. Each member stays in `items` with `planned` set, and leaves `ranked` |
| `next` | object or null | The first item of `ranked` that is an alarm, a warning or a to-do; null when there is none |
| `ranked` | array | What waits on a person, best first, without the snoozed items: each a desk item with `why`, why it ranks there, and `title`, the line a notification carries. Its last item is the `unrouted` one, when events reached no task. See [desk.md](../daemon/desk.md#the-next-thing) |
| `abbots` | object | Only on `/api/desk`, which reads the factory: each abbot's id to how many of these items wait on the person for it: its asks and its stopped tasks, as its panel's `needs` lists them. The web view's rail shows these counts. See [Abbots](#abbots) |

`/api/desk` takes no parameter: one gets `400`.

Each item:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `priority` | string | `alarm`, `warning`, `caution` or `info`, from the item's kind, and for a `stall`, from its age at the time of the request. See [desk.md](../daemon/desk.md#the-next-thing) |
| `kind` | string | `ask`, `delivery`, `blocked`, `failed`, `prompt`, `command`, `held`, `batch`, `sweep`, `memory`, `memories`, `pattern`, `stall`, `jam`, `report`, `retired`, `todo`, `base`, `comment`, `queue`, `worktree`, `review` or `unrouted`, which only the ranked list holds. See [desk.md](../daemon/desk.md) |
| `id` | integer or string | The ask, task, prompt, answer's action, hold, batch, sweep, grant, report's inbox sequence number, to-do or queue place; `memories`; a failure pattern's id; a worktree's path; the key of a `queue` item that no runner accepts |
| `task` | integer or null | The task; for a `batch`, its planning task |
| `key` | string or null | The task's key |
| `step` | string or null | The task's step |
| `lane` | string or null | The task's lane |
| `since` | string or null | When the item started waiting |
| `what` | string | What the item is about |
| `question` | string or null | An `ask` item's question alone: its `what` ends with the options, as `priory desk` prints them. Other kinds have no `question` |
| `routed_to` | string or null | An `ask` item's lead, which answers it in the person's place, or null. Other kinds have no `routed_to` |
| `confidence`, `rationale` | string or null | An `ask` item's stated confidence and its rationale, or null, as for an open audit sample. Other kinds have neither |
| `autopilot_left` | string or null | Why [autopilot](../daemon/waits.md#autopilot) left an `ask` item to the person, or null. Other kinds have none |
| `generation` | integer or null | The task's generation |
| `candidates` | array | A `memories` item's waiting candidates. Other kinds have none |
| `folded` | array | The `report` item of an intake source that fails: the timed-out waits on the repositories it fails to poll that fold under it, each an `ask` item, which then leave `items` and `ranked`. Other reports have none. See [desk.md](../daemon/desk.md#waits-on-a-failing-source) |
| `planned` | string | A `held` item whose hold is [planned](../daemon/desk.md#planned-holds): the `root` of its chain in the desk's `planned`. Such an item never ranks. Other items have none |
| `snoozed_until`, `snoozed_at`, `back_early` | | The item's [snooze](#snooze) |
| `acknowledged_by`, `acknowledged_at` | string or null | Who [acknowledged](../daemon/desk.md#acknowledge) the item and when, as RFC 3339 UTC, or null while no one did since it last came back |
| `turn` | object | [Whose turn it is](#turn): an `ask` item's from its ask; a `blocked`, `failed`, `held`, `batch`, `queue`, `retired` or `worktree` item's from its task; a `report` item's `you` for the newest unread report of its source and `nobody` for an older one; any other item's from its kind. Folded items carry none |
| `runner`, `last_seen` | | An `ask` item's runner, in a factory of several, and for another runner's ask when that runner was last alive. Another runner's ask has `<runner>:<ask>` as `id`, a null `task` and no snooze, and ranks with the local asks |

## Inbox

Each message and report, oldest first: `seq`, `type`, `subject`, `task`, `outcome`, `time`, `line`
and `read`. A report has the type `priory.report`, its source as `subject`, the outcome `report`, its
line as `line`, and, once read, when it was read as `read`. Both are null on a message, except a
`factory.intake.dropped` record, whose `line` is `dropped by SCRIPT: REASON`.

## Unrouted

The events that reached no task and changed nothing (see
[routing.md](../daemon/routing.md#events-that-reach-no-task)), as an object `unrouted` with four
arrays. `priory inbox --unrouted --since SEQ` keeps the events after sequence number `SEQ`.

`owned` groups the events whose first resource a task owned or subscribed to, in any state, one
group per resource, the group with the newest event first:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `resource` | string | The resource, such as `github:owner/name#7` |
| `task` | object | The newest task that owned it: `id`, `key`, `state`, `workflow` |
| `events` | array | Its events, newest first: `seq`, `type`, `subject`, `time`, `url`, the event's URL or null, and `line`, the first line of its body, text or title, a check run's name and conclusion such as `test (ubuntu) failure`, or null |
| `follow_up` | string or null | The command that routes its next event, each argument shell-quoted: `priory revive ID` for a failed or dropped task, `priory add --workflow WORKFLOW 'TEXT'` with the task's workflow and `request_text` for a done one, else `priory subscribe ID RESOURCE`. Null for a done task's resource that `request_text` cannot name, such as a Slack thread. [`priory say ID TEXT`](../daemon/desk.md#say) reopens a done task whose pull request is open, in place of that command |
| `request_text` | string or null | For a GitHub or Linear resource, the text of a new task keyed by it: `Follow up on URL after event SEQ`, the issue's URL, which `priory add` turns into the resource as key, and the newest event's sequence number, so each follow-up is a new request |

`dropped` lists the task requests a trigger's `pre` script dropped, newest first, except one whose
key a task has since. Each source event is judged once (see
[pre.md](../intake/pre.md#one-decision-per-event)), so only this list shows that an event a trigger
wanted made no task. Its source event is not counted in `other`:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `seq` | integer | The drop record's sequence number |
| `time` | string | When the request was built |
| `trigger` | string | The trigger whose script dropped it |
| `script` | string | The script, `argv[0]` |
| `reason` | string or null | The first line the script printed when it exited 1 |
| `failed` | string or null | How the script failed, when `on_error = "drop"` dropped it |
| `key` | string | The key the request had, such as `linear:ENG-12` |
| `event` | object or null | Its source event, as in `owned`, or null when the inbox lacks it |

`unheard` groups, one group per task, the newest event first, the events that a task kept and no
agent read: the outcome `kept`, for the task that routing gave it to or for a second task through
a subscription, no prompt carries it, no wait took it, and the task is not `running`. Only feedback, closes, Linear state changes and edits, Slack replies, the kinds a task's own
key carries, and a `priory add` that joined the task count, and not the agent's own or an item the
triage model settled (see [decisions.md](../daemon/decisions.md#triage)). An event shows once it is 5 minutes old, by the
event's `time` against now (`PRIORY_NOW` when set), so a task about to start or wake is left out:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `task` | object | The task that kept them: `id`, `key`, `state`, `workflow` |
| `events` | array | Its events, newest first, as in `owned` |
| `follow_up` | string or null | `priory say ID 'Read the events that came while you slept.'` for an `asleep` or `blocked` task, whose next run carries them. For a done, failed or dropped task, the command `owned` gives for its key; `priory say` reopens a done one as in `owned`. Null for a task whose next run reads them anyway, such as a `queued` or `ready` one, and for a task that waits on a step's ask, which shows them |
| `say_text` | string or null | The text `follow_up` says to an `asleep` or `blocked` task, which Say sends under History's Unrouted filter; null for any other task, and for a task that waits on a step's ask |
| `request_text` | string or null | For a done task, the text of a new task keyed by its key, as in `owned`: null when its key is not a GitHub or Linear resource, and for any other task |

`outsider`, beside `unrouted`, lists the comments and reviews from someone outside the repository,
newest first: `seq`, `type`, `subject`, `time` and `actor`. No task takes them, so they come with
no command.

`other` counts the rest, the events no task ever owned, per source (the resource's prefix, such as
`github` or `slack`), most first: `source` and `events`.

Without `--json`, `priory inbox --unrouted` prints each owned group as its resource, event count
and task, one line per event, then its follow-up, and last one line such as `No task ever owned: 2
github events, 1 linear event.` After the owned groups, it prints `Dropped by a pre script, each judged once:` and one line per
drop: `SEQ  TRIGGER  KEY  dropped by SCRIPT: REASON`. Before the last line, it prints each unheard group as `task ID STATE
kept N events no agent read:`, one line per event, then its follow-up. Then it prints the outsider events as a group of their own,
`from outside the repository: N events`, one line per event with its author.

## Asks

Every ask, oldest first, in `asks`, and the factory's bands, highest first, in `bands`. With
`band`, only the asks of tasks in that band. `band` takes a comma-separated list and repeats, so
`?band=now,today` and `?band=now&band=today` are the same. A band the factory does not have gets
`400`, with the factory's bands in the error. With `risk`, only the asks that carry that risk:
`irreversible`, `high`, `medium`, `low`, `red`, `yellow` or `green`, or `none` for an ask with no risk. `risk` takes a list
and repeats the same way, and an ask matches when it carries any of the risks asked. Another value
gets `400`. Both filters together keep the asks that match each. `priory asks --band BAND` and
`priory asks --risk RISK` filter the same way and refuse the same values.

Without `all=1`, `asks` holds the open asks and the asks answered or withdrawn in the last 7 days.
An ask withdrawn before Priory kept `withdrawn_at`, with no withdrawal on record, counts from when it
was asked. `older` is
an object: `answered` and `withdrawn`, the number of each left out, within `band` and `risk` when they are given.
`last_visit` is the time `me` last looked at the desk, or null.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `id` | integer or string | The ask: its number, or the id an outside ask was given |
| `task`, `key`, `step`, `lane`, `band`, `repo` | | The task, its key, the ask's step, and the task's lane, band and repository. An outside ask has no task, so its `lane`, `band` and `repo` are null, and its `key` is the one it sent |
| `risk` | array of strings | What answering risks, empty for none: `irreversible` when the answer lets an irreversible step run before a person decides again, the rule `priory check --explain` uses, or when it is an agent's or a step's ask whose answer runs a [command](tools.md#commands-an-answer-runs); then the task's [merge risk](tools.md#merge-risk) verdict, `low`, `medium` or `high`; then the task's grooming grade, `red`, `yellow` or `green`. An outside ask has none. The daemon records its factory's irreversible approvals when it starts and on each [reload](../daemon/reload.md) |
| `risk_estimate` | object or null | Null when the trace cannot be read. Only on a step's ask whose answer lets an irreversible step run: that step's own row in [`priory report risk`](../daemon/trace.md#risk), over its default window. `workflow`, `step`, `trials`, `shown` (false under 20 trials), `judged_wrong` and `landed_wrong` (each `k`, `p05`, `median` and `p95`), and `line`, the History line the ask shows, such as `History: 17 of 53 tasks through this step were judged wrong within 30 days, 3 after the merge. 95 % posterior upper bounds: 43.4 % and 13.7 %.` A non-breaking space joins each number to its `%`. Under 20 trials, `line` ends `Too few to estimate.` It changes no value of `risk`. A process reads the trace for it at most once a minute per state file, so it can be up to a minute old. `/api/desk` items of kind `ask` carry it too |
| `merge_risk` | object or null | The task's latest [merge risk](tools.md#merge-risk): `verdict`, then the lines `ask`, `blast_radius`, `verification`, `rollback` and `detection`. Null before a risk step ends |
| `run` | integer or null | The run that asked |
| `changed` | string or null | When the ask's task last [changed since `me` looked](../daemon/desk.md#changed-marks), as in [Tasks](#tasks). Null for an outside ask and for another runner's ask, which get no mark yet |
| `state` | string | `open`, `answered` or `withdrawn` |
| `withdrawn_reason` | string or null | Why a withdrawn ask closed, one of the [withdrawal reasons](../daemon/waits.md#why-an-ask-or-wait-was-withdrawn): `dismissed`, `sibling-fired`, `moved-on`, `task-ended`, `revived` or `predecessor-revived` |
| `withdrawn_at` | string or null | When the ask was withdrawn, in UTC. Null for an ask withdrawn before Priory kept the time, with no withdrawal on record |
| `withdrawn_why` | string or null | `withdrawn_reason` in words: `dismissed`, `dismissed by session <session>` when a person's own session dismissed it, `a wait of its run fired first` (old rows only), `a later run called another tool`, `its task ended`, `its task was revived` or `the task it waits on was revived` |
| `revision` | integer | The question's revision. `priory answer` and `priory dismiss` take it |
| `question` | string | The question |
| `options` | array of strings | The options |
| `dismissable` | boolean | Whether a person may dismiss the ask. False for a step's ask and a hold's ask, which need an answer. Which asks take a written answer is in [waits.md](../daemon/waits.md#asks-and-answers) |
| `takes_text` | boolean | Whether the ask takes a person's written answer, by the rule `priory answer` applies. False for an answered or withdrawn ask, for the ask of a debate step a model decides, for the ask of a step no longer in the factory, and for a human step's ask whose task ran no model step, in its current generation, that reads one; the views then disable Write an answer and say "This ask takes only a choice." See [waits.md](../daemon/waits.md#asks-and-answers) |
| `approves_plan` | boolean | Whether the ask approves a plan, which `plan_file` of [the task](#task-in-detail) holds. See [The plan an ask approves](../daemon/asks.md#the-plan-an-ask-approves) |
| `review` | boolean | Whether its agent set `review`: only a person answers it. See [Review asks](tools.md#review-asks) |
| `redirected` | boolean | Whether a written answer sent the task back: a `plan` task's approval to its grading step (see [tools.md](../daemon/tools.md#plan)), or a score gate's ask each task it held to its gated step (see [score.md](../daemon/score.md#a-scorer-that-gave-no-score)) |
| `audit` | boolean | Whether the ask was an audit sample of `auto_answer`. False while it is open, so an open sample lists as any other ask; its `confidence` and `rationale` read as null until it is answered. See [The audit sample](../daemon/waits.md#the-audit-sample) |
| `plan_file` | object or null, absent | Another runner's ask only: the plan its runner posted with it, shaped as [the task's](#task-in-detail) `plan_file`. Null once the ask closes or when it approves no plan. Absent when its runner is older and posts no plan: the plan is then on that runner's view |
| `recommendation`, `tradeoff` | string or null | What the agent recommends, and the trade-off |
| `links` | array, absent | The ask's [links](tools.md#links), each `title`, `url` and `kind`, or empty. Absent on another runner's ask when its runner is older |
| `title`, `text` | string or null | The ask's title and its Markdown body. A human step's ask has the task's [merge risk](tools.md#merge-risk) as its body, when it has one |
| `task_title` | string or null | Its task's request title, as the task's `brief.title`, such as the title of the issue it came from, else for a schedule's task its [schedule title](#schedule-titles). Null when it has none or no task. Absent from another runner's ask |
| `what_waits`, `next_action` | string or null | What waits on the answer, and what the agent does next |
| `command` | object, string or null | An agent's command: `argv`, `target`, `dir`, the absolute folder it runs in, and `runs`, the options that run it. See [tools.md](tools.md#commands-an-answer-runs). An outside ask's command is the string it sent, which never runs |
| `ran` | object or null | The command its answer ran: `status` (`running`, `done`, `failed` or `uncertain`), `revision`, `error`, `stdout` and `stderr`. Null when no answer ran it |
| `coordinator`, `run_id`, `session` | string or null | Who asked from outside Priory: its coordinator, its run id and its session |
| `answer`, `answered_at` | string or null | The answer and when it came |
| `answered_by` | string or null | Who answered: `cli`, `serve`, `agent:<lead>` for a lead's answer, `auto` for the daemon's answer at the task's [`auto_answer`](triggers.md#auto_answer) level, `autopilot` for its answer while a person had [autopilot](../daemon/waits.md#autopilot) on, or `session:<session>` for a person's own session through [`priory mcp --outside`](../daemon/tools.md#answers-from-the-session), which a dismissed ask keeps too. Null when unanswered, or answered before Priory recorded it |
| `confidence`, `rationale` | string or null | How sure the agent was of its recommendation, `high`, `medium` or `low`, and why. Null when it stated none, and while the ask is an open audit sample. A plan's approval carries its grading result's. See [tools.md](tools.md#confidence) |
| `autopilot_left`, `autopilot_why` | string or null | Why [autopilot](../daemon/waits.md#autopilot) left the open ask, and why it could answer the answered one, or null |
| `routed_to` | string or null | The lead the ask is routed to, which answers it in the person's place, or null for a person. See [tools.md](../daemon/tools.md#hands-off) |
| `delivery` | object or null | The latest delivery of an outside ask's answer or dismissal to its session: `state` (`queued`, `running`, `delivered` or `failed`), `revision`, `tries`, `error`, `since` and `cleared`, when a person cleared a failed one from the desk with `priory deliver --clear`. Null when nothing was delivered. See [asks.md](../daemon/asks.md) |
| `since` | string | When the agent asked |
| `revisions` | array | Every revision of the question, oldest first: `revision`, `question`, `options`, `recommendation`, `text`, `at`, when it was asked, and `answer` and `answered_at`, the answer that revision took, or null. An ask stored before Priory kept revisions lists only its current one, dated when the ask was first asked |
| `pending` | object or null | The [held answer](#held-answers) that waits on the ask: `call`, `answer`, `by`, `due`, when it applies, in UTC with milliseconds, and `left_ms`, the milliseconds until then by the server's clock, at least 0. Null when none waits |
| `refused` | array | Every answer the daemon refused, oldest first: `revision`, the one the answer was sent for, `answer`, `by` (`cli` or `serve`), `why`, the CLI's error, and `at` |
| `snoozed_until`, `snoozed_at`, `back_early` | | The ask's [snooze](#snooze) |
| `runner` | string, absent with one runner | In a factory of several runners, the runner that owns the ask |
| `last_seen` | string or null | Another runner's ask only: when its runner was last alive, from its last `priory.runner.alive` |
| `submissions` | array | Another runner's ask only: every answer and dismiss sent to it from any machine, oldest first: `submission`, `verb` (`answer` or `dismiss`), `revision`, `text`, `sent`, then `outcome` (`answered`, `dismissed` or `refused`), `why` and `applied`, null until its runner applied it |
| `comment_submissions` | array | Another runner's ask only: every [comment on its plan](../daemon/asks.md#comments-on-a-plan) and removal sent to it from any machine, oldest first: `submission`, `verb` (`comment` or `uncomment`), `revision`, `comment` (the removed comment's id, else null), `file`, `first`, `last`, `body`, `sent`, then `outcome` (`commented`, `uncommented` or `refused`), `why` and `applied`, null until its runner applied it |

In a factory of several runners, `asks` also lists every other runner's asks from their last
[`priory.ask.posted`](events.md#prioryaskposted), with `<runner>:<ask>` as `id`. Their `task` is the
task's number on that runner, and they carry no snooze.

`priory asks` without `--json` prints only the open asks that are not snoozed, and `--all` adds the
snoozed ones.

## Snooze

An `ask`, `blocked`, `failed` or `prompt` desk item, and every ask, carry these fields. Only an ask
of a task can be snoozed: an outside ask's fields stay null. See [desk.md](../daemon/desk.md#snooze).

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `snoozed_until` | string or null | When the item comes back by itself, while it is snoozed |
| `snoozed_at` | string or null | When a person last snoozed it |
| `back_early` | object or null | `{ "at", "reason" }` once a change brought it back before its time. `reason` is `new revision`, `task state changed` or `new failure` |

## Tasks

Every task in start order. Without `all=1`, the tasks still going and the tasks that ended (`done`,
`failed` or `dropped`) in the last 7 days; `older`, an integer, is the number left out. Each task
has `id`, `key`, `workflow`, `step`, `state`, `band`, `lane`, `reason`, `position` (its place in
the queue from 1, or null), `generation`, `retired`, `tldr`, `since`
(when the task last changed state), `grade` (`red`, `yellow`, `green` or null), `grade_reason`,
`progress`, `conditions`, a held task's [conditions](#conditions) or null, `title` (its TL;DR, else
the first line of its request, else for a schedule's task its [schedule title](#schedule-titles),
cut to 120 characters), `batch` (the id of the batch it is an entry
or the planning task of, or null), `labels` (its labels as an object, which
[runner filters](runners.md#filters) match), `added_by` (the outside session that added it through
[`priory mcp --outside`](../daemon/tools.md#the-outside-server), or null), `stack`, `relations`
and `changed`, when the task last [changed since `me` looked](../daemon/desk.md#changed-marks),
or null, and `turn`, [whose turn it is](#turn). The listing also carries `last_visit`, the time
of that visit, or null. See Grades in [tools.md](tools.md#grades).

In a factory of several runners, each task also has `runner`, this runner's name, `hold`, the
hold this runner last published for it (`waiting`, `kept`, `ended`, or null before its first claim),
and `submissions`, the actions other machines sent to its current generation, as below.
The list then adds, after this runner's tasks, each task another runner holds whose hold is not
`ended`, from that runner's claim (see [runners.md](../daemon/runners.md#every-runners-tasks)):

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `id` | null | The task's number stays on its runner |
| `state`, `step` | string or null | The state and step that runner's last held message said. Null from a build that sends none |
| `changed` | null | Another runner's task gets no changed mark yet |
| `key` | string | The task's key |
| `runner` | string | The runner that holds it |
| `hold` | string | `waiting` or `kept`, as that runner last published it |
| `last_seen` | string or null | When that runner was last alive, from its last alive or held message |
| `since` | string | When the claim that gave it the key was published |
| `workflow`, `band`, `lane` | string or null | From the task's request |
| `title` | string or null | The request's TL;DR, else its source event's title, else the first line of that event's text, cut to 120 characters. Null when none is set: never the key |
| `labels` | object | The request's labels |
| `generation` | integer or null | The task's generation, as that runner last published it. Null until it does |
| `reason` | string or null | Set only while `state` is `held`: why it is held, rebuilt from the hold its runner last published, as `held: <reason>, <conditions>` |
| `conditions` | array or null | Set only while `state` is `held`: each condition of that hold, as [Conditions](#conditions) lists them, with `task`, `met` and `met_as` null |
| `submissions` | array | Every resume, revive, cancel, release and say sent to it from any machine, oldest first: `submission`, `act`, `generation`, `text`, `step`, `sent`, then `outcome` (`applied` or `refused`), `why` and `applied`, null until its runner applied it |
| `turn` | object | [Whose turn it is](#turn), from its published state, and `you` once that runner's lease lapsed |

Last comes the first request of each key that [no runner's filters
accept](../daemon/runners.md#placing-tasks-with-filters). Its `runner`, `hold` and `id` are null, and
so are `state`, `step` and `generation`. Its `reason` says why it waits, such as
`no runner accepts it until 18:00`, `since` is the request's time, `submissions` is empty, and
`workflow`, `band`, `lane` and `labels` come from the request, and `title` as above.

`priory tasks` without `--json` prints them too, with three more columns, `runner`, `hold` and
`last_seen`. `--lane` and `--grade` keep this runner's tasks only.

`relations` lists every relation the task is in, on either side, oldest first (see
[relations.md](../daemon/relations.md)). Each entry:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `task` | integer | The task the relation reads from, as in `5 fixes 3` |
| `kind` | string | `builds-on`, `fixes`, `takes-up` or `relates` |
| `other` | integer | The task it relates to |
| `by` | string | Who recorded it: a person's `$USER`, `agent`, `request` or `priory` |
| `created` | RFC 3339 | When it was recorded |

`stack` lists the pull requests the task opened or claimed, bottom first, each based on the one
before it (see [Stacks in routing.md](../daemon/routing.md#stacks)). It is empty when the task has
none. Each entry:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `pull_request` | string | The resource, such as `github:owner/name#58` |
| `number` | integer | The pull request's number |
| `branch` | string | Its head branch |
| `base` | string | Its base branch: the trunk for the bottom one, the branch below for the others |
| `state` | string | `open`, `merged` or `closed`, from the intake's close events |

`progress` is null until the task's agent or a person publishes one. Then it is an object with any
of `goal`, `acceptanceCriteria` (each `{ "id", "description", "required" }`), `latestChange` and
`nextAction`. See the `progress` tool in [tools.md](tools.md#progressgoal-acceptancecriteria-latestchange-nextaction).

## Runs

The runs still live and those started in the last 7 days, newest first. Without `all=1`, `older`,
an integer, is the number of ended runs left out. `priory runs --json` prints every run, as `?all=1` does;
`priory runs` prints them as a table, without the task, result and trace fields. Each run:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `run` | integer | The run's id |
| `task` | integer | Its task's id |
| `key` | string | Its task's key |
| `step` | string | The step it ran |
| `agent` | string or null | The agent it ran |
| `started` | RFC 3339 | When it started |
| `ended` | RFC 3339 or null | When it ended; null while it is live |
| `end` | string or null | How it ended, such as `done`, `moved`, `debated`, `blocked`, `lost`, `exited` or `unresumed`. `debated`: a debate turn that the next speaker follows. `unresumed`: a resume that sent no `SessionStart`, see [sessions.md](../daemon/sessions.md#when-a-resume-never-starts). See [runs.md](../daemon/runs.md) |
| `outcome` | string or null | Its result's outcome, such as `passed` or `approved`, or null without a result |
| `model` | string or null | The model its `factory.step.ended` event recorded |
| `tokens` | object or null | That event's `input`, `output`, `cache_read` and `cache_write` token counts |
| `usage` | object | The run's `cpu_usec`, `user_usec`, `system_usec`, `memory_peak`, `io_read`, `io_write` and `disk`, each null when unmeasured |

### Live runs

Each run of `/api/runs?live=1` has three more fields:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `signaled` | RFC 3339 or null | The last hook event of the run. Null before its first one, and for another runner's run |
| `usual_ms` | integer, or absent | The median duration in ms of the counted runs of the same workflow and step that ended in the last 30 days. Absent under 5 counted runs, and for another runner's run |
| `tail` | object or null | `line`, the last row with text on the run's visible screen, and `at`, when the server first read that line. Null before the first read, when every row is blank, for another runner's run, and with `[serve] terminal = "off"` |

A counted run ended as `done`, `moved`, `asleep` or `debated`, and no ask names it. A killed
run (`cancelled`, `held`, `preempted`, `capped`, `budget`, `timeout`, `restarted`, `compacted`)
or a lost one (`lost`, `dropped`, `exited`, `unresumed`) stopped for a reason outside its step.
A `blocked` run failed. A run that asked holds a person's wait. None of them counts.

The `line` is redacted as the [run screen](#run-screen) is, with its escape sequences and control
codes removed, and cut to 200 characters. A screen that redaction cannot clear gives a null
`tail`. The server reads each pane in the background, at most once every 10 s however many
clients ask, so a request never waits for tmux. Up to 2 readers run, and each read takes one of
the run screen's 2 places, so screens and tails together never read more than 2 panes at once. A
pane that tmux does not show within 2 s is read again only after 60 s. The first listing after
the server starts has no tail: it starts the reads that a later listing shows.

## Tasks that hold a pull request

`/api/tasks?pr=RESOURCE` returns the tasks that hold one pull request, as `{"revision": N,
"tasks": [...]}`. `RESOURCE` is the pull request's resource, percent-encoded, such as
`github%3Aowner%2Frepo%237` for `github:owner/repo#7`. The owner and repository match in any case,
as GitHub's do, so `github:Owner/Repo#7` finds the same tasks. The [GitHub extension](../adapters/github.md) reads it to find the
task to show, and to know when no task holds the pull request at all. A task can hold it in several
ways at once (see [Resources in routing.md](../daemon/routing.md#resources-what-a-task-owns)).

Each task has `id`, `key`, `workflow`, `step`, `state` and `holds`, the ways it holds the pull
request, in this order:

| `holds` | The task |
| ------- | -------- |
| `key` | has the pull request as its key |
| `stack` | opened or claimed it: it is in the task's [stack](#tasks) |
| `wait` | waits, or waited, on it |
| `subscription` | subscribes to it now |
| `review` | has its review key, `github:owner/repo:pulls/N:review:REVIEWER` |
| `owns` | none of the above, but still owns it, so its events reach the task, such as a pull request its stack later dropped |

The tasks that hold it by `key` or `stack`, which own its branch, come first, then the others, each
group by id. When no active task holds it, `tasks` lists the done tasks that hold it and that
[`say`](../daemon/desk.md#say) reopens on it, in the same two groups, newest first. A done task
that reviewed it is left out, even when it also waits on or subscribes to it. The list skips the
check of the workflow's steps, so a `say` to a listed task can still be refused. An empty `tasks` means neither kind holds the pull
request.

## Task in detail

The fields of [Tasks](#tasks) but `title` and `changed`, `turn` included, plus `repo`, `branch`, `base_sha` (the commit the task's worktree was
first created from, or null for a task with no worktree yet or one created before Priory kept it), `intervention` (`plan`, `hands-off` or null),
`auto_answer` (`high`, `medium` or null; see [triggers.md](triggers.md#auto_answer)), `lead` (the agent that answers a `hands-off` task's asks, or null), `merge_risk` (as in
[Asks](#asks)), `plan_goal`, `plan_testing`, `plan_brief` and `verification` (what the latest result that gave
them sent as its `goal`, `testing`, `brief` and `verification`, else null; see [`result`](tools.md#resultoutcome-summary-evidence-commit-reason-confidence-rationale-branches-risk-goal-testing-brief-verification-feedback-replies-batch-links)),
and these arrays, oldest first unless the table says otherwise:

| Field | Each entry |
| ----- | ---------- |
| `runs` | `id`, `step`, `agent`, `tmux`, `session`, `thread`, `cloud_head` (the commit a cloud run's session started from, or null), `cloud_branch` (the branch on `origin` the daemon took a cloud run's push from, or null), `started`, `ended`, `end`, `outcome` (its result's, or null), `model` (the model its step ran, as the `factory.step.ended` trace record names it, or null), `tokens` (the tokens its step used, as the `factory.step.ended` trace record holds them, or null), `usage` (its `cpu_usec`, `user_usec`, `system_usec`, `memory_peak`, `io_read`, `io_write` and `disk`, each null when unmeasured) |
| `steps` | A code step's action: `id`, `step`, `action`, `status`, `pull_request`, `commit_sha`, `error`, `stdout`, `stderr`, `created` |
| `asks` | An ask, as in [Asks](#asks): the task's own, and the open ask of another task that a gate holds this task's result on |
| `waits` | `id`, `run`, `kind`, `resource`, `until`, `target`, `created`, `fired`, `withdrawn` (1 once withdrawn, else null), `withdrawn_reason` (see [withdrawal reasons](../daemon/waits.md#why-an-ask-or-wait-was-withdrawn)), `withdrawn_at` (when, in UTC; null for a wait withdrawn before Priory kept the time) |
| `results` | `run`, `step`, `outcome`, `summary`, `evidence`, `commit_sha`, `reason`, `merge_risk` (a risk step's verdict and lines, else null), `created`, `links`, `attachments` and `record`. `links` lists the result's [links](tools.md#links), each `title`, `url` and `kind`, or is empty. `attachments` lists the run's [evidence items](#evidence), oldest first. `record` is null when the step has no `record` command, else its run: `state` (`queued`, `recorded`, `refused` or `failed`), `reason` (why nothing was recorded, or which files were left out and why, else null), `commit_sha`, `created` and `ended` |
| `cloud_branches` | `branch`, `why`: each branch the last sweep looked at and kept on `origin`. See [cloud.md](../daemon/cloud.md#branch-cleanup) |
| `subscriptions` | `resource`, `created`: what the task subscribes to now. Empty once it fails or is dropped |
| `inbox` | Every event routed to the task, newest first: its source event, the events routing gave it, and those another task took that fired one of its waits or that its subscription delivered to it. Each has `seq`, `type`, `subject`, `time`, `task` (the task routing gave it, or null), `outcome` (as [routing](../daemon/routing.md#outcomes) recorded it, or for an event a subscription delivered beside another task, `woke` or `kept` for this task), `prompt` (the state of this task's prompt that carries the event: `queued`, `attempted`, `uncertain`, `confirmed`, `withdrawn`, or null when none does) and `wait` (the id of this task's wait it fired, or null). See [The task's inbox](../daemon/routing.md#the-tasks-inbox) |
| `prompts` | `id`, `state` (`queued` or `held`), `created`, `said` (a person's own words when the prompt carries a `say`, else null) and `text` (the whole prompt): every prompt of the task's [outbox](../daemon/outbox.md) not typed yet, in the order the daemon types them. Empty when none waits |
| `triage` | `item` (a feedback item's URL), `class` (`trivial`, `nothing-to-do` or `persons-call`), `run` (the run whose result sorted it), `created`: how the agent sorted each review feedback item, in the order it first did. See [Review feedback](tools.md#review-feedback) |
| `scores` | `run`, `step`, `scorer`, `kind`, `verdict`, `reason` and `time` of each run's latest score by each scorer, by run then scorer. See [score.md](../daemon/score.md) |
| `kept_stops` | `run`, `reason`, `why` and `time` of each time the daemon stopped the task's kept process, oldest first. `reason` is one of `left`, `idle`, `max`, `memory`, `filter`, `pane` or `kit`. See [sessions.md](../daemon/sessions.md#when-a-kept-process-stops) |
| `held_scores` | `scorer`, `verdict`, `reason`, `happened` (the moment its `after` names) and `time` (when it graded) of each grade of a `held` scorer, oldest first. See [score.md](../daemon/score.md#held-scorers) |
| `context` | `run`, `kind` (`warned` or `compacted`), `percent`, `before`, `after`, `timed_out` and `time` of each context warning and compaction of the task's runs |
| `consults` | `id`, `investigator`, `question`, `asked`, `outcome`, `report`, `reported`, `cost_usd`, `investigation`, `generation` and `step` of each of the task's consults |
| `debates` | `id`, `step`, `commit_sha` (the branch head the first opening read), `started`, `ended` (null while the debate runs), `ended_as` (`agreed`, `asked` or `picked`, else null), `reason` (why it went to a person, else null) and `positions`: each position stored so far, oldest first, with `run`, `round` (0 for an opening), `agent`, `harness`, `model`, `verdict`, `argument`, `concedes`, `created` and `withheld`. A position is listed as soon as its turn calls `position`, before the debate's result exists. While a debate runs with one opening stored, that opening is `withheld: true`, with `agent`, `harness`, `model`, `verdict`, `argument` and `concedes` null, so the second opener cannot read it. Both openings show once both are stored, and every other position has `withheld: false`. See [debates.md](../daemon/debates.md) |
| `checks` | `key`, `title`, `until`, `waits` and `state` of each [later check](tools.md#check_latertitle-text-when) the task's agents left, oldest first. `until` is its time, or null for one that waits for a deploy, whose words `waits` holds, such as `acme/shop 18e5f79 is live in production, then 24 h`; `waits` is null for a dated one. `state` is the check's on the runner that holds it, or null before a runner claims it. While one has not ended, `reason` ends with `Leaves a later check: <key> (<title>) waits until <time or waits>.`, or `is <state>` for one that started |

And these objects:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `brief` | object | `title` and `request`, the request's title and text, each null when it has none, `description`, the description of the issue the task came from, in Markdown and cut at 20,000 characters, or null, `url`, that issue's page, null without a description, `result`, the latest result of a step named `groom`, or null, `intent`, its trigger's [`intent`](triggers.md#intent-and-noop) or null, and `noop`, its trigger's no-op cases, `[]` with none, and `issue_state`, the state the newest event of a `linear:` task's issue names, as `name` and `at`, or null |
| `plan` | object or null | The latest result of a step named `plan`, or else of a step whose name starts with `plan-`, such as `plan-implementation`. A result has `run`, `step`, `outcome`, `summary`, `evidence`, `commit_sha` and `created`. When it is null, `progress` holds the plan the agent published |
| `plan_file` | object or null | The plan the task's latest approval ask shows, as Priory stored it when that ask's revision was raised. It has `ask`, `revision`, `step`, `run` and `files`, one entry per document shown, each with `path`, `text` and `truncated`. `path` is the file it was read from, or null when `text` is the summary of `run`'s result. `text` holds at most the first 64 KB, and `truncated` is true when the file is longer. `comments` lists every [comment](../daemon/asks.md#comments-on-a-plan) on the ask, oldest revision first: `id`, `revision`, `file`, `first`, `last`, `quote`, `body`, `at` and `reply`, the agent's reply or null. `earlier_comments` lists the comments on the task's earlier asks the same way, each with its `ask`. Null when no ask approved a plan, when a later `plan` result replaced an answered ask's plan, and when another runner holds the task. That runner's open ask then carries its plan in [`asks`](#asks) |
| `check_of` | string or null | The key of the task that left this one as a later check, else null |
| `diff` | object or null | The totals of the task's [diff](#diff), without its files. Null for a task removed while it was read |
| `pull_request` | object or null | The latest pull request the task owns that has stored GitHub events: `repo`, `number`, `title`, `url`, `branch`, `base`, `head_sha` (each from the newest event that carries it), `state` (`open`, `closed` or `merged`; a reopened pull request stays `closed`, since the intake publishes no reopen event), `review` (the latest review's state, or null) and `checks`, the latest conclusion of each check run on the head: `name`, `conclusion` and `at`. `conflict` is null, or, while the pull request is open and the intake's newest merge news says its head conflicts with its base ([`github.pull_request.conflicted`](events.md#githubpull_requestconflicted) with no later `conflict_ended`): `base`, `base_sha`, `head_sha`, `since`, the news's time, and `woken`, whether the daemon already woke the task's agent to resolve it at that head |
| `pull_requests` | array | Every pull request of the task's stack that has stored GitHub events, newest first, else the one `pull_request` names, each shaped as `pull_request`. Empty when it has none |

## Diff

A task's diff is the one its pull request shows: from the merge base of the task's branch and the
branch the pull request goes into. That branch is the newest base the intake read for the pull
request of the task's own branch, else that pull request's stored base. Both commits are the ones
GitHub names: the tip of that branch and `refs/pull/<n>/head`, which holds a fork's head and a
deleted branch's too. A task with no pull request shows its branch as GitHub has it, against
GitHub's default branch. A branch that is not on GitHub has no diff, and neither has a pull
request of another repository than the task's. Once the pull request is merged, the diff keeps
the last commits fetched before the merge. A merged pull request that was never fetched, or a
head already in its base, has no diff.

The server fetches those commits from `https://github.com/<owner>/<name>.git` into a mirror under
Priory home, `diffs/<owner>/<name>.git` (see [home.md](../daemon/home.md)), and reads the diff
there. A jail hides the mirror, even when a sandbox path covers Priory home, so no jailed run can
write it. Git checks every object the fetch brings, except five checks of what old tools wrote
into real histories, which change nothing a diff reads: `zeroPaddedFilemode`, `badTimezone`,
`zeroPaddedDate`, `missingSpaceBeforeDate` and `missingTaggerEntry`. The fetch uses the daemon's
environment and the person's system and global git config, which hold the credentials the
clone's fetch uses. It never reads the task's clone, its objects or its config. The clone gives
only its branch's head, to say what is not pushed. Git may take 1 s for that read, and a failure
is kept 30 s, so a clone whose refs block git holds no reader. A run outside a jail can still
write the mirror and the person's git config.

A read fetches when the task's last fetch is 30 s old, when the intake names a head it has not
fetched, as after a push, and when the pull request's base is not the one fetched. It also fetches
when the task's record of its last fetch is gone, as when another task's fetch deleted it. One fetch per repository runs at a time, on its own thread, never on the
daemon's loop. The detail waits for it up to 2 s and a read below up to 10 s, then answers from
the last fetch, or says `busy` with the time the fetch started. A first fetch, while the mirror
holds no task's commits, takes the repository's history: it may take 30 minutes, since 1.3 GB at
10 Mbit/s takes about 17. A later fetch may take 30 s. A transfer under 1 KB/s for a minute ends.
Before each fetch, the packs a fetch cut short left are deleted. After a fetch that ran past its
limit, the next waits 30 s, then twice as long after each next one, up to 10 minutes, and may take
twice as long, up to 2 hours. The read's reason names the next try's time. On this repository,
of 1,107 commits, a first fetch from GitHub took 5.8 to 6.5 s and 46 MB, a later one 0.27 s and an
unchanged one 0.22 s. Each task's two commits keep a ref in the mirror, so a later fetch sends
only what is new. After each fetch, the refs of the repository's tasks that have neither a
worktree nor an open pull request are deleted, and `git gc --auto` packs and prunes what is left.
The mirror of a repository with no task left stays until a person deletes it.

A fetch waits for another Priory process's fetch of the same repository up to its own limit, then
fails. Before each fetch, under the mirror's lock, the `.lock` files of refs that a killed git left
are deleted. The server deletes the mirror and fetches it again, within a first fetch's limit, only
when git cannot open it or names one of its objects or packs as corrupt. It does so at most once in
24 hours: a second damage in that time fails with `the mirror of this repository is damaged again
within 24 h of its rebuild: delete it to fetch it again`. The time of the last rebuild is kept in `diffs/<owner>/<name>.rebuilt`, beside the mirror,
so a restart keeps it. Any other failure keeps the mirror and the last commits fetched. The
deleted mirror held the other tasks' records, so their next read fetches too.

Git reads the mirror as a bare repository, so no file in a worktree reaches it. It reads no system
or global config. It runs no external diff, text conversion, hook or file system monitor of the
repository. It ignores replace objects, grafts and the commit graph, fetches no missing object,
and speaks no network protocol. Git takes the `.gitattributes` of the head commit. A git before
2.42 ignores that setting, reads only the clone's `info/attributes`, and so may count a file as
text that the branch marks binary. A file over 8 MB counts as binary. Every submodule bump shows,
whatever `.gitmodules` says to ignore.

At most 2 diff reads run git at once, in a lane of their own, so slow diffs hold no reader of the
other pages. A read's file list is kept in memory for its two commits, up to 16 lists and about
64 MB, so a second read of the same pair starts no git list. A failed read is answered from memory
for 30 s, and the server's log keeps what git said.

`diff` on [the task's detail](#task-in-detail) and every read below have a `state`:

| `state` | Fields |
| ------- | ------ |
| `ready` | `source` (`pull_request` or `branch`), `fetched`, `onto` (the base branch's name), `base` and `head` (full commit shas), `github`, and the read's own fields |
| `none` | `reason`: there is nothing to read, as `the task has no branch yet`, `branch priory/7 is not on GitHub yet`, `head 4f2a9c01d3e7 is already in main` or `pull request other/name#7 is not of the task's repository owner/name` |
| `failed` | `reason`: `Priory could not fetch the diff from GitHub`, `fetching the diff from GitHub ran past 30 s`, `GitHub sent an object that fails git's checks`, `the disk of Priory home is full`, `Priory may not write the mirror of this repository`, `the mirror of this repository is damaged`, `another Priory process still fetches this repository`, `GitHub has no pull request #7`, `git could not read the diff`, `git ran past 10 s reading the diff` or `git printed a diff Priory cannot read`, while no fetch succeeded |
| `busy` | `reason`: the first fetch is still running, or the 2 readers stayed taken for 2 s on the detail, or 10 s on a read below. Read it again |
| `remote` | `reason`: [another runner's task](#another-runners-task-in-detail) |

`fetched` holds `at`, when the commits were fetched, `age_s`, its age in seconds, and `error`,
null or why the last fetch failed, in the words of a `failed` reason above. With an `error`, the
commits are the last ones fetched.

`github` holds `head`, GitHub's head, `compared`, whether the clone's head was compared with it,
and `differs`. While `compared` is false, an empty `differs` says nothing. Otherwise `differs`
holds a sentence when the clone's head is not GitHub's, such as `commit 4f2a9c01d3e7 is in the
clone and not on GitHub yet: this is the pushed head 9b1e07c2aa44`, or `the clone's branch is at
4f2a9c01d3e7, and GitHub's at 9b1e07c2aa44`.

On the detail, a `ready` diff adds `files`, `added` and `deleted` (the sums of the files git counts
lines of) and `binary` (how many it does not). The detail is shared for up to 2 s while the state
does not change, so a commit shows within 2 s.

### `GET /api/tasks/{id}/files[?base=SHA&head=SHA]`

The diff's files at its current commits, or at `base` and `head`, both full shas fetched from
GitHub, such as the pair before a force-push.
`{id}` is the task's number, its key, or `<runner>:<key>` for this runner's task. It adds `total`,
`cut` (true past 3,000 files) and `files`, the first 3,000 in git's order, each with:

| Field | Meaning |
| ----- | ------- |
| `path` | The file's path at `head` |
| `old_path` | Its path at `base` for a rename or a copy, else null |
| `readable` | False when a path of it is not UTF-8. `path` then shows its bytes with `�`, and no read below can name it |
| `status` | `added`, `modified`, `deleted`, `renamed`, `copied` or `type_changed` |
| `similarity` | How alike a rename's or a copy's two sides are, in percent, else null |
| `old_mode`, `new_mode` | Its git modes, such as `100644`, `100755` or `120000` for a symbolic link. `000000` on the side it is not on |
| `old_blob`, `new_blob` | Its blob ids, all zeros on the side it is not on |
| `added`, `deleted` | Its added and deleted lines, null for a binary file |
| `binary` | Whether git counts no lines of it |

### `GET /api/tasks/{id}/diff?path=PATH&base=SHA&head=SHA[&from=N]`

One file's hunks between `base` and `head`, which are required. `path` must be the `path` of a
`readable` file of the pair's list; any other answers `404`. It adds the file's fields above and:

| Field | Meaning |
| ----- | ------- |
| `binary` | True for a binary file, which has no hunks |
| `too_large` | True when either side is over 8 MB, or its patch over 16 MB: no hunks |
| `hunks` | Each `old_start`, `old_lines`, `new_start`, `new_lines`, `header` (the text after its second `@@`) and `lines` |
| `cut` | True when the file has more lines than this read returns |
| `next` | The `from` that reads on, or null |

Each line has `kind` (`context`, `add` or `delete`), `old` and `new` (its line numbers, null on the
side it is not on), `text`, `clipped` (true when `text` was cut at 4,096 bytes) and `no_newline`
(the file ends on it with no newline). `text` keeps a carriage return at its end. A type change
lists the old file's deleted lines, then the new file's added lines. A read returns at most 2,000
lines and 256 KB of text, counted over the file's hunks from line `from`, 0 by default. The server
keeps only those lines and counts the others. A hunk cut by a read starts the next read with its
header again.

With these fields, a client rebuilds each hunk of git's own patch byte for byte, except that a
line's bytes that are not UTF-8 read as `�`. A side of no lines names the line after the hunk, as
`old_start` 1 where git prints `-0,0`.

Both reads answer `400` for an unknown parameter, a sha that is not 40 or 64 hex digits, or one
commit without the other, and `404` for a commit never fetched from GitHub or a task that does not
exist.

On a debug build on a busy desktop, with 5 changed files, the detail took 57 to 62 ms on its first
read and 29 to 34 ms after. With a diff that fails, it took 53 to 58 ms on the first read and
27 ms while the failure was kept. Before the reads were hardened, the same build took 122 to 130 ms
and 34 to 39 ms, on a branch of 301 files.

## Another runner's task in detail

`/api/tasks/{runner}:{key}` serves a task another runner holds, with `{key}` percent-encoded, as
`/api/tasks/a:github%3Aowner%2Frepo%2342` for `github:owner/repo#42` on runner `a`. It reads the
newest [`priory.task.posted`](events.md#priorytaskposted) of that key: its `key`, `workflow`,
`step`, `state`, `band`, `lane`, `reason`, `tldr`, `since`, `generation`, `progress`, `brief`,
`plan`, `results`, `asks`, `steps` and `pull_request`, as in [Task in detail](#task-in-detail),
and `posted`, when that runner posted it, and `dropped` when the post lost its oldest items.
`dropped.links` counts the links of the results it dropped. A result from an older runner has no
`links`. The
post's [limits](events.md#priorytaskposted) apply. Then:

| Field | Meaning |
| ----- | ------- |
| `id` | Null: the task's number is its runner's |
| `runner`, `hold`, `last_seen`, `submissions`, `conditions` | From the claim, as [Tasks](#tasks) lists another runner's task |
| `reason` | The post's, the owner's own words. From the claim when the post has none or is older than the claim |
| `runs` | The runs that runner posted for the key, oldest first, as [Runs](#runs) lists them, each with `id`, its run number there |
| `asks` | Each ask's `id` is `<runner>:<ask>`, which the ask writes take, and its `task` is null |
| `diff` | `{"state": "remote", "reason": "the diff stays on runner <runner>"}`: no diff crosses the log. [`/files` and `/diff`](#diff) answer `404` with that sentence |

Before the first post it serves the claim alone, as Tasks lists it. With `{runner}` this runner, it
serves the task's own detail. See [runners.md](../daemon/runners.md#every-runners-tasks).

## Reviews

A person's comments on a task's pull request, kept as drafts, then sent as one review with an
optional answer. [reviews.md](../daemon/reviews.md) explains the hold, the agent's message, the copy
on GitHub and the placement after a push. Each write sends the daemon one `review` line. Each
needs a JSON body of at most 16 KiB, as the other [writes](#writes) do. A task named
`<runner>:<key>` gets `404`, naming the runner: its drafts and its diff stay there.

`GET /api/tasks/{id}/review` takes no parameter and answers:

| Field | Value |
| ----- | ----- |
| `state` | `ready`, or `none` with `reason` while the task has no pull request |
| `repo`, `pull_request` | the pull request the drafts are on |
| `head`, `diff_reason` | the diff's head now, or null with why the diff is not read |
| `login` | the `gh` login the copy on GitHub is posted as, or null while `gh` cannot say |
| `drafts` | each draft: `id`, `kind` (`line` or `shot`), `head`, `body`, `at`, then `path`, `side`, `first`, `last`, `quote` and `place`, or `evidence`, `x` and `y`. `place` holds `state` (`same`, `moved`, `outside` or `older`) and the lines it sits on now, `first` and `last`, or null while the diff is not read |
| `held` | the review in its hold: `call`, `due`, `summary`, `ask` and `comments`, or null |
| `sent` | the last 10 reviews, newest first: `call`, `outcome` (`applied`, `withdrawn` or `refused`), `ended`, `summary`, `ask`, `why`, `comments`, `agent` (`prompt`, the prompt that carried it, and `unheard`, why no agent heard it) and `github` (`state`, one of `none`, `due`, `posting`, `unsure`, `posted` or `failed`, with `url`, `why`, `tries`, `next_try` and `login`) |
| `waits` | the task's open ask, `ask`, `revision` and `question`, with `says`: the comments go with its answer. Null when none waits |
| `caps` | `drafts` 200, `text` 4096 and `review` 60000 |

| Write | Body |
| ----- | ---- |
| `POST .../review/drafts` | `head`, the full sha the page read, and `body`, a text that is not blank, of at most 4 KB. Then either `path`, `side` (`LEFT` or `RIGHT`), `first` and `last`, its 1-based lines, and `quote`, their text joined by newlines, of at most 4 KB; or `evidence`, one of the task's evidence items, and `x` and `y`, fractions from 0 to 1. Optionally `call` |
| `POST .../review/drafts/{draft}/delete` | `{}`, or optionally `call` |
| `POST .../review` | `call`, a UUID its undo names; `head`, the full sha the page read; `drafts`, the ids the page showed; optionally `summary`, of at most 4 KB, `answer`, with `ask`, `revision`, one of `option` or `text`, and `run`, and `hold_ms`, from 1 to 10000 |
| `DELETE .../review/{call}` | No body |
| `POST .../review/{call}/retry` | `{}` |

| Reply | When |
| ----- | ---- |
| `400` | a body that does not parse, a send with no `call`, or an answer with both or neither of `option` and `text` |
| `404` | no such task, draft or review of the task, or another runner's task |
| `409` | the draft went with another review; a review of the pull request is held; the call already sent a review, or its undo came first; the ask is answered or asked again; an irreversible answer on a head other than the one the diff's last fetch pinned, or before Priory knows any head; an undo after the review was sent |
| `422` | a field past its cap or out of range; 200 drafts already; a review whose body on GitHub, with every comment in it, would pass 60,000 bytes; a task whose own branch has no pull request; a review no agent can hear; an answer the daemon refuses, or one that takes no hold sent with `hold_ms` |

A resend with the same `call` gets the same reply.

## Evidence

Each item in a result's `attachments`, and in `priory evidence TASK --json`, has:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `id` | integer | The item's id, which `/api/evidence/{id}` serves |
| `run` | integer | The run whose result carries it |
| `kind` | string | `image`, `cast` or `video` |
| `caption` | string | One line of at most 200 characters, as the agent or the `record` command wrote it. Show it as text |
| `commit_sha` | string | The commit it was made at |
| `bytes` | integer | Its size |
| `sha256` | string | Its SHA-256, in hexadecimal |
| `created` | string | When it was stored, in UTC |
| `approved` | boolean | Whether the task's latest approval covers it: it existed when the person answered |
| `viewport` | object or null | `width` and `height`, the screen it was made on, in pixels, as its [shot](../daemon/evidence.md#what-an-item-was-made-at) declares |
| `scheme` | string or null | `light` or `dark`, the colour scheme it was made in |
| `before` | integer or null | The id of the item it replaces, which a page shows beside it as its before |

`GET /api/evidence/{id}` returns the file with a fixed content type for its type: `image/png`,
`image/jpeg`, `image/webp`, `video/mp4`, `video/webm`, or `text/plain; charset=utf-8` for a cast.
Every reply carries `X-Content-Type-Options: nosniff` and `Content-Security-Policy: sandbox`, and an
image or a video `Content-Disposition: inline`. See [evidence.md](../daemon/evidence.md).

## Queue

| Field | Each entry |
| ----- | ---------- |
| `bands` | The name of one of the factory's bands, highest first, as the daemon last recorded them. A band that holds no task is listed too |
| `workflows` | The name of one of the factory's [requestable](workflows.md#top-level-keys) workflows, sorted. `null` from `priory queue --json` without `DIR` |
| `opted_out` | The name of one of the factory's other workflows, sorted. `null` as `workflows` is |
| `default_workflow` | Not a list: the [`[request]`](factory.md#request) workflow. It is null when the factory sets none, and in `priory queue --json` without `DIR` |
| `up_next` | One of the next three runs, soonest first: `at`, `kind`, `task`, `key`, `title`, `trigger` and `why`. See [Up next](#up-next) |
| `lanes` | A lane with a [`max_running`](lanes.md#lane-keys), by name: `lane`, `running` (its tasks' live runs), `cap` (the cap in force now, null for none), `max_running`, `window` (such as `mon-fri 08:00-18:00`, null when the cap holds at every hour) and `max_running_outside`. `priory queue --json` without `DIR` lists none |
| `waiting` | A queued or ready task in start order, then each held task by when it was held: `position` and `band_position` (its place in the queue and in its band, null for a held task), `id`, `key`, `title`, `workflow`, `step`, `state`, `band`, `aged` (the band [`[queue] age`](../daemon/runs.md#aging) moved it up to in start order, null when it starts in its own band or is held), `lane`, `reason`, `since`, `conditions` (see [Conditions](#conditions)), null for a task that is not held, `stops`, the tasks whose runs stop at their next turn end to make room for it, and `protected`, each live run's task that it may not stop, as `{task, reason}` (see [room.md](../daemon/room.md#urgent-wakes)); both are `[]` for any other task |
| `asleep` | An asleep task, longest asleep first: `id`, `key`, `title`, `workflow`, `step`, `band`, `lane`, `since` (when it fell asleep), `retired`, and `waits`, each open wait as `kind`, `on` (what it waits on, as `priory waits` shows it) and `since` (when it was stored). A task asleep only on an ask has no waits |
| `running` | A live run, this runner's oldest first, then each other runner's run its posts say is live, while that runner is in the factory and its lease holds: `run`, `task` (null for another runner's run), `key`, `title`, `band` (its task's, null when unknown), `step`, `agent`, `runner` (the runner's name, null when this runner has none) and `started` |
| `busy` | The tasks in state `running`, as `running`, and in state `blocked`, as `blocked`: this runner's, plus each other runner's its held messages name. A task runs with no live run at a script or gate step |
| `ended` | A task done, failed or dropped in the last day, latest first: `id`, `key`, `title`, `workflow`, `step`, `state`, `reason`, `ended` |
| `usage_caps` | Not a list of rows: one object per [usage cap](factory.md#capsusagewindow) of the factory, as `priory budget --json` prints it: `window`; `ceiling`, today's; `set_until`, the end of a `priory budget set`, else null; `next_day`, when the next budget day starts; `used` and `at`, the fresh reading and its time, both null without one; `fresh`; `source`, `run`, `probe` or `snapshot`, and `taken`, when that source took the reading, both null without a reading; `reset`, the `at`, `from` and `to` of a reset the probe saw, else null; `pending`, each `used` and `from` source that waits for a probe; `holds`, whether new runs wait; and `line`, the desk line while it holds, why there is no fresh reading, or null. `[]` from `priory queue --json` without `DIR`. See [spend.md](../daemon/spend.md#usage-caps) |
| `view_only` | `true` on a view-only machine |
| `unheard` | The factory's other runners whose lease lapsed, by name: this machine does not know their runs or queue. `[]` without runners |
| `runner` | This machine's runner name, which Work offers as a give's target. `null` before the machine has one |

Each row of `waiting`, `asleep`, `running` and `ended` also has `turn`, [whose turn it is](#turn).

A row's `title` is its task's TL;DR when one is set, else the first line of its request text, cut
to 120 characters. It is null for a schedule firing that starts a new task.

### Up next

`/api/queue` reads the schedules of the factory `serve` runs. `priory queue DIR --json` reads those
of the factory in `DIR`, and `priory queue --json` lists no schedule firings.

| `kind` | `at` | `why` |
| ------ | ---- | ----- |
| `queued` | Now: it starts once there is room | The task's own wait reason when it has one, such as `waits for its claim to reach the log`; else `first in the queue`, `a band above it`, or `queue position <n>` |
| `held` | The end of its time hold, once time is all it still waits for | `held until <time>` |
| `scheduled` | The trigger's [next firing](../intake/schedule.md#next-firing) | `schedule <trigger> fires` |

`task` and `key` name the task, and are null for a firing that starts a new task. `trigger` names
the schedule trigger of a `scheduled` entry, and is null otherwise.

- A schedule without a fixed `key` starts a task at each firing, so up next can list several of
  its firings.
- A schedule with a fixed `key` lists only its next firing. Its later firings coalesce into that
  task.
- A firing for a live task that is not asleep coalesces into it, so up next leaves it out.
- Up next leaves out a schedule with a `hold`, and held tasks that wait for more than time. They
  wait for their release, so they have no start time.

### Schedule titles

A task that a `schedule` trigger started has no title from a text unless the trigger has a
`prompt`. Its title then names the schedule in words and says when the firing was due. The task
lists, the asks, the desk's alarms and the notifications all read this same title. The trigger
name's `-` and `_` become spaces, and its first letter is a capital.

| The task's request | Its title |
| ------------------ | --------- |
| `due`, from an intake that stores it | `Mutation cleanup, 25 Dec 02:00`, in the trigger's zone |
| `scheduled` only, from an older intake | `Mutation cleanup, 25 Dec 01:00 UTC` |
| neither | `Mutation cleanup` |

A key with a time, `schedule:mutation-cleanup@2026-12-25T01:00:00Z`, and a fixed key,
`schedule:dev-break`, get the same title. The title reads the task's stored request, never the
factory. A task keeps its title after its schedule is renamed or deleted, under the name it fired
with. A TL;DR or a `prompt` gives the title instead.

### Conditions

A held task lists each condition of its hold, in the order it was given, under `conditions`.
`priory tasks --json` and `/api/tasks/{id}` carry the same field.

| Field | Meaning |
| ----- | ------- |
| `kind` | `person`, `time`, `task`, `issue`, `merge`, `blockers`, or a batch entry's `merged` or `waiting` (see [batches.md](../daemon/batches.md)) |
| `until` | A time condition's instant |
| `task` | The other task of a task, `merged` or `waiting` condition |
| `resource` | `linear:<issue>` for an issue or blockers condition, `github:<owner/name>#<number>` for a merge |
| `met` | When the condition was met, or null |
| `met_as` | How it was met, such as `task 9 is done` or `ENG-7 is Done`, or null |


## Turn

Every task row of [Tasks](#tasks), [Queue](#queue) and [Task in detail](#task-in-detail), and
every [Desk](#desk) item, has `turn`: who acts next on it. `priory tasks --json`, `priory queue
--json` and `priory desk --json` carry the same. See
[whose-turn.md](../design/whose-turn.md#the-turn) for the rule behind each value.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `party` | string | `you` (a person), `agent` (an agent run, a lead or autopilot), `room` (this factory's capacity), `world` (something outside Priory, such as CI, a review or a time) or `nobody` (the task ended) |
| `since` | string or null | When that party's turn began: the ask's, hold's, wait's or run's own time, else the task's last change, an ended task's end, or another runner's last sign of life |
| `why` | string | One line of at most 200 characters, such as `waits on CI of owner/name#212` or `build, run 103, 3 min`. It never holds a run's output: a failed recipe's reason is cut before ` Its output ended with:` |
| `on.kind` | string | What gives the turn: `ask`, `hold`, `wait`, `run`, `queue`, `claim`, `lease`, `end`, or `item` for a desk item with no task |
| `on.id` | integer or null | That ask's, hold's, wait's or run's id, or a desk item's when it is a number |
| `on.task` | integer or null | The other task a `task`, `merged` or `waiting` hold, or a `task` wait, names. The turn copies that task's party, one step deep |

When several reasons hold a task at once, `you` wins over `agent`, which wins over `world`, which
wins over `room`; within one party the oldest `since` wins. A queue reason that no rule covers
gives `room`. A state, hold or wait that no rule covers gives `you`, with `why` starting
`no rule gives its turn:`.

## Runbooks

A runbook lists what is left to ship one going batch, or the steps of a runbook that belongs to no
batch. `/api/runbooks` lists each going batch's runbook and each open standalone runbook, in the
order they started: a batch's `went` and a standalone runbook's `opened`. A batch's stack steps are
read from its entries and their pull requests on each request, and are never stored. Its operational
steps, gates, notes and order come from the [`priory.runbook.*` messages](events.md#runbooks) that
`priory runbook` publishes. See
[docs/design/cockpit-patterns.md](../design/cockpit-patterns.md#the-runbooks-page) and
[docs/design/standalone-runbooks.md](../design/standalone-runbooks.md).

| Field | Meaning |
| ----- | ------- |
| `batch` | A batch's runbook only: `id`, `key`, `title`, `repo`, `lane` and `went` |
| `runbook` | A standalone runbook only: `key`, such as `runbook:invoice-review`, `title`, `issue`, `task` (the key of the agent's task that opened it, or null), `talk`, `by` (who opened it), `opened`, and `closed`, `closed_by` and `reason`, null while it is open. `talk` is `id` and `active` of this machine's newest task with key `task`, which the page's Talk opens, or null when no task opened it or this machine holds none |
| `done` | How many steps have status `merged` or `done`. A `dropped` step does not count |
| `total` | How many steps the runbook has, but for a pull request step whose pull request closed unmerged |
| `updated` | For a batch, the latest `changed` time among its entry tasks, or null. For a standalone runbook, the latest time a step was written or done or a note written, else `opened` |
| `steps` | The steps in order, each a [step](#runbook-steps) |
| `notes` | Each note, oldest first: `id`, `text`, `by` and `written` |

### Runbook steps

Entries joined by `waiting` edges make one stack step, bottom first. A batch whose entries never
stack has one step per entry. Stack steps go in the plan order of their bottom entries, unless a
person moved them. Operational steps go where a person put them.

| Field | Meaning |
| ----- | ------- |
| `position` | The step's number, from 1 |
| `id` | A stack step's bottom entry id, such as `e1`, or an operational step's id, such as `s3f9a1c` or `s3f9a1c-2` |
| `kind` | `stack` or `operational` |
| `gates` | Each step it waits on: `after` (its id), `after_position`, `moment` (`start` or `merge`) and `met`, true once that step is `merged` or `done` |
| `title` | The bottom entry's title, or the operational step's |
| `status` | What the step waits on: see below |
| `entries` | Each entry of the stack, bottom first: `entry`, `issue`, `title`, `task`, `key` and `stage`, as `/api/batches/{id}` shows them. `task` and `key` are null before the batch went |
| `pull_requests` | Every pull request of the entries' tasks, bottom first: `entry`, `pull_request`, `number`, `url`, `title`, `state` (`open`, `merged` or `closed`), `review` (the latest review's state, or null) and `checks`, each check run on the latest head as `name`, `conclusion` (null while it runs) and `at` |

`status` comes from the lowest pull request still open, as the
[pull request summary](../../DESIGN.md#pull-request-summary) reads its checks and review:

| `status` | When |
| -------- | ---- |
| `<name> failing`, `N checks failing` | a check failed |
| `changes requested` | the latest review requests changes |
| `CI running` | a check has no conclusion yet |
| `ready to merge` | the latest review approves |
| `ready to review` | none of the above |

With no open pull request, the first entry not merged or dropped gives it: `in progress` for a
started or waiting entry, `failed` for a failed one, and `to do` for one planned, queued or
blocked. A step whose entries all dropped is `dropped`, and one whose entries
all merged or dropped, with at least one merged, is `merged`.

An operational step's `entries` and `pull_requests` are empty, its `status` is `to do` or `done`,
and it has these fields too:

| Field | Meaning |
| ----- | ------- |
| `operation` | `command`, `apply`, `migration`, `flag`, `deploy`, `watch` or `pull_request` |
| `pull_request` | The pull request a `pull_request` step names, such as `github:acme/shop#301`, else null |
| `environment` | Where it runs, such as `prod`, or null |
| `command` | The command a person or agent runs, or null. Untrusted text |
| `by`, `written` | Who last wrote it, and when |
| `done_by`, `done_at`, `version` | Who marked it done, when, and the version a deploy shipped; null until it is done |

A `pull_request` step's `pull_requests` holds its one pull request, as a stack step's does but
without `entry`, read on each request from the inbox's events. With no event yet, its `title`,
`state` and `review` are null and `checks` is empty. The step's `title` is the pull request's title
when the step has none, else its name, such as `acme/shop#301`. Its `status`, first match wins:

| `status` | When |
| -------- | ---- |
| `merged`, `closed` | The newest `github.pull_request.closed` event, with `merged` true or false |
| `done` | A person marked it done while it is open, or before the inbox saw it |
| `waits on step N` | A gate on it holds: step N is neither `merged` nor `done` |
| `<name> failing`, `changes requested`, `CI running`, `ready to merge`, `ready to review` | As for a stack step |
| `repository read failing` | The inbox has no event of it, and the newest poll of its repository failed. The step's `error` holds that poll's error, such as `gh: Not Found (HTTP 404)` |
| `not seen yet` | The inbox has no event of it yet |

The intake publishes no event when a pull request reopens or is a draft. So a reopened pull request
reads `closed` until it merges, and a draft reads as an open one, such as `ready to review`.

## Costs

`/api/costs` prices from the `prices.toml` of the factory `serve` runs, as of its last [reload](../daemon/reload.md). Both
parameters are optional: `since` takes an RFC 3339 instant or a duration such as `30 days`, and `by`
one of `workflow` (the default), `agent`, `model`, `machine`, `repo` and `lane`. See
[trace.md](../daemon/trace.md#costs) for the windows, what each dimension reads, and how every
runner's costs reach each machine.

| Field | Value |
| ----- | ----- |
| `by` | The split's dimension |
| `current`, `previous` | The two windows: `since` and `until`, `since_day`, the local date `since` falls on in the daemon's timezone, as `days` are keyed, then a [total](#cost-total) and `merges` |
| `days` | One entry per local day of either window with a record, a merge or a task ended or requested, oldest first: `day` (`YYYY-MM-DD`), a [total](#cost-total), `merges`, then the work merged: `added` and `deleted`, the lines of the merges whose lines are known, or null when none is; `lines_unknown`, the merges whose lines are unknown; `done`, `dropped` and `requested`, this machine's tasks; and `cost_per_1k_added_usd`, or null with no known line added or no cost. See [trace.md](../daemon/trace.md#costs) |
| `split` | One entry per value of the current window's records, sorted: the value under the dimension's name, such as `"model": "claude-opus-5-5"`, and a [total](#cost-total) |
| `scores` | One entry per value and scorer of the current window's scores, sorted: the value under the dimension's name, `scorer`, then the count of each verdict, `pass`, `fail`, `error` and `not_applicable`. A run counts once per scorer, with its latest score in the window |
| `caps` | One entry per spend cap: `scope` (`factory`, `trigger <name>` or `lane <lane>`), `period` (`task`, `day` or `week`), `cap_usd`, `spent_usd` and `task`. A `day` or `week` cap's `spent_usd` is what its window spent up to now, and `task` is null. A `task` cap's is the most an active task under it spent, and `task` names that task; both are null with no such task. See [spend.md](../daemon/spend.md) |
| `held` | One entry per task held at a spend cap now, by task: `task`, its `key`, the cap it reached as `scope` and `period`, `cap_usd`, and `spent_usd`, what the cap counted when the task was held: the task's spend for a `task` cap, its window's for a `day` or `week` cap. See [spend.md](../daemon/spend.md#held-with-one-ask) |
| `runners` | One entry per runner of the factory, sorted: `runner`, `last_seen`, when its lease was last renewed, or null, and `last_cost`, the `time` of its newest priced record this machine counts, or null. A view uses them to say whose costs may be late. Empty in a factory with no runner files |

### Cost total

| Field | Value |
| ----- | ----- |
| `cost_usd` | The dollars of the priced tokens. Null when no record was priced and some were unpriced or had no tokens |
| `tokens` | Every counted token: `input`, `output`, `cache_read` and `cache_write` |
| `unpriced` | Each model with no price: `model` and its `tokens` |
| `unknown` | The records with no `tokens`: model steps, handler calls and summarizer calls |

## Usage

`/api/usage` shows the Claude plan's windows of the daemon's account, the one its runs use, against
the factory's [usage caps](../daemon/spend.md#usage-caps). Each window's reading is the newest of
the account's kept reading and the snapshot file, as the cap reads it. The body names no token or
other secret of the account. It takes no parameter, and a `POST` gets `405`.

`accounts` is empty when the account has no reading and the factory has no usage cap. Otherwise it
holds one account:

| Field | Value |
| ----- | ----- |
| `account` | The account's `oauthAccount.accountUuid`, or `default`. See [Where the reading comes from](../daemon/spend.md#where-the-reading-comes-from) |
| `api` | `true` when the newest reading of every window says the account is billed by use: it has no plan windows, and `windows` is empty |
| `windows` | One [window](#usage-window) per window that has a reading or a cap, `five_hour` first |

### Usage window

| Field | Value |
| ----- | ----- |
| `window` | `five_hour` or `seven_day` |
| `used` | The reading, in percent of the window. Null with no reading |
| `at` | When the reading was taken, RFC 3339. Null with no reading |
| `resets_at` | When the window resets, RFC 3339. Null when the reading has none |
| `pace` | Where the reading would be now had the window been spent evenly since its last reset, in percent to one decimal. Null with no `resets_at`, or once it has passed |
| `cap` | The window's usage cap: `ceiling` in percent, `when`, such as `mon-fri 08:00-18:00 Europe/Paris` or null for always, and `applies`, whether `when` holds now. Null with no cap |
| `state` | `fresh`; `stale`, when the reading is older than the cap's `max_age` (10 minutes with no cap), past `resets_at`, or dated more than a minute ahead of the clock; or `none`, with no reading |

## Grades

`/api/grades` takes an optional `since`, an RFC 3339 instant or a duration such as `30 days`, and
counts the tasks created since then; without it, every graded task. See
[trace.md](../daemon/trace.md#grades) for what each label means.

| Field | Value |
| ----- | ----- |
| `since` | The window's start as an instant, or null |
| `by` | `"lane"` from `priory grades --by lane`, else null. `/api/grades` answers null |
| `one_shot` | Green's headline: `clean`, its `approved-clean` tasks; `outcomes`, its tasks with a final outcome; `rate`, `clean` over `outcomes`, or null with none; and `target`, `0.9` |
| `grades` | One entry per grade, `red`, `yellow` then `green`: `grade`; `tasks`, its tasks; `outcomes`, those with a final outcome; and `labels`, an object with each of the six labels as a key, each `{"count": N, "share": S}`, where `share` is `count` over `outcomes`, or null with none. With `by` set to `lane`, one entry per lane and grade, each with `lane`, the lane its tasks have now or `-` |

## Attention

Both parameters are optional: `since` takes what `/api/costs` takes, and `by` one of `workflow` (the
default), `lane` and `kind`. See [trace.md](../daemon/trace.md#attention) for what counts as an act,
a wait and away time. Minutes are numbers, not rounded.

| Field | Value |
| ----- | ----- |
| `since`, `until` | The window |
| `by` | The split's dimension |
| `acts` | The person's acts in the window |
| `person_minutes` | The attention those acts cost |
| `merges` | The merged pull requests in the window, as `/api/costs` counts them |
| `person_minutes_per_merge` | `person_minutes` divided by `merges`, or null with no merge |
| `waits` | The [waits](#waits) of the asks asked in the window |
| `split` | One entry per value of the acts and waits, sorted: the value under the dimension's name, such as `"lane": "lane-a"`, then `acts`, `person_minutes` and `waits` |
| `tasks` | One entry per task, in id order: `id`, `key`, `workflow`, `lane`, `state`, `since` (its creation), `until` (its end, or null while active), then `wall_minutes` split into `working_minutes`, `person_wait_minutes`, `world_wait_minutes` and `queued_minutes` |
| `noop` | One entry per trigger of the tasks that ended in the window, sorted: `trigger`, `ended`, `noop` (those that ended with no ask and no write), `share` (`noop` over `ended`), `should_have` (those that asked or wrote although a calibrated intent scorer found a no-op case), `should_have_weight` (what those tasks weigh: 1 per ask, 2 per pull request, 1 for a commit with no pull request) and `should_have_person_minutes` (the attention their acts cost). See [trace.md](../daemon/trace.md#no-op-tasks) |

### Waits

| Field | Value |
| ----- | ----- |
| `acted` | The ask revisions a person acted on |
| `open` | The ask revisions still waiting |
| `median_minutes`, `p90_minutes` | The acted waits' median and nearest-rank 90th percentile; null with none |
| `median_present_minutes`, `p90_present_minutes` | The same, without the time the person was away |

## History

`/api/history` lists what was done for `me` from a time on, newest first, one page at a time.
Every parameter is optional:

| Parameter | Value |
| --------- | ----- |
| `since` | An RFC 3339 time. By default, the line "Since I looked" counts from: the end of the person's visit before this one, or a day ago before a second visit |
| `before` | The `next` of the previous page, percent-encoded. Without it, the first page |
| `limit` | The most items in the page, from 1 to 200; 50 by default |

Another parameter or a bad value gets `400`. Reading the history never moves the visit or the
line: only `POST /api/seen` and `priory seen` move them. Only an active look counts for the line: a
`POST /api/seen` with `active`, or a `priory seen`. An active look that comes 1 hour or more after the
active look before it starts a new visit, and the line becomes the time of that earlier look. A look
within the hour leaves the line where it was. A look that is not active, such as a Desk left on screen,
moves the visit and never the line. The line is the person's, so every device and tab counts
from it. Each page costs about the same however far back `since` is: each source is read newest
first from the cursor, and stops when the page is full.

| Field | Value |
| ----- | ----- |
| `since` | The time the history starts at, in milliseconds |
| `visit` | The `me` visit, or null |
| `items` | The page's items, newest first, apart from the failures. Items at the same time list by `kind` in reverse alphabetical order |
| `failures` | On the first page, every `failed` item from `since` on, newest first, up to 100. An empty list on a later page |
| `failed` | On the first page, how many tasks failed from `since` on, however many `failures` holds. Null on a later page |
| `more` | Whether another page follows |
| `next` | The `before` of the next page, or null on the last one |
| `spend` | `usd`, what the factory spent from `since` to now, and `caps`, each spend cap with what it spent, as [Costs](#costs) lists them |
| `revision` | The state's revision |

Each item has `kind`, `at`, `task` (this machine's task number, or null), `key` and `line`, a
sentence to show. `kind` is one of these:

| `kind` | One item per | Other fields |
| ------ | ------------ | ------------ |
| `autopilot`, `auto`, `lead` | Ask answered by [autopilot](../daemon/waits.md#autopilot), by the task's [`auto_answer`](triggers.md#auto_answer) level, or by a lead | `ask`, `answer`, `by` (the ask's `answered_by`) and `why`, the autopilot's reason or null. `line` is the ask's title or question |
| `merge` | Pull request, at its first merged close, whether this machine's inbox or another runner's post said so | `pull_request`, `runner`, null on this machine, and `title`: the close event's title, else its task's, or for another runner's merge its request's, else null. `line` is "o/r#7 merged: " and the title. A pull request whose first merged close is older than `since` is left out |
| `failed` | Task, at its newest failure since `since` | `times`, how many times it failed since then, so a revived task that failed again is one item, and `state`, the task's state now. `line` is its reason while the task is still `failed`, else "failed, now " and its state, such as "failed, now done" |
| `report` | Report an agent posted, such as a `notify` | `report`, its inbox position, and `read` |
| `journal` | Journal entry | `trigger` and `entry`, its id. `line` is its kind and its summary, as [Journals](#journals) gives it |

The answers, failures and reports are this machine's own. Another runner's tasks show only their
merges and journal entries.

## Search

`/api/search` finds what a person's text names, quick enough to ask on each keystroke. It reads
this machine's tasks only: another runner's tasks are not in its index.

| Parameter | Value |
| --------- | ----- |
| `q` | The text, percent-encoded: 1 to 200 characters after trimming. Only its first 8 words are matched |
| `limit` | The most tasks, from 1 to 50; 20 by default |

`q` missing or out of range, a `limit` out of range, a parameter given twice, a broken escape or
another parameter gets `400`. A search that runs past 200 ms gets `503`. No text breaks the index's
query syntax: each word is matched as a quoted term.

Tasks come first, in this order:

1. A task whose key is the text, in any case and spacing: `ENG-212`, `eng212` and `eng 212` all
   name `linear:ENG-212`, and `owner/repo#212` names `github:owner/repo#212`.
2. For `#212` or `212`: each task whose key ends in that number after a `-` or `#`, then task 212.
3. Each task whose key starts with the text, when the text has 2 letters or digits or more.
4. The tasks the index ranks by bm25: every word, the last one as a prefix, so `invo` matches
   `invoices` while a person types. When no task holds every word, any word.

Newer tasks come first within each of the first three. Up to 5 abbots, then 5 open runbooks, then 5
workflows follow the tasks: each one whose id or name holds every word, in any case.

| Field | Value |
| ----- | ----- |
| `results` | The matches, best first |

Each result has `kind`, `title` and `href`, the web view address it opens. A `task` result also has:

| Field | Value |
| ----- | ----- |
| `task` | This machine's task number |
| `key` | Its key, such as `linear:ENG-212` |
| `state` | Its state |
| `at` | Its last change, or null |
| `passage` | Up to 16 words of its best matching field, as a list of `text` and `match`, where `match` is `true` for a matched word. Empty when only its key matched. It is data: render it as text, never as HTML |
| `turn` | Its [turn](#turn) |

An `abbot`, `runbook` or `workflow` result has `id`: the abbot's id, the runbook's key or the
workflow's name. The index holds nothing [Task in detail](#task-in-detail) does not show:
[search.md](../daemon/search.md#keyword-search) lists what it reads.

## Journals

The web view's [Journals panel](../../DESIGN.md#journals-panel) reads these four endpoints. They only
read: any other method than `GET` gets `405`, and nothing changes.

`/api/journals` returns `journals`, newest write first. Each one has:

| Field | Meaning |
| ----- | ------- |
| `trigger` | The trigger's name |
| `entries`, `documents` | How many of each its journal holds |
| `bytes` | The bytes its entries and documents hold, as the 8 MB check counts them |
| `limit` | The most bytes a journal holds: 8,388,608 |
| `written` | The time of its last write |
| `summary` | Its newest entry's summary: the body's `summary` string, else its first non-blank line. `null` with no entry |
| `keep` | The trigger's [`keep`](triggers.md) as the log carries it: a count, or seconds such as `"7776000s"`. `null` for a trigger the factory no longer has |
| `reads` | The other triggers whose journals its runs read |

`/api/journals/{trigger}` returns `trigger`, `kinds` (each kind its entries use, sorted), `entries`
and `next`. `entries` holds up to 50 entries, newest first, each with `id`, `kind`, `body`, `task`
(empty for a person's import), `runner`, `written`, `seq` (its place in the log, the same on every
machine, or `null` while the log has yet to carry it back) and `task_id`: the number of this runner's
newest task with that key, or `null`. `kind=KIND` keeps the entries of that kind. This runner's own entries that the log has yet
to carry back come first, then the applied ones. `next` is the `before` of the next page, or `null`
on the last one: a log position, or a negative number while the pages still list this runner's own
entries.

`/api/journals/{trigger}/documents` returns `trigger` and `documents`, by name, each with `name`,
`bytes`, `task`, `runner`, `written` and `task_id`. `/api/journals/{trigger}/documents/{name}`
returns `trigger`, `name` and `body`, or `404` when the journal has no such document. Percent-encode
a `/` in a trigger or document name.

## Abbots

The web view's abbot page reads `/api/abbots/{id}`, where `id` is the abbot's file name
([abbots.md](abbots.md)). It returns `404` for an id the factory has no abbot for. The Abbots page
and the rail read `/api/abbots`, which returns `abbots`, each abbot's panel by id, read against one
desk and one caps ledger, and `revision`. Its fields:

| Field | Meaning |
| ----- | ------- |
| `id`, `name`, `description`, `lane`, `agent` | As the abbot's file sets them |
| `avatar` | `/api/abbots/{id}/avatar` when the abbot has a valid avatar, else `null` |
| `needs` | The open asks and stopped tasks of its items, oldest first, as [Desk](#desk) items of kind `ask`, `blocked`, `failed` or `prompt` |
| `closed` | Its items done or dropped in the last 7 days, newest first, at most 5, as [Tasks](#tasks) rows |
| `closed_count` | How many items it closed in the last 7 days |
| `automations` | Each trigger it owns, in the file's order |
| `state` | `paused` while its breaker holds it, `capped` past its `day`, `awake` while a wake runs, `retired` once a person retired it, else `asleep`. See `from` for a view-only machine |
| `breaker` | The breaker's ask that waits on a person, as `{ask, task}`, else `null`. It is `null` once the ask is answered, even while `stay paused until` holds the abbot |
| `spend` | What its caps count, in dollars: `today` since the budget day started, `hour` over the last 60 minutes, `day` and `burn` as its caps in dollars or `null`, `rate` the dollars per point of the seven-day window or `null`, `workers` its workers running, and `unpriced` true when a percent cap is set and no rate prices it. See [abbots.md](abbots.md#caps) |
| `state_since` | When its state started, as a stored moment: when its breaker tripped, its wake started, a person retired it, or, asleep, its last wake ended. `null` when capped, when it never woke, while a wake has not ended, such as one that waits on an ask |
| `state_until` | When its state ends by itself: the next budget day when `capped`, the time `stay paused until` names when `paused`, else `null` |
| `workers` | Its tasks with trigger `cli`: those not ended first, then those ended in the last 24 hours, newest first, at most 10. Each is `{id, key, title, workflow, state, since, cost}` |
| `wakes` | Its other tasks, newest first by their first run's start, at most 10. Each is `{id, key, at, state, trigger, source, what, verdict, cost}`: `source` is its trigger's source, `message` for a person's message, or `null` for a trigger it does not own; `what` is its title; `verdict` is the outcome its triage entry left in the journal, else `null` |
| `journal` | Its journal's name, `abbot-<id>`, which every wake writes |
| `from` | `null` when `state`, `state_since`, `state_until`, `breaker`, `spend`, `workers` and `wakes` are this machine's own. Else `{runner, at}`: they come from the newest [status post](events.md#prioryabbotstatus) of the runner whose wakes are newest, read there at `at`. A worker's or wake's `id` is then `<runner>:<key>`, and the breaker's `ask` is `<runner>:<ask>`. A view-only machine that holds no post yet serves all seven as `null`, and so does `from` |
| `projects` | Each of its projects, by key: `{key, name, goal, source, workers, next_wake, journal, progress, next, plan_text}`. `source` is `{linear}` or `{label}`; `workers` is `{running, max}`, its workers that run or sleep and its cap, with `running` `null` on a view-only machine; `next_wake` is when its daily wake fires next; `journal` is `abbot-<id>.<key>`. From its `plan` document, `progress` is `{done, planned}` and `next` its first 3 issues not done, each `{id, title, waits}`; a plan that is no issue list gives `progress` `null`, `next` `[]` and its text in `plan_text`. See [abbots.md](abbots.md#projects) |

Each `cost` is in dollars, priced as the `task` spend cap prices a task: its recorded model steps and calls, and the step an active task is at. `spend` and `state` come from the same caps ledger the daemon holds new wakes and workers with.

An item of an abbot is a task with the label `abbot=<id>`. Each automation has:

| Field | Meaning |
| ----- | ------- |
| `trigger`, `source`, `on`, `workflow` | As the trigger's file sets them |
| `when` | When it fires, in words: `Weekdays at 07:00` for a schedule, `on github issues.labeled` for another source |
| `next` | A schedule's next firing, as `priory schedules` prints it, else `null` |
| `held` | Whether the trigger's `hold` holds each task it starts |
| `paused` | Whether the factory is paused |
| `journal` | Whether the trigger's journal holds an entry or a document |

`priory abbots --json` prints `abbots`, a list of these objects, with `needs` as a count.

`/api/abbots/{id}/avatar` returns the avatar's bytes with `Content-Type: image/png` or
`image/svg+xml`, `X-Content-Type-Options: nosniff` and `Content-Security-Policy: default-src
'none'; style-src 'unsafe-inline'; sandbox`, so an SVG runs no script, even opened alone. It
returns `404` when the abbot has no avatar, or when the file grew past 64 KB after `priory check`.

### Abbot order

The rail and the phone's factory menu draw the abbots in the order the person saved, so every device
shows the same order. The state database keeps one list of ids for `me`.

| Endpoint | Body | Answer |
| -------- | ---- | ------ |
| `GET /api/abbots/order` | | `{"order": [ids]}`: the saved ids the factory still has, in their order, or `[]` |
| `POST /api/abbots/order` | `{"order": [ids]}`, a list of abbot ids | `{"ok": "me saved the abbots' order"}`. It drops ids the factory has no abbot for and repeats, then replaces the saved list. A body that is not a list of strings, or has another field, gets `400` |

The write goes through the daemon, as every write does: with none listening it gets `503`. A
[view-only daemon](../daemon/runners.md#a-machine-that-only-views) takes it too, and keeps its own
order. The view sorts the abbots by the list and puts each abbot the
list lacks after them, in factory order.

## Views

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `factory` | string | The factory's name |
| `views` | object | Each view by name: the views Priory ships, each replaced by the factory's view of the same name, then the factory's other views. Each is the file's tree as JSON, such as `{ "layout": { "tabs": [{ "panel": "desk" }] } }`. See [views.md](views.md) |
| `abbots` | list | Each abbot as `id`, `name` and `avatar`, the path of its avatar or `null`, by id. The rail and the phone's factory menu list one item each. See [Abbots](#abbots) |

The server reads the views when it starts and on each [reload](../daemon/reload.md). `priory views [DIR] --json` prints the same object from
the factory's files, with no server running.

## Links

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `links` | array of objects | The factory's [autolinks](factory.md#links), in the order a view applies them: each `pattern`, a regex, and `url`, its URL template with `$1`-style groups and `{repo}` |

```json
{ "links": [{ "pattern": "\\B#(\\d+)\\b", "url": "https://github.com/{repo}/issues/$1" }] }
```

The server reads the links when it starts and on each [reload](../daemon/reload.md), so an edit of
`[links]` shows within a few seconds. `priory links [DIR]` without `--json` prints them as
`pattern` and `url` columns.

## Flows

The same object as `priory check --explain --json` (see
[workflows.md](workflows.md#irreversible-steps-and-their-gates)), with `workflows` added for the
web view's Flows panel. The server reads the factory when it starts and on each
[reload](../daemon/reload.md), and the state on each request.
`priory flows [DIR] --json` prints the same object.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `irreversible` | array of objects | Each irreversible step: `workflow`, `step`, `approved_by` (the human steps that approve it), `autonomous` (its reason, or `null`) and `risk_estimate`: the ask's [`risk_estimate`](#asks) with `caught`, the tasks a person stopped at the step's gate, or `null` when the state cannot be read |
| `paths` | array of objects | Each path from `start` to an irreversible step that follows no `human` edge: `workflow` and `path`, an array of step ids |
| `tools` | array of objects | Each guarded call an agent can make with no human decision: `agent`, `guard`, `workflow` and `why` |
| `proofs` | array of objects | Each outcome the daemon verifies before it accepts it: `workflow`, `step`, `outcome` and `proof` |
| `workflows` | array of objects | Each workflow by name: `name`, `start` and `steps` |
| `kit` | string or `null` | The kit folder whose skills `skills` includes: `priory flows --kit KIT`'s `KIT`. `null` from the server and without `--kit` |

A step has `id`, `decides`, `effect`, `kind`, `edges` and, when the step sets them, `agent`,
`options`, `approves` and `autonomous`, and, on an irreversible step, `approved_by`: the human steps
that approve it, as in `irreversible`. A step with an `agent` also has `skills`: the skills its runs
get, in name order, each with `name` and `source`, `factory` or `kit`, or `null` for a name no loaded
source holds. The list is the step's `skills`, else its agent's, else every skill (see
[skills.md](../daemon/skills.md#skills-per-agent)). With `kit` `null` in a factory with `[kit]`, a
`null` source may be the kit's, and a step without a list shows only the factory's skills. `kind` is how a drawing shows the step:

| `kind` | The step |
| ------ | -------- |
| `read` | has effect `read` |
| `reversible` | has effect `reversible` |
| `irreversible` | has effect `irreversible` |
| `ask` | is a human step with no `approves` |
| `answer` | is a human step that `approves` a step |
| `verdict` | has effect `none` and is not a human step |

Each of a step's `edges`, in outcome order, has `outcome`, `to` (a step id, `done` or `stop`) and
`by`: `code`, `model`, `human` or `asleep`.

```json
{
  "irreversible": [{ "workflow": "implement", "step": "open-pr", "approved_by": ["approve-pr"], "autonomous": null, "risk_estimate": null }],
  "paths": [],
  "tools": [],
  "proofs": [],
  "workflows": [{
    "name": "implement",
    "start": "open-pr",
    "steps": [{
      "id": "open-pr", "decides": "code", "effect": "irreversible", "kind": "irreversible", "approved_by": ["approve-pr"],
      "edges": [{ "outcome": "opened", "to": "done", "by": "code" }, { "outcome": "failed", "to": "stop", "by": "code" }]
    }]
  }]
}
```

## Web view files

With `web = true`, the server sends these without the token:

| Path | Type |
| ---- | ---- |
| `/boot.js`, `/app.js`, `/md-worker.js`, the worker that parses long markdown, `/chart.<hash>.js`, which draws charts, under the first 12 hex digits of the SHA-256 of its bytes, so chart.js under any other name is a 404 | `text/javascript; charset=utf-8` |
| `/app.css`, `/tokens/structure.css`, `/tokens/themes.css` | `text/css; charset=utf-8` |
| `/fonts/<file>.woff2` | `font/woff2` |
| `/sw.js`, the service worker | `text/javascript; charset=utf-8` |
| `/licenses.txt`, the license text of each package that `/app.js`, `/md-worker.js` and `/chart.<hash>.js` bundle, of the Lucide icons they inline and of each font the server serves | `text/plain; charset=utf-8` |
| `/manifest.webmanifest` | `application/manifest+json` |
| `/favicon.ico`, `/favicon.svg`, `/apple-touch-icon.png`, `/icon-192.png`, `/icon-512.png`, `/icon-maskable-192.png`, `/icon-maskable-512.png` | the image's type |
| any other path outside `/hooks`, such as `/`, `/asks/42` or `/batches/4` | the page, `text/html; charset=utf-8` |

An unknown file under `/fonts/` or `/tokens/`, or at the top level with a `.` in its name, such as
`/nothing.js`, gets `404`.

Every file carries `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src
'self'; font-src 'self'; img-src 'self' blob:; connect-src 'self'; manifest-src 'self'; worker-src
'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`, `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`. The
page loads nothing from another host. `blob:` admits the object URLs the page makes from the
avatars it reads with its token.

A file goes out compressed only to a browser whose `Accept-Encoding` takes `br`, or `*`, with a `q`
above 0:

| Header | On a web view file |
| ------ | ------------------ |
| `Content-Encoding` | `br` for `/app.js`, `/md-worker.js`, `/chart.<hash>.js`, `/sw.js`, `/licenses.txt`, `/app.css` and both `/tokens/` files, to a browser that takes Brotli. Absent otherwise, and on every other file. `build.rs` compresses them at build time |
| `Vary` | `Accept-Encoding` on each file that has a Brotli form, whichever form goes out |
| `ETag` | The first 16 hex digits of the SHA-256 of the file's plain bytes, quoted. The Brotli form's tag adds `-br` inside the quotes |
| `Cache-Control` | `no-cache`: the browser keeps the file and asks again before each use. Every reply under `/api` carries `no-store` |
| `Content-Length` | The length of the body sent, compressed or not. A `304` carries none |

A request whose `If-None-Match` names the tag of the form it would get, or `*`, gets `304` with
that tag and no body. The server sends no ranges: a `Range` header gets the whole file with `200`.

## Notifications

[serve.md](../daemon/serve.md#notifications) explains when the daemon sends a notification.

`GET /api/push/key` returns `{"key": "<base64url>"}`: the uncompressed P-256 public key, 65 bytes,
that a browser passes to `PushManager.subscribe` as `applicationServerKey`. Before a daemon made the
key pair, it returns `503`. A full daemon and a view-only daemon each make their own pair.

`POST /api/push/subscribe` stores the browser's subscription, or replaces the keys of one with the
same `endpoint`. The daemon refuses it with `422` when:

- `endpoint` is not an `https://` URL, with no port and no user info, on one of the push
  services browsers use: `push.apple.com`, `fcm.googleapis.com`, `push.services.mozilla.com` or
  `notify.windows.com`, or a name under one of them;
- `keys.p256dh` is not a base64url P-256 public key, or `keys.auth` is not a base64url 16 byte
  secret;
- 20 other subscriptions exist.

`POST /api/push/unsubscribe` drops the subscription with that `endpoint`, and answers `200` even
when none had it, with `{"ok": "unsubscribed"}`.

`kinds` turns kinds of notification on or off for that subscription. It adds to the stored choice,
and a kind no one turned on or off takes its default. Without `kinds`, a known `endpoint`
keeps its choice. The reply is `{"ok": "subscribed", "kinds": {...}}`, with every kind and whether the subscription
gets it:

| Kind | Default | Notifies for |
| ---- | ------- | ------------ |
| `ask` | on | a new ask, and an ask asked again |
| `stopped` | on | a task that turns `blocked` or `failed`, and an answer whose delivery failed |
| `intake` | on | a report the intake posts when a poll fails |
| `uncertain` | on | a prompt or an answer's command that turns `uncertain` |
| `cap` | on | a `day` or `week` spend cap reached |
| `landed` | off | a merge that landed wrong |
| `stall` | off | a queue stall whose desk row turned an alarm, after 5 minutes |
| `jam` | on | a queue jam, once its head waited `[queue] jam_after`; on a diocese, another runner's jam too |

Each notification is a Web Push message encrypted as RFC 8291 says (`Content-Encoding:
aes128gcm`), signed with VAPID (RFC 8292), with `TTL: 86400` and `Urgency: high`. Its plaintext is
JSON with three fields and nothing else:

| Field | For a new ask | For an alarm |
| ----- | ------------- | ------------ |
| `id` | `<queued>/<row>`: when the daemon queued the notification and its row, so a service worker drops a copy | as for an ask |
| `title` | the ask's title, cut to 120 characters; without one, `task <key> asks at <step>`, or `ask <name>` for an outside ask | `task <key> <state>`, such as `task gh:o/r#42 blocked`; for a spend cap reached, the desk's line for it, cut to 120 characters; for a stall, `the queue is stalled: short of <resource>`; for a jam, `the queue is jammed: task <id> waits for <resource>`, with `on <runner>` after `queue` for another runner's jam; for a failed delivery, `an answer did not reach its session` |
| `url` | `/asks/<id>`, with the ask's `id` as `/api/asks` lists it: an outside ask's or the daemon's ask's name, else its number | `/tasks/<id>`, with the task's `id` as `/api/tasks` lists it, `/` for a spend cap or a report, `/work?group=room` for a stall or a jam, or `/asks/<name>` for a failed delivery |

## Report

The report a workflow wrote, in the shape of `docs/schemas/report.json`, with two more fields. See
[reports.md](../daemon/reports.md).

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `task` | integer or string | The task that wrote it: its number, or `<runner>:<number>` for another runner's report |
| `runner`, `key` | string | Only on another runner's report: that runner, and the task's key |
| `cut` | integer | Only on another runner's report over 512 KB, too big for the log: its size in bytes. Its `sections` are then empty, and only its runner shows them |
| `revision` | integer | Raised by each write, pick and comment verb; `priory report pick --expected` and `priory report comment --expected` take it |
| `date`, `since`, `greeting` | string | As written |
| `sections` | array | In the order written. Each row's `comments` holds its threads, as [reports.md](../daemon/reports.md#comment-on-a-row) shows |
| `links` | array, absent | The report's [links](tools.md#links), each `title`, `url` and `kind`. Absent when it has none |

## Another view host

A second view host (R8.6), such as the GitHub extension, reads and acts through the same surface
as the web view:

- JSON: `priory desk`, `asks`, `tasks`, `queue`, `schedules` and `report show` take `--json`, and
  this page lists each field.
- HTTP: `priory serve` serves the same JSON, and [`/api/events`](#apievents) waits for a change
  (R8.5).
- Writes: only Priory's verbs, each with the revision the person read, so a changed question
  refuses the answer (R6.3). See [Writes](#writes).
- Snooze: `priory snooze` and the snooze fields; see [desk.md](../daemon/desk.md#snooze).
- Visits: `priory seen` stores a visit; see [desk.md](../daemon/desk.md#visits-and-changed-marks).
- Up next: each schedule's [next firing](../intake/schedule.md#next-firing), in `priory queue
  --json`.
- Queue: each row's `title`, the factory's `bands`, and `--expected` on `move`, `hold`, `release`
  and `cancel`; see [Queue](#queue) and [runs.md](../daemon/runs.md#queue).
- Reports, picks and comments on rows: [reports.md](../daemon/reports.md).
- Ask fields: `what_waits`, `next_action`, `title` and a Markdown `text`, in
  [tools.md](tools.md#askquestion-options-recommendation-tradeoff-confidence-rationale-review-title-text-whatwaits-nextaction-command-links).
- Ask history: each ask's `revisions` and `refused` answers, in `priory asks --json`.
- Task detail: `priory task ID --json` prints a task's `brief`, `plan`, `pull_request` and runs.

A host treats agent text in these fields as untrusted, and renders it as text or sanitized
Markdown. It opens a link only when its `url` is `https:`, checked again, in a new tab with
`rel="noopener noreferrer"`, and never embeds or fetches it. It draws with the tokens in `design/tokens/` and keeps DESIGN.md's structure, state words
and copy. It lives in its own folder under `adapters/`, outside the Cargo workspace.
