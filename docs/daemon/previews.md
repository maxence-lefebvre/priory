# Previews

A preview runs a task's app so a person can try the change, such as from a phone, before reading
the diff. `priory preview TASK` starts it, and the daemon stops it by itself. The design is later
slice 2 of [reviewer-evidence.md](../design/reviewer-evidence.md). To set one up, see
[How to preview a task's app](../previewing-a-task.md).

## A person's verb

Only a person starts or stops a preview. Three checks keep it from a run, each on its own:

1. The `priory` command refuses `preview` in a shell whose `PRIORY_SESSION` is set.
2. The [tool guard](guard.md) denies `priory preview` in an agent's shell command.
3. The daemon reads which process sent the line, and refuses one that runs inside a run, as it
   refuses an answer. So a run that unsets its variables is refused too.

No MCP tool and no hook line starts a preview, and the server has no endpoint for one. So an agent
cannot start a process that outlives its turn.

## What runs

The factory's [`[preview] command`](../reference/factory.md#preview) runs in the task's worktree,
with the environment of a [`record` command](evidence.md#a-steps-record-command): `PATH`, `LANG`
and `TERM` of the daemon's, a new empty `HOME`, `PRIORY_TASK`, `PRIORY_COMMIT` (the worktree's
head), the secrets `[preview] secrets` names, and `PORT`. `PORT` is a free port on loopback, where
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
request cannot name another host or port. It checks the cookie once per connection: a client that
keeps its connection open sends its next requests on it unchecked, as the same client.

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

Here is what keeps the web view's token and origin out of its reach:

- The token is not in the app's environment.
- The web view keeps the token in its own origin's local storage. The preview's port differs, so
  its page is another origin and cannot read that storage.
- The web view sends no cookie, so a cookie the app sets on the same host carries nothing of the
  view's.

## When it stops

The daemon stops a preview when:

- 15 minutes pass without a request through the proxy;
- the task is `done`, `failed` or `dropped`, or its worktree is gone;
- the app's command exits;
- a person runs `priory preview TASK --stop`;
- the factory no longer has a `[preview]` table.

The app runs in a process group of its own, led by a shell that reads a pipe from the daemon. When
the daemon ends, even by a crash, the pipe closes and the shell kills the whole group. A daemon that
starts again also kills the group each preview it finds in its state left, and marks the preview
stopped. A process of the app that leaves its group, such as with `setsid`, escapes both.

## Limits

- The 1 GB is checked at the start only. A live preview promises no memory to the room check of
  later runs.
- The page has no Preview button yet: that needs a design a person has seen first.
