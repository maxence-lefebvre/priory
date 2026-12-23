# How to check a change in a detached checkout

This guide shows how to let a review step build and test the candidate change itself, in a
checkout of its own that cannot change the task's branch.

## Before you start

- A workflow with a step that writes the change and a model step after it that reviews it.

## 1. Mark the review step

Add `checkout = "detached"` to the review step in the workflow's file:

```toml
[[steps]]
id = "review"
decides = "model"
agent = "reviewer"
prompt = "Review the change against the brief. Run the checks you need. End with clean, or with fix and each finding in your summary."
effect = "read"
checkout = "detached"
next = { clean = "done", fix = "stop" }
```

Each run of the step now starts in `PRIORY_HOME/checkouts/<session>`: a clone of Priory's clone,
detached at the head of the task's branch, with no remote. It borrows the clone's objects, so it
copies only the checked-out files. The run passes the same room check, `max_running` and band
rules as any run, and heavy commands in it still go through `priory memory acquire`.

## 2. Give the reviewer what its builds need

A detached checkout gets no `.envrc` from direnv. Name in the reviewer's agent file what its builds
need instead. Claude asks to trust each new folder unless the factory's `trust_worktrees` is on, or
you trusted `PRIORY_HOME/checkouts` once.

## 3. Run `priory check`

Run `priory check` on the factory. It refuses the key on a human, code or debate step, and on a
step whose agent runs in the cloud.

## 4. Check that the step runs in a checkout

While a run of the review step is live, `ls "$PRIORY_HOME/checkouts"` shows its folder, and
`git -C "$PRIORY_HOME/checkouts/<session>" remote` prints nothing. Once the run ends, the daemon
removes the folder on its next pass.

## What the reviewer reads

Each run of the step starts a new conversation and never resumes another run's, so it never reads
the conversation of the agent that wrote the change. No run carries into the step or out of it,
even when one agent runs both steps. Its first prompt is the step's prompt, with the task's brief
and verification when a result stored them (see `result` in
[tools.md](reference/tools.md)), then:

- a line that says it may build, test and run its own scripts in the checkout, and that nothing it
  changes there reaches the task's branch;
- a line that asks it to report each check in the result's `evidence`, as the command, its exit
  code and the output lines that matter;
- the task's brief: the plan's goal and testing, else the event that started the task;
- the diff from the task's base to the checked-out commit, cut at 200,000 bytes.

When an answer, a wait or a lost run starts the step again, the new conversation gets the step's
prompt again before what woke it, unless the queued prompt already holds it.

The reviewer can add a cast it recorded in its checkout with `priory evidence add`, as from a
worktree.

## What the reviewer can and cannot do

- A commit or a `git branch -f` in the checkout changes only the checkout, since it shares no refs
  with Priory's clone.
- The tool guard denies each push, pull request and `gh api` write it reads in the agent's tool
  calls, whatever the workflow's `guard.allow` says. It does not read inside a script file the
  agent writes and then runs.
- On each pass, the daemon removes every checkout whose run is no longer live. That covers a run
  that ended and a checkout a stopped daemon left behind.

The checkout is not a jail. Unless the workflow names a `sandbox`, the agent and every script it
runs in the checkout run as your user, so they can read and write elsewhere on the machine, the
task's worktree included. A jailed detached run binds its checkout, reads the clone's objects, and
never sees the task's worktree (see [How to jail a workflow's agents](jailing-a-workflow.md)).
