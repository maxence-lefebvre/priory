# Previews

A preview runs a task's app so a person can try the change, such as from a phone, before reading
the diff. `priory preview TASK` starts it and prints its address once the app answers on its port.
When the app stops first, the command prints why and exits 1, and the daemon's log names the reason
too. The daemon stops a preview by itself. The design is later slice 2 of
[reviewer-evidence.md](../design/reviewer-evidence.md). To set one up, see
[How to preview a task's app](../previewing-a-task.md).

## A person's verb

Only a person starts or stops a preview. Three checks keep it from a run, each on its own:

1. The `priory` command refuses `preview` in a shell whose `PRIORY_SESSION` is set.
2. The [tool guard](guard.md) denies `priory preview` in an agent's shell command.
3. The daemon reads which process sent the line, and refuses one that runs inside a run, as it
   refuses an answer. So a run that unsets its variables is refused too.

The app is no person either. It runs with `PRIORY_COMMAND` set to `preview <id>`, in a systemd
scope of its own in the agents' slice, as each command the daemon starts in
a task's folder does ([tools.md](tools.md)). The `priory` command refuses every person's verb where
`PRIORY_COMMAND` is set. The daemon
refuses a person's line from the app, from a process under it, and from any process in its scope,
even one that cleared its environment and left its process group.

A runner with no systemd user manager has no such scope, so it starts no preview, and says why.
A task whose workflow has a `sandbox` gets no preview either: the app would run outside the jail.
Nor does a task whose workflow is no longer in the factory, since nothing then says how it runs.

No MCP tool and no hook line starts a preview, and the server has no endpoint for one. So an agent
cannot start a process that outlives its turn.

## What runs

The factory's [`[preview] command`](../reference/factory.md#preview) runs in the task's worktree,
with the environment of a [`record` command](evidence.md#a-steps-record-command): `PATH`, `LANG`
and `TERM` of the daemon's, a new empty `HOME`, `PRIORY_TASK`, `PRIORY_COMMIT` (the worktree's
head), `PRIORY_COMMAND`, the secrets `[preview] secrets` names, and `PORT`. `PORT` is a free port on loopback, where
the app must listen. The command gets no other variable of the daemon's, so no Priory token.

A start needs 1 GB of free memory as the [room check](room.md) measures it, as a review guide does,
and is refused with the room's reason when there is none. One preview runs at a time on a machine.
A start for another task is refused until the first one stops.

## The address and its secret

The daemon listens on `[preview] listen` and forwards to the app's port, and to nothing else. Each
start prints an address with a new secret, `http://<listen>/_priory/<secret>`. The daemon keeps only
the secret's SHA-256, and the address an earlier start printed stops working.

Opening the address sets an `HttpOnly`, `SameSite=Strict` cookie that holds the secret, and goes to
`/`. Every other request needs that cookie, or it gets `403`. The proxy takes the cookie out
before the request reaches the app. It refuses `CONNECT` and a target that is not a path, so a
request cannot name another host or port. It serves one request per connection, and asks the app to
close the connection after it, so every request is checked. Only a connection that upgrades, such as
a WebSocket, stays open, and a new secret closes it. When the browser goes away while the app still
sends, such as a closed tab under an event stream, the proxy closes the app's side too.

The proxy serves at most 64 connections at once and closes the ones past that. A client gets 10
seconds for its whole request head, or it gets `408`.

`listen` must be a loopback or a tailnet address, never a wider one, so the tailnet decides who
reaches it and the secret decides who gets in. Its port must differ from `[serve] listen`'s.

## The app is untrusted

An agent wrote the app, so the preview assumes it is hostile. Here is what it can reach:

- Everything the person's Unix user can: their files, the task's uncommitted files such as a
  `.env`, and the network. A preview has no jail, so only the wall of
  [agent-credentials.md](../design/agent-credentials.md) could close this.
- The web view's server on loopback. Without the token it gets `401` on every `/api` path, and a
  write from its page gets `403` from the Origin rule.
- What its page does in the person's browser, on the preview's own origin.
- The cookies the browser holds for the same host, as other services on the machine set them.
  Cookies ignore ports, so the browser sends them to the app too.
- The secret. Count it as known to the app: the app can set and read cookies on the same host,
  and the person's browser sends the preview's cookie to any port of it.
- The agent's live folder. The app runs in the task's worktree, so a file it writes there can end
  up in the run's next commit. Read the diff after a preview.

Here is what keeps the web view's token and origin out of its reach:

- The token is not in the app's environment.
- The web view keeps the token in its own origin's local storage. The preview's port differs, so
  its page is another origin and cannot read that storage.
- The web view sends no cookie, so a cookie the app sets on the same host carries nothing of the
  view's.

Previews share one origin, the `[preview] listen` address. A service worker, a cached page or a
local storage value that one task's app leaves in the browser meets the next task's app. Clear the
site's data in the browser between previews of untrusted changes.

## When it stops

The daemon stops a preview when:

- 15 minutes pass without a request through the proxy. Only what the person's browser sends counts:
  an open page whose app only pushes events to it still stops;
- the task is `done`, `failed` or `dropped`, or its worktree is gone;
- the app's command exits, with its last line of output in the reason;
- the app does not answer on its port within 60 seconds of its start;
- a person runs `priory preview TASK --stop`;
- the factory no longer has a `[preview]` table.

The app runs in a process group of its own, led by a shell that reads a pipe from the daemon. When
the daemon ends, even by a crash, the pipe closes and the shell kills the whole group. A daemon that
starts again kills what each preview it finds in its state left, and marks the preview stopped. It
kills the group when its leader is still the process that started then, and every process in the
preview's scope, which holds the processes that left the group too. A stop kills the same.

The app's empty home is `previews/<id>.home` in Priory's home, and its output goes to
`previews/<id>.log`, which keeps the first 1 MB. The daemon removes both when the preview stops.

## Limits

- The 1 GB is checked at the start only. A live preview promises no memory to the room check of
  later runs.
- The page has no Preview button yet: that needs a design a person has seen first.
