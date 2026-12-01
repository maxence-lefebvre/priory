# How to check a change in a detached checkout

This guide shows how to let a review step build and test the candidate change itself, in a
checkout of its own that cannot change the task's branch. It assumes a workflow with a step that
writes the change and a model step after it that reviews it.

## Mark the review step

1. Add `checkout = "detached"` to the review step in the workflow's file:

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

2. Run `priory check` on the factory. It refuses the key on a human, code or debate step, and on a
   step whose agent runs in the cloud.

Each run of the step now starts in `PRIORY_HOME/checkouts/<session>`: a clone of Priory's clone,
detached at the head of the task's branch, with no remote. It borrows the clone's objects, so it
copies nothing but the checked-out files. The run passes the same room check, `max_running` and
band rules as any run, and heavy commands in it still go through `priory memory acquire`.

## What the reviewer reads

The run always starts a fresh session, so it never reads the conversation of the agent that wrote
the change. Its first prompt is the step's prompt, then:

- a line that says it may build, test and run its own scripts in the checkout, and that nothing it
  changes there reaches the task's branch;
- a line that asks it to report each check in the result's `evidence`, as the command, its exit
  code and the output lines that matter;
- the task's brief: the plan's goal, testing, brief and verification, else the event that started
  the task;
- the diff from the task's base to the checked-out commit, cut at 200,000 bytes.

## What the reviewer cannot do

- A commit or a `git branch -f` in the checkout changes only the checkout, since it shares no refs
  with Priory's clone.
- The tool guard denies every push, pull request and `gh api` write from the run, whatever the
  workflow's `guard.allow` says.
- The daemon removes the checkout within a second after the run ends. After a crash, the next
  daemon removes every checkout whose run is no longer live.

An agent that is not jailed runs as your user, so it can still change into the task's worktree and
write there. To close that, jail the workflow too (see
[How to jail a workflow's agents](jailing-a-workflow.md)): a jailed detached run binds its checkout
and reads the clone's objects, and never sees the task's worktree.

A detached checkout gets no `.envrc` from direnv. Name in the reviewer's agent file what its builds
need instead. Claude asks to trust each new folder unless the factory's `trust_worktrees` is on, or
you trusted `PRIORY_HOME/checkouts` once.
