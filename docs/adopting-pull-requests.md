# How to adopt open pull requests

This guide shows how to give a task to each pull request you opened by hand, so its comments,
reviews, checks and merge land in that task's Inbox. No agent runs until a comment trigger matches.

## Before you start

- A factory with a GitHub trigger on `pull_request.comment`, `pull_request_review_comment` or
  `pull_request_review.submitted`, filtered on your `author`.
- A running daemon.
- [Parked pull requests](daemon/routing.md#parked-pull-requests) read, for how a parked task routes
  its events.

## 1. Adopt every open pull request of a trigger

Name the trigger. Priory lists the open pull requests of the trigger's repository by its `author`
with `gh pr list`. It parks a task on each one that no task owns, and skips one whose head branch
an active task owns:

```sh
priory adopt my-prs
```

```text
adopted github:owner/name#57
adopted github:owner/name#58
github:owner/name#61: task 12 owns it
```

To adopt only some, name them as `57`, `owner/name#57` or the pull request's URL:

```sh
priory adopt my-prs 57 https://github.com/owner/name/pull/58
```

Priory refuses a trigger that is not a comment or review trigger, or a pull request that is not
open by the trigger's `author`, and adopts nothing.

Running it again adopts only pull requests that still have no task. A pull request whose task is
done, failed or dropped keeps that task: a comment reopens a done task, and `priory revive ID`
brings back a failed or dropped one.

## 2. Check the parked tasks

```sh
priory tasks --all
```

Each adopted task is `held`, with the reason
`held: adopted for trigger my-prs, until a comment or review trigger fires on github:owner/name#57`.
The desk, the Queue and `priory tasks` without `--all` list none of them. `priory task ID` lists the
events the task kept since the adopt.

## 3. Let a comment start the agent

Comment on the pull request as the trigger expects. The trigger's request releases the task, and
its first run reads the step's prompt, the pull request, and every event the task kept. To start
one now, run `priory release ID`.

When the pull request merges first, the task is done with no run. When it closes unmerged, the
task is dropped. A close that arrived before the adopt ends the task the same way.

Events from before the adopt are not added to the task: they stay in `priory inbox --unrouted`.

## 4. Check that the agent started

Run `priory runs`. After the comment or `priory release ID`, it lists a run for the task, and
`priory tasks` lists the task without `--all`, since it is no longer held.
