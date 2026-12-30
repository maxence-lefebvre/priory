<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="design/logo/lockup-dark.svg">
    <img src="design/logo/lockup.svg" alt="Priory" height="40">
  </picture>
</h1>

<!-- tagline: the site shows it as its hero, so its intro skips this paragraph -->
**Run coding agents on machines you own, and answer them in one place.**

Priory is for a developer or a small team that wants Claude Code or Codex to work on issues while
nobody watches a terminal. It turns a labelled issue, a Slack message, a webhook, a schedule or a
line you type into a task. It carries the task through a workflow you wrote as files in git,
usually to a pull request that a person merges.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/web-view-desk-1440-dark.png">
  <img src="docs/images/web-view-desk-1440-light.png" alt="The Desk on a 1440 px screen. In the top bar, the plan usage meters: 5h at 46% and 7d at 54%, near its cap. On the left, the list of the 6 turns that wait on a person under a ladder of counts, All, Stopped, Decide, Limits and Anytime, in two bands: Stopped with one stopped task, then Decide with 5 asks, each with the agent's confidence as three pips. On the right, the reader for the open turn, Pick the retry policy for webhooks: the agent's sentence under its name, its high confidence, a table of three retry policies with the events each lost in a replay of 10,000 deliveries, the trade-off, the facts in a rail, and one row of three options, exponential capped at 10 min filled and starred as recommended, then Write an answer, Later and More.">
</picture>

## What is different

- Code schedules and models judge. The daemon is ordinary code. An agent that waits on checks, a
  review or your answer holds no process, and the daemon resumes its session when the event
  arrives.
- Every question lands on the Desk, with options and a recommendation. Answer in the web view,
  on a phone, with `priory answer`, or on the pull request's page.
- A workflow is checked before it runs. Each step declares who decides it and what it changes.
  `priory check` refuses a workflow that reaches an irreversible step with no person's approval,
  unless the file marks the step `autonomous` and gives a reason.
- You see what it costs. Priory records each step's outcome, tokens and time. Spend caps per
  task, day or week make a task wait for you.

## Run a first task

You need Linux, or macOS on Apple silicon, with `git`, `tmux`, `openssl`, `gh` logged in to GitHub,
and `claude` logged in.

```sh
curl -fsSL https://raw.githubusercontent.com/maxence-lefebvre/priory/main/install.sh | sh
# Or with Nix: nix profile install github:maxence-lefebvre/priory
# Or from a clone: cargo install --path crates/priory
```

[How to install Priory](docs/installing-a-release.md) says what the script checks.

A factory is a folder of files. The smallest one has four: `factory.toml`, one agent, one workflow
and one trigger. [GETTING_STARTED.md](GETTING_STARTED.md) gives the four files to paste. Then:

```sh
priory check example          # ok: 1 agent, 1 trigger, 1 workflow, 0 runners

export PRIORY_DB=~/.local/state/priory-oss/priory.db
export PRIORY_TOKEN=$(openssl rand -hex 32)
priory daemon example         # priory: serving on http://127.0.0.1:7340
```

In a second terminal, with the same `PRIORY_DB`:

```sh
priory add example --repo owner/name "Fix the typo in the README"
priory asks                   # the agent asks: open the pull request?
priory answer 1 open --revision 1
```

The agent works in its own git worktree, in a tmux session you can attach to. Your answer approves
the step that pushes the branch and opens the pull request.
[The tutorial](GETTING_STARTED.md) explains each step, and the two times Claude Code asks you to
trust a folder.

## How it works

```mermaid
flowchart TD
    event["An event: a label, a message,<br>a webhook, a schedule, a typed line"] --> task["The daemon finds the task,<br>or creates one"]
    task --> run["A run: the step's agent works<br>in the task's worktree"]
    run -- wait --> asleep["Asleep, no process"]
    run -- ask --> desk["On the Desk"]
    run -- result --> out{"The outcome picks<br>the next step"}
    asleep -- "the event arrives" --> run
    desk -- "a person answers" --> run
    out -- "another step" --> run
    out -- "done or stop" --> done["The task ends"]
```

An agent ends each turn with one of three tool calls. `result` gives the step's outcome, which picks
the next step. `wait` names an event, such as a pull request's checks, and the task sleeps until it
arrives. `ask` puts a question on the Desk, as a human step of the workflow does. An event or an
answer wakes the task, and its next run resumes the agent's session. [Concepts](docs/concepts.md)
explains each term.

## What Priory is not for

- A hosted service. You run it, on your machines, with your credentials.
- Kubernetes, or one factory shared by dozens of people.
- Replacing CI. Priory waits on your checks and wakes the agent when one fails.
- Merging for you by default.
- A general chat assistant.

## State and limits

Milestones M0 to M4 of [the requirements](docs/prd.md) are built, M3 in part.

- The test suite runs on Linux only. Each release also builds a macOS binary.
- Agents run with your credentials unless you [jail the workflow](docs/jailing-a-workflow.md), and
  the jail needs Linux.
- The daemon checks a running task's spend caps between two turns, so one long turn can pass a cap.
- With several runners, a task's detail and runs show only on its own runner.
- Priory depends on Claude Code's hooks and flags, which change often.

[Priory and other agent factories](docs/priory-and-other-factories.md#where-priory-lacks-something)
lists what remains to build.

## Where next

[maxence-lefebvre.github.io/priory](https://maxence-lefebvre.github.io/priory/) holds every page,
with search.

| You want to | Read |
| ----------- | ---- |
| Run a first task | [GETTING_STARTED.md](GETTING_STARTED.md) |
| Start from a working factory | [The 16 starter factories](docs/starting-from-a-starter.md) |
| Answer from a phone | [Use the web view](docs/using-the-web-view.md) |
| Keep it running | [Run Priory as services](docs/running-as-services.md) |
| Add a second machine | [Add a second machine](docs/adding-a-second-machine.md) |
| Answer from Herdr, GitHub or Claude Code | [Herdr](docs/adapters/herdr.md), [the GitHub extension](docs/adapters/github.md), [the Claude Code plugin](docs/adapters/claude-plugin.md) |
| Look up a command or a key | [Reference](docs/reference/README.md) |
| Understand the daemon | [Concepts](docs/concepts.md), then [the daemon](docs/daemon/README.md) |
| Change Priory | [CONTRIBUTING.md](CONTRIBUTING.md), [the requirements](docs/prd.md) and [DESIGN.md](DESIGN.md) |

## License

MIT. See [LICENSE](LICENSE).
