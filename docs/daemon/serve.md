# Serve

Priory serves the factory's state over HTTP, as JSON under `/api`, for the web view and other
adapters. The server reads the state, and changes it only by sending the daemon the same lines as
the CLI, as [Writes](#writes) explains. The keys are under
[`[serve]`](../reference/factory.md#serve), and the endpoints in
[serve.md](../reference/serve.md).

## Where it runs

With a `[serve]` table in `factory.toml`, `priory daemon` starts the server next to its own loop.
`priory daemon --once` never serves. `priory serve [DIR] [--listen ADDR]` runs the same server on
its own, while no daemon serves or on another port.

Each server thread opens its own read-only connection to the state, so a request never waits on
the daemon's loop. The server never creates or migrates the state file: `priory serve` refuses to
start until a `priory daemon` of the same version has opened it once.

## The token

Every request under `/api` needs `Authorization: Bearer <token>`. A webhook delivery and the web
view's files do not. The token is the value of the environment variable that `token_env` names,
`PRIORY_TOKEN` by default. When that variable is unset or empty, `priory serve` and `priory daemon`
refuse to start: the server never runs open. The server compares the token in a time that does not
depend on how much of it matches, and never logs it. Keep the token in the services' environment
file, not in the factory:

```sh
echo "PRIORY_TOKEN=$(openssl rand -hex 32)" >> ~/.config/priory/env
```

## Writes

Each write endpoint is the twin of a CLI verb, such as `priory answer`, `priory cancel` or
`priory say` ([serve-writes.md](../reference/serve-writes.md#writes) lists them). The server builds the line the
verb builds and sends it to the daemon on its socket, so the daemon applies it in one transaction,
with the same checks and refusals. The server thread never opens the state for writing, even for
`move` and `seen`, whose verbs write the state file themselves. `priory serve` without a daemon has
no socket to send to: its writes get `503`, and its reads keep working.

An add is the exception to one transaction. The daemon publishes it on the bus as `priory add`
does, then takes in one pass of the log (see [the daemon](overview.md)). The reply names the new task
when that pass reached its request. A failure between the two steps leaves only the source event.

A write carries the revision of the ask or the state the client showed, as `priory answer
--revision` and `priory cancel --expected` do. The first answer to that revision stands. A revision
that moved, or an ask that closed, gets `409` with the ask, so a view can redraw it and keep the
person's draft. An answer or a dismiss may also carry a `call`, an id the client makes once per
press. The daemon stores it in the transaction that applies the write, and answers a resend with
the first reply for 7 days, so a lost reply never answers twice.

The daemon applies a person's writes between two phases of a tick, between two events of the log
and between two task starts, in the order they arrived and ahead of the other lines on its socket.
These are answers, held answers and their withdraws, dismisses and desk actions, and the writes
that change only the state file: autopilot off, desk visits, report reads, snoozes, acks, report
picks and comments, plan comments, push and task subscriptions, to-dos, labels, batch edits and
moves. So a cancel sent before an
answer still applies first, and a write right after the daemon starts does not wait for its first
tick. A single step, such as a `git fetch`, is not cut. A runner applies none while it reads the
log, since a task may have moved. A new request and a line that types into a run wait for the end
of the tick.

A browser cannot be made to write from another site. The token travels only in the
`Authorization` header, never in a cookie, so a form or script on another page has nothing to
send, and the server answers no CORS preflight that would let a page set the header. The server
also refuses with `403` a `POST` whose `Origin` names another host. That check alone does not stop
DNS rebinding, where a hostile name resolves to this machine and its origin then matches `Host`.
The token still stops it: the web view keeps it in its own origin's local storage, which a rebound
page cannot read. So never add cookie auth.

A browser extension writes from its own origin, such as `chrome-extension://<id>`, which never
matches `Host`. `[serve] extension_origins` lists the extension origins that may write anyway. A
web page cannot send another origin's `Origin`, so the list keeps the rule's point.
[The GitHub extension](../adapters/github.md) needs it.

## Beyond this machine

`listen` must be a loopback address unless `[serve]` sets `public = true`, and `priory check`
refuses any other address without it. Exposing the state to a network is the factory owner's choice
for each runner. The server speaks plain HTTP: put it behind a TLS proxy before it leaves the
machine.

A phone needs that proxy for more than privacy: a browser offers a service worker and Web Push only
on `https://` or `localhost`. On a tailnet, `tailscale serve` is such a proxy, and the daemon keeps
listening on loopback. The server compares `Origin` with `Host` and not the scheme, so a proxy that
keeps `Host` passes the Origin rule. The proxy must pass `Content-Encoding`, `Vary` and `ETag` through as they
are, as `tailscale serve` does, since the server sends the web view's scripts and styles Brotli
compressed. [How to use the web view](../using-the-web-view.md) has the
steps.

## Waiting for a change

The state carries a revision, a number that every committed change to the tasks, asks, runs, waits,
holds, inbox, reports, snoozes and the pause raises. SQLite triggers raise it in the same
transaction as the change, so no write path can miss it. A run's own journal entry raises it too,
before the log carries the entry back, so an open page shows an abbot's note at once. Each listing carries the revision it read,
in one transaction with its data.

A view keeps the revision of its last read and waits for the next one instead of polling.
`GET /api/events?since=REV`, like `priory wait --since REV`, answers at once when the revision
differs from `REV`, lower included, so a client that kept a revision from a replaced state file does
not hang. Otherwise it holds the request until a change, or for 25 seconds. The server holds at
most 128 such requests, each on its connection's own thread, so they hold no worker. One more that
would wait gets `503`.

Each read costs what the listings hold, so `/api/asks`, `/api/tasks` and `/api/runs` keep to the
open rows and those closed in the last 7 days, unless asked for `?all=1`. Clients share the
listing reads: a request takes a body computed after it arrived, or one at the current revision
that is at most 2 seconds old. A listing carries an `ETag` of its content without the revision, and
the revision in `Priory-Revision`, so a client that sends the tag back gets `304` when only other
rows changed.

The Desk, `/api/asks` and `/api/tasks` keep their body longer, until a table their read used
changes. While the server computes one of them, SQLite's authorizer names each table the read's
statements use. Three triggers on each such table count its inserts, updates and deletes in
`table_revisions`, in the same transaction as the change, so a write from any process counts,
a command's included. The body stands while those counts and the schema's version stay the same,
within the minute its key names, since some of what these listings show follows the clock and the
disk. It is served with the revision of now, which the write guard checks. A read that uses a
table without the triggers, or a body with a held answer's `left_ms` countdown, keeps the 2
seconds above. A migration changes the schema's version, so every kept body goes, and a restart
starts with none. A body that a request waited for while another computed it keeps the revision
it was read at when its tables moved since, so the page reads again and the write guard refuses
an act sent with that revision.

A value that follows the clock or the disk can stay old on an open page past its minute. The page
reads again only when the revision moves, or once a minute while it is shown, and a kept body of
the same minute answers both. So an open page can show it up to 2 minutes late, or until the next
revision move after its minute, whichever comes first. These values follow the clock or the disk
with no write of their own:

- a prompt held back by a dialog, which the Desk lists after 30 seconds;
- a claim that has not come back from the log, an alarm after 15 minutes;
- another runner whose lease lapsed;
- the age a stall's or a jam's line shows, and an ask's risk estimate;
- a closed ask or task leaving the default listing after 7 days;
- a desk item for a worktree, which follows the disk.

Every other change the clock makes comes with a write to a table these listings read, so it shows
at once: a stall turning an alarm writes `stall_alarms`, a jam's alarm `jams`, a snooze's end
`snoozes`, a hold's or a wait's time the task's rows, a pause's end `pause_ends`, and a held
answer coming due `pending_answers`.

The daemon also raises the revision for two changes the clock makes: a snoozed item coming back,
and an ended task leaving the queue's `ended` list after a day. Two things still change a listing
without a new revision: a closed ask or task leaving the default listing after 7 days, and a desk
item for a worktree following the disk. A view that shows them re-reads at those times as well.

## Limits

[The status codes](../reference/serve.md#status-codes) list the size and time limits of a request.
Each connection carries one request and closes after the reply, on a thread of its own, and at most
256 connections are read or written at once. Only a request read in full reaches a worker. Writes,
listings and other requests each have their own workers, 8, 2 and 6, so an answer never waits for
a read, and a request that waits over 10 seconds for one gets `503`. A client that sends or reads
slowly holds its own connection for at most 5 seconds each way, and never a worker. A flood without
the token can still shut out other clients until its connections time out: the limit bounds
memory, not a determined attacker.

## A run's screen

`GET /api/runs/{id}/screen` sends what a live run's agent shows, so a person can watch it from a
phone. The server finds the pane that carries the run's tag, as `priory attach` does, and reads
that pane by its id, never the session's active pane. It sends the text with tmux's colour codes,
and up to 2,000 rows of scrollback on request. tmux finds its server from `TMUX` and
`TMUX_TMPDIR`, so a `priory serve` run on its own needs the daemon's values, or each screen gets
`404`.

The server sends snapshots, not a stream. tmux already keeps the screen, so neither side needs a
terminal emulator, a process per viewer or state between requests. The page polls with the `hash`
it holds, once a second while the pane shows and every 3 seconds after 10 unchanged replies. That
fits serve's one buffered reply per request, where a stream or a WebSocket would need a new kind of
reply on the trust boundary. The page builds colours from the SGR codes itself and shows any other
escape as text, so it needs no emulator library and keeps the CSP as it is. Priory never resizes
the pane for a viewer: a phone scrolls sideways across the agent's 200 columns.

An agent can print a secret, and the screen goes to every device that holds the token. So, before
it answers, the server replaces with `[redacted]`:

- the token, the values of the variables the factory reads secrets from (the webhook secrets, the
  Slack app token, the Postgres log URL and its password, and each header of
  `[telemetry] headers_env`), each also percent-decoded, and each variable `[serve] redact_env`
  lists. A value under 8 bytes is skipped, since it would match ordinary text.
- strings shaped like a secret: GitHub, Anthropic, OpenAI, AWS, Slack and Linear tokens by their
  prefixes, and PEM private keys, even one cut off at the bottom row. A key whose start lies above
  the first row sent hides every row down to its end.

The server looks for secrets in the text without its colour codes, so a code inside a secret does
not split it. A row exactly as wide as the pane wrapped onto the next one, so the server also looks
with that row joined to the next. A replacement can join its neighbours into a secret again, so the
server repeats until no secret shows, and sends no screen when one still shows after 8 passes. A
screen carries `Cache-Control: no-store`, and the server writes none to its log or the trace.

Redaction is best effort: a secret the application broke across two rows, a wrapped row that holds
wide characters, a token in another shape or a password in plain words gets through. Whoever holds
the token may read what the agent's screen shows. A factory that does not want that sets
[`[serve] terminal = "off"`](../reference/factory.md#serve).

tmux can hang, so each screen has its own 2 second deadline, which leaves workers for other
requests however tmux behaves. A live run's screen that tmux did not give in time, or that holds a
secret redaction cannot hide, gets `503`, so the page asks again. Only a run that ended or does not
exist gets `404`, and the page stops asking.

## A run's keyboard

With [`[serve] terminal = "type"`](../reference/factory.md#serve), a person can type into a live
run's pane from the web view: answer a menu or a harness dialog, or press Escape or `C-c` to
interrupt a turn. `say` stays the way to send words, since it waits for the run to be idle, while
keys go in at once. Under `"watch"`, the default, and `"off"`, every
[keyboard endpoint](../reference/serve-writes.md#keyboard) gets `404`, and `priory attach` stays the way
to type.

- **A grant.** Taking the keyboard stores a grant for 15 minutes, with a label and the start of the
  `User-Agent`, and appends `factory.terminal.taken`. The server makes a 128-bit secret and sends it
  to that page only; the daemon, its socket and the state see only its hash. A grant ends at its
  end, when its run ends, when the person returns it, on a new grant for the run, and once the
  factory no longer says `"type"`. Each end appends `factory.terminal.returned` with why. A grant
  survives a restart, and follows a run carried into the next step on the same pane.
- **Keys.** Text is pasted through `load-buffer` from stdin and a bracketed `paste-buffer`, without
  Enter, so no part of it is an argument tmux could read as a key or a command. A key goes through
  `send-keys` by its name, from a fixed list. The target is always the pane the daemon resolves
  from the run's tag. The daemon stores the request before it sends and its outcome after, with one
  `factory.terminal.keys` record that holds the kind of input and the text's length, never the
  text. A request a crash cut before its outcome becomes `uncertain`, and is never sent again.
- **The outbox waits.** While a grant is open, the outbox types nothing into that run, and `say`
  queues as usual. Once the grant ends, the outbox types at the run's next idle point. Text the
  person typed and did not submit still sits in the agent's input box then, so give the keyboard
  back with the box empty.

Keys from a person are not tool calls, so the tool guard never reads them. Claude Code's `!` bash
mode, a shell the pane fell back to, and slash commands such as `/permissions` all reach past it.
Taking the keyboard gives the device what `priory attach` gives a person at a shell on the runner.
The grant, its records and its 15 minute end make that visible; they do not make it safe. Any
token holder can take a grant: the confirm sheet guards against an accident, not a stolen token.
The records keep only the length of typed text because a person may type a password the agent
never sees, and the trace leaves the machine through OTLP.

## Webhooks

With a `[webhooks.<source>]` table ([factory.md](../reference/factory.md#webhooksgithub)), the
server also takes deliveries at `POST /hooks/<source>`, for GitHub, Linear, Sentry, Honeycomb,
Intercom, CloudWatch and Figma, each with no token: each carries its own signature, secret or
passcode. A `HEAD` to a configured hook path gets `200` with no check, since Intercom asks it before
it saves a webhook URL. So anyone who can reach the server can learn which hooks the factory
configured, but not send to one. [webhooks.md](../intake/webhooks.md) and the intake page of each
source explain them.

## The web view

With `web = true`, every `GET` outside `/api` and `/hooks` serves the web view, built into the
binary ([serve-web.md](../reference/serve-web.md#web-view-files)). Its files carry no state, so they need no
token. The page asks for the token once, keeps it in the browser's local storage, and sends it on
every `/api` request; a `401` brings the sign-in back. A strict Content-Security-Policy lets the
page load only its own files, and the page shows agent text as text. The view's layout comes from
the factory's [views](../reference/views.md), and each of its controls calls the endpoint twin of a
CLI verb.

The view installs as an app. Its service worker keeps the page's own files, never an `/api` reply.
The page keeps its last listings in local storage, paints them on an offline start with their age,
and clears them on sign-out.

The page is a React app, so a refresh keeps its elements, and with them focus, caret, scroll and
open menus. It follows four rules:

- It reads only what is on screen. A moved revision reads each mounted query again, a hidden tab
  reads nothing, and a shown page reads again once a minute, since a snooze ends and an age moves
  with no new revision.
- It keeps the last data while it reads again. Only a first visit draws "Loading", and a failed
  read keeps the data and shows the error beside it. Only a failed read of the views, the Desk or
  the asks, which an answer depends on, locks the answers.
- It never unmounts a focused input: keys come from ids, never from a revision or an index.
- An action carries the revision it was drawn from, so the server refuses one whose target moved.

## Notifications

A browser can get a notification when an agent asks something or a task stops, with the page
closed. The person turns them on in the view's Settings on each device. The browser subscribes
with the daemon's public key, which the daemon makes once in [Priory home](home.md#push-keys), and
the page sends the subscription to `POST /api/push/subscribe`. Like every write, it needs the
token, passes the Origin rule, and reaches the daemon on its socket. The page sends it again the
first time Settings' Notifications group draws after a load, so a daemon that lost it, such as with a
new state file, gets it back.

The state queues a notification in the same transaction as the change, and only while a browser
subscribes:

- for a new ask, and an ask asked again, such as an approval whose branch moved;
- for a task that turns `blocked` or `failed`;
- for an answer whose [delivery](asks.md) failed after its last try;
- for every other item the desk ranks as an alarm: an intake report when a poll fails, a prompt or
  an answer's command that turned `uncertain`, and a merge that
  [landed wrong](desk.md#the-next-thing);
- for a worker's note from the [`notify` tool](../reference/tools.md#notifytitle-text), once, under
  the `ask` kind. The note stays an `info` report on the desk, so it never repeats;
- for a [queue stall](room.md) once its desk row turns an alarm, after 5 minutes, so a stall the
  sweep scripts end tells nobody. The daemon records that it queued the push, so a stall sends one
  across a restart;
- for a [queue jam](room.md#jams) once its head waited `[queue] jam_after`, once per jam,
  under the `jam` kind;
- for a `day` or `week` [spend cap](spend.md#new-runs-wait) once its window reaches it, and again
  only after the cap stopped being reached.

Each browser chooses its kinds ([serve-web.md](../reference/serve-web.md#notifications) lists them and
their defaults). The daemon stores only what a person turned on or off, so a kind added later takes
its default.

The daemon sends the queue one notification at a time. Before each send it reads the item again,
and sends nothing when the ask closed, the task left that state, a cap is no longer reached, a
failed delivery was queued again or cleared, a stall or a jam ended, or a person snoozed it. A notification
leaves the queue once every browser got it or the daemon gave up on that browser, so a queue left
by a stopped daemon goes out when the next one starts.

### Several runners

A view-only daemon, such as the diocese's, stores subscriptions too, and notifies them for each ask
another runner posts: once when the ask first reaches it open, and once for each new revision.
Before it sends, it reads the runner's last post again, and sends nothing when the ask closed, was
asked again, or its runner snoozed it. It cannot notify for another runner's other alarms, since it
does not read their task states. A runner notifies for none of the asks it mirrors. Each runner
also posts its tasks' notes, and the view-only daemon keeps each as a report and notifies for it
once, as for an ask. Each runner also posts its queue's jam as `priory.jam.posted` when it turns an
alarm and when it ends. The view-only daemon shows the jam on its desk as `the queue on <runner> is
jammed`, notifies for it once, and drops it when its end arrives.

Subscribe on the diocese only. While the diocese serves the web view and a browser subscribes there,
its heartbeat says it sends the notifications of asks, notes and jams. Each runner that heard that
heartbeat in the last 3 minutes sends none for its own asks, notes and jams, so a browser
subscribed on both gets each once. A diocese on an older release says it sends asks only, or asks
and notes, so each runner keeps sending what that diocese does not. A note or a jam the diocese
reads more than 3 minutes late, after an outage, stays on its desk without a notification, since
its runner sent one. A runner still sends its other alarms. Since each runner decides when it sends, an ask queued as the diocese stops
or comes back within those 3 minutes can reach a browser twice, or not at all.

### Each notification

A notification carries only an id, a title and the path that opens it
([serve-web.md](../reference/serve-web.md#notifications)), never the question, which can quote a result's
summary: the phone's lock screen shows only the title. The payload is encrypted for the browser.
An ask of a task here opens its card on the Desk, `/?card=ask%3A<id>`, which says what became of
it when it was answered meanwhile. Another runner's ask and an ask outside a task open their own
page, `/asks/<id>`. An older notification's
`/asks/<id>` still opens the thread, since the ask page sends an ask of a task there.

The daemon posts to the push service with `curl`, HTTPS only, with the header lines in a file of
its own, so the signed token does not show in the process list. It posts only to the push services
browsers use, Apple's, Google's, Mozilla's and Microsoft's, so a subscription cannot aim it at this
machine or its network. A service that answers `404` or `410` has dropped the subscription, and the
daemon removes it. When `curl` fails, or the service answers `429` or a `5xx`, the daemon tries
that browser again after 15 seconds, then after 1, 4 and 16 minutes, and gives up after those 5
tries, while later notifications go out. Any other answer is logged and not retried. Either way the
desk still shows the item. A daemon that cannot make or read its key logs it, sends nothing, and
runs tasks as usual.

The daemon records each send in the state file before `curl` starts, as the outbox records a prompt
before it types it. So a daemon stopped mid-send never sends that notification to that browser
again: the push service may already hold it. A retry that waited because the service answered
`429` or a `5xx`, or because `curl` could not resolve or connect (exit 6 or 7), goes out from the
next daemon too, since that service never took the notification. Any other failed retry does not.

A retry after a lost answer can still send a notification twice. The service worker keeps the ids
of the last 50 notifications and shows a repeated id silently, in place of the first one, since
Safari drops a subscription that shows nothing.

When a push service replaces or expires a subscription, the service worker subscribes again and
sends the new one, with a copy of the token the page keeps in Cache Storage, since a worker cannot
read local storage. On iPhone and iPad, only a view added to the Home Screen can subscribe, and it asks only after a
tap. Android and desktop browsers subscribe from a tab or from the installed app.

### Repeats

An alarm or an ask that nobody [acknowledged](desk.md#acknowledge) notifies again after
`[desk] repeat`, 30 minutes by default ([factory.md](../reference/factory.md#desk)). An alarm
repeats each time that span passes, until a person acknowledges or resolves it. An ask repeats
once, and once more for each new revision. A snoozed item, an ask a lead holds and another runner's
ask never repeat.

The span counts from when the daemon first saw that occurrence of the item, so a restart or an
upgrade sends no burst. An item that ends and comes back, such as a revived task that fails again,
counts from its return.

A repeat carries the item's title after `again: `, and goes to each browser that takes the item's
kind. A red base branch and a stalled run have no kind of their own and repeat as `stopped`. With
`[notify] desktop = true`, each repeat also runs `notify-send`.

### Quiet

`priory quiet --for DURATION` silences every notification and repeat until it ends
([desk.md](desk.md#quiet)). The daemon drops what it queued meanwhile, unsent, and the desktop
notifier tells nothing. When the quiet ends, each alarm still unacknowledged repeats once. An ask
that arrived during it notifies at its one repeat.

### Desktop notifications

With `[notify] desktop = true`, the daemon also runs `notify-send -- <title>` on its own machine,
never through a shell. Each second it reads the desk's `next` ([desk.md](desk.md#the-next-thing)),
and notifies once for each ask or alarm there, with the Web Push title. It also notifies once for
each unread note of its own tasks, with the note's title. A to-do, a `pattern` or a
long `memory` grant can be `next` too, and never notifies. A snoozed item never ranks,
so it never notifies. The state file's `notified` table records each item told, so a restarted
daemon does not tell it again.

## Open questions

- Should taking a run's keyboard need a second factor beyond the token, such as a code shown on
  the runner? Every signed-in browser keeps the token, and any holder can take a grant.
- Should an open keyboard grant show on the desk, with a way to give it back? A person can forget
  a grant left open on a phone.
