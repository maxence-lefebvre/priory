# Serve

Priory serves the factory's state over HTTP, as JSON under `/api`, for the web view and other
adapters. The server reads the state, and changes it only by sending the daemon the same lines as
the CLI, as [Writes](#writes) explains. The keys are under
[`[serve]`](../reference/factory.md#serve), and the endpoints in
[serve.md](../reference/serve.md).

## Where it runs

With a `[serve]` table in `factory.toml`, `priory daemon` starts the server next to its own loop.
Without one, nothing listens. `priory daemon --once` never serves.

`priory serve` runs the same server on its own, until it is killed:

```sh
priory serve [DIR] [--listen ADDR]
```

`DIR` is the factory folder, `.` by default. It needs a `[serve]` table. `--listen` replaces
`listen` for this run and follows the same loopback rule. Run it while no daemon serves, or give it
another port. Once it listens, it prints `priory: serving on http://ADDR` to stderr; with port `0`,
`ADDR` names the port the system chose.

Each server thread opens its own read-only connection to `PRIORY_DB`, so a request never waits on
the daemon's loop. The server never creates or migrates the state file: `priory serve` refuses to
start until a `priory daemon` of the same version has opened it once.

## The token

Every request under `/api` needs `Authorization: Bearer <token>`; a webhook delivery and the web
view's files do not. The token is the value of the environment variable that `token_env` names,
`PRIORY_TOKEN` by default. When that variable is unset or empty, `priory serve` and `priory daemon`
refuse to start: the server never runs open. An `/api` request without the token gets `401`. The
server compares the token in a time that does not depend on how much of it matches,
and never logs it.

Generate a token once and keep it in the services' environment file, not in the factory:

```sh
echo "PRIORY_TOKEN=$(openssl rand -hex 32)" >> ~/.config/priory/env
```

## Writes

These endpoints change the state, among others: answer an ask, dismiss one, snooze a desk item, add
a task, resume, revive, cancel, release or say to a task, and add a to-do or mark one done.
[serve.md](../reference/serve.md#writes) lists every one. Each is the twin of a CLI
verb: `priory answer`, `priory dismiss`, `priory snooze`, `priory add`, `priory resume`, `priory
revive`, `priory cancel`, `priory release`, `priory say`, `priory todo add` and `priory todo done`. All but the add build the same line
the verb builds and sends it to the daemon on its socket, so the daemon applies it in the same
transaction, with the same checks and the same refusals. The server thread never opens the state
for writing. An add goes to the daemon on its socket too, but the daemon publishes it on the bus as
`priory add` does, then takes in one pass of the log (see [the daemon](README.md)). The reply names
the new task when that pass reached its request. The daemon publishes what it queued, such as a
runner's claim, only when the pass read the log to its end, and otherwise after a later pass that
does. An add is not one transaction: a failure between the two messages leaves only the source event. [serve.md](../reference/serve.md#writes) lists the
bodies and status codes.

`POST /api/tasks/{id}/move` sets a task's band and its place in the band, as `priory move
--expected` does. The verb writes the state file itself, but the endpoint sends the daemon a line,
which applies the same move in one transaction after it checks the revision. The web view's Queue
panel sends it from each waiting row's Move menu.

`POST /api/seen` records a visit to the desk, as `priory seen --at` does. The verb writes the state
file itself, but the endpoint sends the daemon a line too, so the server thread keeps the state
read-only. Without a daemon, the visit gets `503` and the desk shows the same events next time.

A write carries the revision of the ask the client showed, as `priory answer --revision` does. The
first answer to that revision stands. When the daemon refuses, the server reads the ask again: a
revision that moved, or an ask that closed, gets `409` with the ask, so a view can redraw it and
keep the person's draft. An applied answer or dismiss comes back with the stored ask.

An answer or a dismiss may carry a `call`, an id the client makes once per press and sends again
with each resend. The daemon stores it in the transaction that applies the write, and answers a
resend with the first reply for 7 days, so a lost reply never answers twice.

The daemon applies a person's answers, dismisses and desk actions (cancel, hold, release, resume,
revive and say) between two phases of a tick, between two messages of the log and between two task
starts, in the order they arrived and ahead of the other lines on its socket. So a cancel sent before
an answer still applies first. A single step, such as a `git fetch`, is not cut. A runner applies
none while it reads the log, since a task may have moved.

A cancel may carry the state's revision the client showed, as `priory
cancel --expected` does: a newer state gets `409`, and nothing is dropped.

`priory serve` without a daemon has no socket to send to: its writes get `503`, and its reads keep
working.

A browser cannot be made to write from another site. The token travels only in the `Authorization`
header, never in a cookie, so a form or script on another page has nothing to send: the browser
attaches no credential by itself, and the server answers no CORS preflight that would let a page
set the header. The server also refuses a `POST` whose `Origin` names another host with `403`.
That check alone does not stop DNS rebinding, where a hostile name resolves to this machine and its
origin then matches `Host`. The token still stops it: the web view keeps the token in the local
storage of its own origin, which a rebound page cannot read. Keep it that way: never add cookie
auth.

A browser extension's page writes from its own origin, such as `chrome-extension://<id>`, which
never matches `Host`. `[serve] extension_origins` lists the extension origins that may write
anyway, each exactly. A web page cannot send another origin's `Origin`, so the list keeps the
rule's point, and the token still guards every call. The extension reaches the server with a host
permission instead of CORS, so the server still answers no preflight.
[The GitHub extension](../adapters/github.md) is the extension that needs it.

## Beyond this machine

`listen` must be a loopback address, such as `127.0.0.1` or `::1`, unless `[serve]` sets
`public = true`. `priory check` refuses any other address without it. Exposing the state to a
network is the factory owner's choice for each machine. The server speaks plain HTTP: put it behind
a TLS proxy before it leaves the machine.

A phone needs that proxy for more than privacy. A browser offers a service worker and Web Push only
on a secure origin: `https://`, or `localhost` on the machine itself. On a tailnet,
`tailscale serve` is such a proxy. It gives the machine an `https://<machine>.<tailnet>.ts.net`
address with a certificate, accepts connections from the tailnet only, and forwards them to
`127.0.0.1`. The daemon keeps listening on loopback, with no `public = true`.
[How to use the web view](../using-the-web-view.md) has the steps. The server
compares `Origin` with `Host` and not the scheme, so the proxy, which keeps `Host`, passes the
Origin rule.

## Waiting for a change

The state carries a revision, a number that every committed change to the tasks, asks, runs, waits,
holds, inbox, reports, snoozes and the pause raises. SQLite triggers raise it in the same transaction
as the change, so no write path can miss it. Each listing carries the revision it read, read in one
transaction with its data.

A view keeps the revision of its last read and waits for the next one instead of polling:

- Over HTTP, `GET /api/events?since=REV` answers at once when the state's revision differs from
  `REV`. Otherwise it holds the request until a change, or for 25 seconds, and answers with the
  revision either way. The view reads its listings again when the revision changed.
- From the CLI, `priory wait --since REV [--timeout D]` does the same and prints the revision.

Each read costs what the listings hold, so `/api/asks`, `/api/tasks` and `/api/runs` keep to the
open rows and those closed in the last 7 days, and say how many they left out. The web view asks for every row
with `?all=1` only once the person scrolls to the older ones, or opens an older ask by its URL.

The server holds at most 128 such requests at once, each on its connection's own thread, so they
hold no worker. One more that would wait gets `503` with `Retry-After: 1`; one whose answer is ready
gets it at once.

Clients share the listing reads. Requests for one path wait for the same computation, and a request
takes a body that was computed after it arrived, or one at the current revision that is at most 2
seconds old. So a disk or clock change that moves no revision shows within 2 seconds.

A listing carries an `ETag` of its content without the revision, and the revision in
`Priory-Revision`. A client that sends the tag back in `If-None-Match` gets `304` with no body when
only other rows changed, and takes the new revision from the header.

The revision changes with what is stored, and the daemon raises it for two changes the clock makes:
a snoozed item coming back at its `snoozed_until`, and an ended task leaving the queue's `ended`
list after a day. Each shows at the daemon's next tick while it runs. Two things still change a
listing without a new revision: a closed ask or task leaves the default `/api/asks` or `/api/tasks`
after 7 days, and a desk item for a worktree follows the disk. A view that shows them re-reads at
those times as well.

The wait answers at once when the revision differs from `REV`, lower included, so a client that
kept a revision from a replaced state file does not hang.

## Limits

| Limit | Value | Past it |
| ----- | ----- | ------- |
| Request head: request line and headers | 8 KiB, 32 headers | `431` |
| Request body | none on a `GET`; 16 KiB on a write; 1 MiB on `POST /hooks/github`, `/hooks/linear`, `/hooks/sentry`, `/hooks/honeycomb`, `/hooks/intercom`, `/hooks/cloudwatch` and `/hooks/figma` | `413` |
| Time to send the first byte of the request | 1 second | `408` |
| Time to send the whole request, head and body | 5 seconds | `408` |
| Time for the whole reply to go out | 5 seconds | The connection closes |
| Connections read or written at once | 256 | The connection closes unanswered |
| Writes handled at once | 8 | Others wait for a worker, with their connection open |
| Listings computed at once | 2 | The same |
| Other requests handled at once | 6 | The same |
| Time a request waits for a worker | 10 seconds | `503` with `Retry-After: 1` |
| `/api/events` requests held at once | 128 | `503` |
| Run screens read at once | 2 | `503` |
| Time for tmux to show a run screen | 2 seconds | `404` |

Each connection carries one request and closes after the reply. One thread accepts connections,
and each connection reads its request and writes its reply on a thread of its own. Only a request
read in full reaches a worker. Writes, listings and the other requests each have their own workers,
so an answer never waits for a read. So a client that sends slowly, or
reads its reply slowly, holds its own connection for at most 5 seconds each way and never a worker.
Without the token, past those 256 connections a flood still shuts out other clients until its
connections time out: the limit bounds memory, not a determined attacker.

## A run's screen

`GET /api/runs/{id}/screen` sends what a live run's agent shows, so a person can watch it from a
phone. The server finds the pane that carries the run's tag, as `priory attach` does, and reads
that pane by its id, never the session's active pane. It sends the text with tmux's SGR colour
codes, which the web view draws in eight terminal colours, and drops tmux's hyperlink codes. With
`?history=N` it also sends up to 2,000 rows of scrollback above the screen; the agent's transcript,
not its scrollback, stays the record of what it did. tmux
finds its server from `TMUX` and `TMUX_TMPDIR`, so a `priory serve` run on its own needs the
daemon's values. Without them each screen gets `404`.

An agent can print a secret, and the screen goes to every device that holds the token. So, before
it answers, the server replaces with `[redacted]`:

- the token it loaded, and the values of the variables the factory reads secrets from, defaults
  included: the GitHub and Linear webhook secrets, the Sentry Client Secret, the Honeycomb Shared Secret, the Intercom client secret, the CloudWatch API key value, the Figma webhook passcode, the Slack app token, the Postgres log URL and
  its password, and each header value of `[telemetry] headers_env`, each also percent-decoded;
  then each variable that `[serve] redact_env` lists. A value under 8 bytes is skipped, since it
  would match ordinary text.
- strings shaped like a secret: GitHub tokens (`ghp_`, `gho_`, `ghs_`, `ghu_`, `ghr_`,
  `github_pat_`), Anthropic and OpenAI keys (`sk-`), AWS access keys (`AKIA`), Slack tokens
  (`xoxa-`, `xoxb-`, `xoxp-`, `xoxr-`, `xapp-`), Linear keys (`lin_api_`) and PEM private keys,
  even one cut off at the bottom row. A key whose start lies above the first row sent hides every
  row down to its end.

The server looks for secrets in the text without its colour codes, so a code inside a secret does
not split it; a code that sat inside a hidden secret moves after `[redacted]`. A replacement can
join its neighbours into a secret again, so the server repeats until no secret shows. When one still shows after 8 passes, it sends no screen. Like every reply, a screen carries
`Cache-Control: no-store`, and the server writes no screen to its log or the trace.

A row exactly as wide as the pane wrapped onto the next one, so the server also looks for secrets
with that row joined to the next, and a secret that wraps is hidden whole. Rows stay rows.

Redaction is best effort: a secret the application itself broke across two rows, a wrapped row
that holds wide characters, a token in another shape or a password in plain words gets through. Whoever holds the token may read what the agent's screen
shows. A factory that does not want that sets [`[serve] terminal = "off"`](../reference/factory.md#serve).

tmux can hang. So each screen has its own 2 second deadline, and at most 2 are read at once,
which leaves workers for other requests however tmux behaves. A live run's screen that tmux did
not give in time, or that holds a secret redaction cannot hide, gets `503`, so the page asks again.
Only a run that ended or does not exist gets `404`, and the page stops asking.

## A run's keyboard

With [`[serve] terminal = "type"`](../reference/factory.md#serve), a person can type into a live
run's pane from the web view: answer a menu or a harness dialog, or press Escape or `C-c` to
interrupt a turn. Say stays the way to send words, since it waits for the run to be idle. Keys go
in now, whatever the agent is doing. Under `"watch"`, the default, and `"off"`, every
[keyboard endpoint](../reference/serve.md#keyboard) gets `404`, and `priory attach` stays the way
to type.

- **A grant.** `POST /api/runs/{id}/keyboard` stores a grant of the run's keyboard for 15 minutes,
  with a label, the first 64 bytes of the `User-Agent`, and appends `factory.terminal.taken`. The
  server makes a 128-bit secret and sends it to that page only; the daemon, its socket and the
  state see only its hash. A grant ends at its end, when its run ends, on
  `/keyboard/return`, on a new grant for the run, and once the daemon's factory no longer says
  `"type"`. Each end appends `factory.terminal.returned` with why. A grant survives a restart.
  A run carried into the next step of the same agent keeps its pane, so its grant moves to the new
  run. The page keeps holding it, and a request to either run's id reaches it.
- **Keys.** `POST /api/runs/{id}/keys` sends one text or one key from a fixed list. Text is pasted
  through `load-buffer` from stdin and a bracketed `paste-buffer`, without Enter, so no part of it
  is an argument tmux could read as a key or a command. A key goes through `send-keys` by its
  name. The target is always the pane the daemon resolves from the run's tag. The daemon stores the
  request before it sends and its outcome after, with one `factory.terminal.keys` record that holds
  the kind of input and the text's length, never the text. A repeated request id gets the first
  outcome. A request a crash cut before its outcome becomes `uncertain` when the daemon starts, and
  is never sent again.
- **The outbox waits.** While a grant is open, the outbox types nothing into that run, and `say`
  queues as usual. The Enter of a prompt pasted before the grant waits too. Once the grant ends,
  the outbox types at the run's next idle point. Text the person typed and did not submit still
  sits in the agent's input box then, so give the keyboard back with the box empty.

Keys from a person are not tool calls, so the tool guard never reads them. Claude Code's `!` bash
mode, a shell the pane fell back to, and slash commands such as `/permissions` all reach past it.
Taking the keyboard gives the device what `priory attach` gives a person at a shell on the runner.
The grant, its records and its 15 minute end make that visible; they do not make it safe. Any
token holder can take a grant.

## Webhooks

With [`[webhooks.github]`](../reference/factory.md#webhooksgithub), the server also takes signed
GitHub deliveries at `POST /hooks/github`, and with
[`[webhooks.linear]`](../reference/factory.md#webhookslinear) signed Linear deliveries at
`POST /hooks/linear`, with [`[webhooks.sentry]`](../reference/factory.md#webhookssentry) signed
Sentry deliveries at `POST /hooks/sentry`, with
[`[webhooks.honeycomb]`](../reference/factory.md#webhookshoneycomb) Honeycomb alerts that carry the
Shared Secret at `POST /hooks/honeycomb`, with
[`[webhooks.intercom]`](../reference/factory.md#webhooksintercom) signed Intercom notifications at
`POST /hooks/intercom`, with
[`[webhooks.cloudwatch]`](../reference/factory.md#webhookscloudwatch) CloudWatch alarm state changes
from EventBridge at `POST /hooks/cloudwatch`, and with
[`[webhooks.figma]`](../reference/factory.md#webhooksfigma) Figma comments that carry the passcode
at `POST /hooks/figma`, each with no token. A `HEAD` to a configured hook path gets `200` with no
check, since Intercom asks it before it saves a webhook URL. So anyone who can reach the server can
learn which hooks the factory configured, but not send to one: a `POST` still needs its signature,
token or passcode.
[webhooks.md](../intake/webhooks.md), [sentry.md](../intake/sentry.md),
[honeycomb.md](../intake/honeycomb.md), [intercom.md](../intake/intercom.md),
[cloudwatch.md](../intake/cloudwatch.md) and [figma.md](../intake/figma.md) explain them.

## The web view

With `web = true`, every `GET` outside `/api` and `/hooks` serves the web view: its page, scripts, styles, fonts
and icons, all built into the binary. They carry no state, so they need no token. The page asks
for the token once, keeps it in the browser's local storage, and sends it on every `/api` request;
a `401` brings the sign-in back. A strict Content-Security-Policy lets the page load only its own
files, and the page shows agent text as text. The view's layout comes from the factory's
[views](../reference/views.md). Its Add control reads the defaults from `GET /api/request` and queues the task through `POST /api/request`, as `priory add` does. Its Reports panel reads `GET /api/reports/latest`, or the report its older and newer arrows reached through `GET /api/reports` and `GET /api/reports/{task}`, and picks and comments through the [report writes](../reference/serve.md#writes), as the `priory report` verbs do. Its Flows panel reads `GET /api/flows` and draws each workflow top to bottom, with each edge styled by who decides it and the paths `priory check --explain` lists marked. Its Costs panel reads `GET /api/costs` and `GET /api/attention` each time the state changes while it is open. A task's page shows the terminal of its live run under its runs: it reads [`GET /api/runs/{id}/screen`](#a-runs-screen) every second while the pane is on screen and the page is shown, every 3 seconds after 10 unchanged screens, and at once when the state changes. It keeps one read in flight, stops when the page hides, and keeps the screen in memory only. The pane draws the screen's cursor. A new screen keeps the element of each row whose text and colours did not change, so a person's selection in those rows stays. Its Load earlier reads 500 more rows of scrollback a tap, up to 2,000, and its Type opens a line that says to the agent through [`POST /api/tasks/{id}/say`](../reference/serve.md#writes), as `priory say` does: typed once the run is idle, never as a slash command. Under `[serve] terminal = "type"`, the pane's menu offers "Take the keyboard", which confirms in a sheet, then shows a bar that pastes text without Enter and sends one key a tap through the [keyboard endpoints](../reference/serve.md#keyboard), until the person gives it back or the grant ends. The page keeps the grant's secret in memory only. The Terminal panel lists the running tasks, each linking to its page. With `web = false`, every path outside `/api` gets `404`.

The view is installable as an app. `manifest.webmanifest` names it and its icons, and the service
worker `/sw.js` keeps a copy of the page's own files, so the view starts with no connection. The
worker never stores an `/api` reply. The page keeps its last listings in local storage instead, and
paints them on an offline start under the "Reconnecting" strip with their age. Signing out of the
device clears them.

## Notifications

A browser can get a notification when an agent asks something or a task stops, with the page
closed. The person turns them on in the view's Settings, under Notifications, on each device. The
browser then subscribes with the daemon's public key, and the page sends the subscription to
`POST /api/push/subscribe`. Like every write, it needs the token, passes the Origin rule, and
reaches the daemon on its socket; the daemon stores it in the state. The page sends it again the
first time the Notifications screen opens after the page loads, so a daemon that lost it, such as
with a new state file, gets it back, and a subscription the daemon refuses is dropped from the
browser too.

The daemon makes its key pair once, in [Priory home](home.md#push-keys). A trigger in the state
queues a notification in the same transaction as the change, and only while a browser subscribes:

- for a new ask, from a step, an agent or outside, and for an ask asked again, such as an
  approval whose branch moved;
- for a task that turns `blocked` or `failed`, an alarm;
- for every other item the desk ranks as an alarm: a report the intake posts when a poll fails, a
  prompt that turned `uncertain`, an answer's command that turned `uncertain`, and a merge that
  [landed wrong](desk.md#the-next-thing);
- for a [queue stall](room.md), once it lasted 5 minutes, so a stall the sweep scripts end tells
  nobody;
- for a `day` or `week` [spend cap](spend.md#new-runs-wait) once its window reaches it, an alarm with
  the desk's line for the cap. The daemon queues it when it first finds the cap reached, and again
  only after the cap stopped being reached, such as on the next day.

Each browser chooses its kinds on the Notifications screen, so a phone can take asks only while a
desktop takes everything. [The reference](../reference/serve.md#notifications) lists them. A merge
that landed wrong and a stall are off until a person turns them on. The daemon stores what a person
turned on or off, not the whole list, so a kind added later takes its default. It reads the choice
before each send and each retry. The page and the service worker keep the choice on the device too.
The page sends it again when the daemon's differs, such as after a new state file. Each save sends
the whole kept choice. A refused save puts the old choice back. When the reply is lost, the daemon
may have stored the save, so the page keeps the new choice and hides the boxes as unconfirmed. The
next time it loads, the daemon and the device agree on that choice.

The daemon sends the queue one notification at a time. Before it sends one, it reads the item
again, and sends nothing when the ask closed, the task left that state, a cap is no longer
reached, a stall ended, or a person snoozed it.
A notification leaves the queue once every browser got it or the daemon gave up on that browser,
so a queue left by a stopped daemon goes out when the next one starts.

### Several runners

A view-only daemon, such as the diocese's, stores subscriptions too, and notifies them for each ask
another runner posts: once when the ask first reaches it open, and once for each new revision. A
post that keeps the revision, such as for a refused answer, sends nothing. Before it sends, it reads
the runner's last post again, and sends nothing when the ask closed, was asked again, or its runner
snoozed it. The notification opens `/asks/<runner>:<ask>` on the view-only daemon's own web view. It
cannot notify for another runner's alarms, such as a task that turns `blocked`, since it does not
read their states.

A runner mirrors other runners' asks too, and notifies for none of them: each runner notifies only
the browsers subscribed to it, for its own asks.

Subscribe on the diocese only. While the diocese serves the web view and a browser subscribes there,
its heartbeat says it sends ask notifications. Each runner that heard that heartbeat in the last 3
minutes sends none for its own asks, and logs each one it leaves to the diocese, so a browser
subscribed on both gets each ask once. A runner still sends its alarms to the browsers subscribed to
it. A runner decides when it sends, so an ask queued as the diocese stops or comes back within those
3 minutes can reach a browser twice, or not at all.

### Each notification

Each notification carries an id and the ask's title, or the task's key and step or state, and the path that
opens it, `/asks/<id>` or `/tasks/<id>`, with the same `id` the web view's lists link: an outside
ask opens by its name, such as `/asks/notify.test`, not by its row in the state file. Another alarm carries the desk's title for it, such as
`the intake fails to poll github on diocese` or `task cli:docs-1 prompt`, and its task's path, or `/` for an
intake report. A cap's alarm carries its line, such as `spend cap reached: factory spent $50.10 of
its day cap of $50.00; its new runs wait for the next day`, and `/`. It never carries the question, which can quote a result's
summary, nor a brief, plan, option, command or answer: the push service and the phone's lock screen
see only that line. The
payload is encrypted for the browser, so the push service cannot read it either.

The daemon posts to the push service with `curl`, as the OTLP exporter does, with HTTPS only and
the header lines in a file of its own, so the signed token does not show in the process list. A
push service that answers `404` or `410` has dropped the subscription, and the daemon removes it.
When `curl` fails, or the push service answers `429` or a `5xx`, the daemon tries that browser
again after 15 seconds, then after 1, 4 and 16 minutes, and gives up after those 5 tries. Each try
reads the item again first, like the first send. Later notifications go out while a retry waits.
Any other answer, such as `400` or `413`, is logged and not retried. Either way the desk still
shows the item. The daemon posts only
to the push services that browsers use, Apple's, Google's, Mozilla's and Microsoft's, so a
subscription cannot aim it at this machine or its network. A daemon that cannot make or read its
key logs it, sends no notification, and runs tasks as usual.

The daemon records each send to a browser in the state file before `curl` starts, as the outbox
records a prompt before it types it. So a daemon stopped mid-send never sends that notification to
that browser again: the push service may already hold it. The next daemon still sends it to the
browsers it never reached. A retry that waited because the push service answered `429` or a `5xx`,
or because `curl` could not resolve its host or connect to it (exit 6 or 7), goes out from the next
daemon too, since that service never took the notification. A retry that waited because `curl`
failed in any other way does not, since the request may have reached the service.

A retry after an answer that got lost can still send a notification twice. The service worker
keeps the ids of the last 50 notifications and shows a repeated id silently, in place of the first
one, so it never alerts twice. A browser that subscribed with `userVisibleOnly` must show something for every push, and
Safari drops a subscription that shows nothing, so the worker does not skip the copy. The id is the
time the notification was queued and its row in the queue, so a new state file, whose rows start
at 1 again, does not repeat an old id.

A push service can replace or expire a subscription, and the browser then fires
`pushsubscriptionchange` at the service worker. The worker subscribes again with the same key and
sends the new subscription, with the kinds the device keeps, to `POST /api/push/subscribe`. Once the
daemon stored it, the worker sends the old endpoint to `/api/push/unsubscribe`. It reads the token from a copy the page keeps in the browser's Cache
Storage for the worker, since a worker cannot read local storage. Signing out deletes that copy
and the kept kinds. Without it, the worker still subscribes again, and the page sends the new subscription the next
time the Notifications screen opens.

### Desktop notifications

With `[notify] desktop = true` in `factory.toml`, the daemon also runs `notify-send` on its own
machine, for a person at that desk who looks elsewhere. It is off by default. Each second it reads
the desk's `next` (see [desk.md](desk.md#the-next-thing)). When that item is an ask or an alarm the
daemon has not told yet, it runs `notify-send -- <title>`, with the same title as a Web Push
notification and nothing else. It runs the command with arguments, never through a shell. A snoozed
item never ranks, so it never notifies. Each item notifies once; the daemon keeps that record in
the state file's `notified` table, so a restarted daemon does not tell an item again. When `notify-send` is not on
`PATH`, the daemon logs it once and carries on.

On iPhone and iPad, only a view added to the Home Screen can subscribe, and it asks only after a
tap. The Notifications screen says so in Safari. Android and desktop browsers subscribe from a tab
or from the installed app.
