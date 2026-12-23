# Comments on a plan

A person who reads the plan an approval ask shows often agrees with most of it and doubts two
lines. This note plans comments anchored to lines of the plan, as a document tool has them,
delivered to the agent with the answer.

Status: partly built. The first slice and later slices 1, 2 and 4 are built on the server and the
command line, and [asks.md](../daemon/asks.md#comments-on-a-plan) describes them. Not built: the
web view's composer on another runner's ask, its display of replies, slices 3, 5 and 6.

## What a comment anchors to

Built: [asks.md](../daemon/asks.md#comments-on-a-plan) describes it.

## How comments reach the agent

Built: [asks.md](../daemon/asks.md#comments-on-a-plan) describes it.

## A new revision

Built: [asks.md](../daemon/asks.md#comments-on-a-plan) describes it. Slice 5 adds a one-tap carry
forward.

## The views

Built on the runner's own view: [asks.md](../daemon/asks.md#comments-on-a-plan) describes it.

## The first slice

Built: [asks.md](../daemon/asks.md#comments-on-a-plan) describes it.

## Later slices

1. Built on the server: [runners.md](../daemon/runners.md#answering-another-runners-ask) describes
   the relay through the log. Not built: the web view's composer on another runner's ask, which
   waits for a reviewed design. Until then, a view of another runner's ask shows comments and
   takes none.
2. Half built. `priory answer --comment FILE:LINES TEXT` is built: see
   [cli.md](../reference/cli.md).
3. Not built. The GitHub extension shows comments on a plan ask.
4. Built: [tools.md](../reference/tools.md) describes `replies` and `earlier_comments`. Not built:
   the web view showing replies.
5. Not built. A person carries a comment forward to the next revision with one tap. Today a
   refused answer keeps its comments, the person reads the new revision and may post a comment
   again to carry it.
6. Not built. Who wrote each comment, once a view has more than one person.
