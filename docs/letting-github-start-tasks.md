# Let GitHub start tasks

This page continues [Run your first task](../GETTING_STARTED.md). In it, you start the intake, see
your first task finish on its pull request's checks, and start a second task by labelling an issue.

## Before you start

- The tutorial's factory in `example/`, with its trigger file `triggers/agent-label.toml`.
- Its daemon still running in the first terminal, with task 1 `asleep` at `implement` on its pull
  request's checks.

## 1. Start the intake

Priory runs as two processes. The daemon turns requests into tasks and runs the agents. The intake
polls GitHub every 60 seconds, for the trigger's label and for the checks of the pull requests
your tasks open.

**Your turn.** In a third terminal, from your working folder, start the intake, and leave it
running:

```sh
export PRIORY_DB=~/.local/state/priory-oss/priory.db
priory intake example
```

**Priory answers.** On its first poll, the intake reads the checks of task 1's pull request. Green
checks mark the task done: `priory tasks` shows it `done`. A red check wakes the agent with the
failure, in the same conversation.
Review the pull request and merge it yourself.

## 2. Label an issue

**Your turn.** Add the label `agent` to an issue of your repository.

**Priory answers.** On its next poll, the intake sees the label, and `priory tasks` lists a new task
with a key such as `github:owner/name#42`.

**The agent's turn.** The new task goes through the same steps as task 1: the agent works, the
Desk asks you to open the pull request, and the intake reads its checks.

## Next steps

- Keep the daemon and the intake running: [How to run Priory as services](running-as-services.md).
- See what else the intake reads from GitHub: [GitHub issues](intake/github-issues.md) and
  [pull requests](intake/pull-requests.md).
- Answer asks from a phone, with notifications: [How to use the web view](using-the-web-view.md).
