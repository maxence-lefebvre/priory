<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="design/logo/lockup-dark.svg">
    <img src="design/logo/lockup.svg" alt="Priory" height="40">
  </picture>
</h1>

<!-- tagline: the site shows it as its hero, so its intro skips this paragraph -->
**Build your own agent factory.** Agentic workflows as files in git, run by a daemon on machines you own, with a person on every irreversible step.

Priory runs coding agents, such as Claude Code and Codex, on machines you own. It turns a labelled
issue, a Slack message, a webhook, a schedule or a request you type into a task, and carries the
task through a workflow you wrote, usually to a pull request that a person merges.

## The problem it solves

Running one coding agent is easy. Keeping several moving while nobody watches is not: they wait on
CI and reviews, crash, and ask questions in terminals nobody reads.

Priory does that work in deterministic code, not in a coordinator agent that spends tokens on every poll:

- An agent that waits holds no process. The daemon resumes its session when the event arrives.
- Every question lands on one list, the desk, with options and a recommendation.
- `priory check` refuses a workflow that, say, pushes code with no person's approval.
- Every step's outcome, tokens and time are recorded, and spend caps stop a factory that overspends.

## A tour

### One desk for every ask

Agents ask with options and a recommendation, and the desk ranks every ask, stopped task and batch
in one list. Answer in the web view, the command line, Herdr or on a pull request's page.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/web-view-desk-ask-1440-dark.png">
  <img src="docs/images/web-view-desk-ask-1440-light.png" alt="The desk on a 1440 px screen. A rail of views on the left, the list of seven open asks, three of them from the machines laptop and desktop with a tag naming the machine, one stopped task and a going batch in the middle. A drawer on the right shows the ask &quot;Open the pull request for ENG-212?&quot;, its recommendation to open, the options open and stop, and the agent's reasoning with the checks.">
</picture>

### Answer from your phone

The web view works on a phone. An ask opens as a page, its answer bar stays at the bottom, and a
batch shows what merged and what starts next. [Reach it from a phone](docs/using-the-web-view.md).

<p>
  <img src="docs/images/web-view-ask-390-light.png" width="32%" alt="An ask on a 390 px phone in light mode: the question, the recommendation to open, and the options open and stop.">
  <img src="docs/images/web-view-answer-bar-390-dark.png" width="32%" alt="The same ask in dark mode, scrolled to its pull request, checks and inbox events. The header has shrunk to the question over &quot;ENG-212, approve-pr, revision 1&quot;, and the answer bar is fixed at the bottom: &quot;2 options&quot; and &quot;open, Recommended&quot;.">
  <img src="docs/images/web-view-batch-390-light.png" width="32%" alt="The desk on a phone in light mode, scrolled to a stopped task and the batch row &quot;Invoice exports: 1 merged, 2 started, 1 planned. Next: task 9 starts when task 8 merges.&quot;">
</p>

### Workflows as files, checked before they run

Each step declares who decides it, a model, a person or code, and what it changes. Flows draws
each workflow and puts a padlock on the irreversible steps. [Read the concepts](docs/concepts.md).

<img src="docs/images/diagrams/workflow.svg" width="680" alt="The implement workflow. The model step implement leads to the human step approve-pr on passed, and to stop on failed. A person answers open, which leads to the code step open-pr, or stop. open-pr carries a padlock: it is irreversible and runs only after a person approved it. It leads to done on opened, and to stop on failed. A model's decisions are dashed arrows, a person's are thick solid arrows, and code's are thin dashed arrows.">

<p>
  <img src="docs/images/web-view-flows-1440-light.png" width="74%" alt="The implement workflow in Flows on a 1440 px screen in light mode, from implement to approve-pr to open-pr, with model decisions as dashed arrows, human decisions as solid arrows and a padlock on the irreversible step open-pr.">
  <img src="docs/images/web-view-flows-390-dark.png" width="21%" alt="The implement workflow in Flows on a phone in dark mode.">
</p>

### A task sleeps while it waits

A run ends its turn with a result, a wait or an ask. A waiting task holds no process until an event
or your answer wakes it. [How the daemon runs tasks](docs/daemon/README.md).

<img src="docs/images/diagrams/task-flow.svg" width="680" alt="How a task moves, from top to bottom. GitHub, Linear, Slack and schedules reach the intake, and a webhook or a request you type goes straight to the log. The daemon finds the task each message concerns, and a task request creates a task or joins the active one. A run starts a model step's agent in the task's git worktree and a tmux session. The agent ends its turn with result, wait or ask. A result picks the next step, done or stop. A wait or an ask puts the task to sleep until an event or a person's answer wakes it, and the next run resumes the agent's session.">

### Know what it costs

Costs shows spend, merges, cost per merge and the minutes of your attention each merge took. Spend
caps per task, day or week make a task wait for you. [Spend caps](docs/daemon/spend.md).

<p>
  <img src="docs/images/web-view-costs-1440-light.png" width="74%" alt="Costs on a 1440 px screen in light mode: cost this week, merges, cost per merge, a bar for each day, a table by workflow, and the minutes of your attention per merge.">
  <img src="docs/images/web-view-costs-390-dark.png" width="21%" alt="Costs on a phone in dark mode.">
</p>

### Every run, task and event in view

Runs lists each agent turn with its outcome, tokens and time. Tasks, the queue and the inbox show
what is active, what starts next and which events no agent read yet.

<p>
  <img src="docs/images/web-view-runs-1440-light.png" width="74%" alt="Runs on a 1440 px screen in light mode: the saved views Recent and Live, the filters Outcome, Agent and Step, and a table of runs with their state, run, task, step, agent and model, outcome, duration, tokens and start.">
  <img src="docs/images/web-view-tasks-390-dark.png" width="21%" alt="Tasks on a phone in dark mode.">
</p>

### Several machines, one factory

Runners share one Postgres log. The first claim wins a task, and a runner that is cut off hands its
waiting tasks to another. [Add a second machine](docs/adding-a-second-machine.md).

<img src="docs/images/diagrams/runners.svg" width="680" alt="Two runners, a and b, and the log between them. Both read a task request and claim its key, and the first claim in the log wins, so a owns the task. Runner a publishes an alive message once a minute, the hold waiting, then the hold kept, and starts the first run once it reads kept back. When a is cut off, its kept tasks go on and its waiting tasks stay unstarted. Its lease ends 30 minutes after its last alive message, and b claims its waiting tasks and runs them. Back on the log, a reads it before any run and drops each task that moved to b.">

### And more

- [Skills and memories](docs/daemon/skills.md) shared in git, and a nightly dream that proposes new ones.
- [Scorers](docs/daemon/score.md) that grade runs and gate results, and [benchmarks](docs/daemon/bench.md) that replay past tasks.
- [Debates](docs/daemon/debates.md) between two agents, and [evidence](docs/daemon/evidence.md) such as a screenshot on a result.
- [Starter factories](docs/starting-from-a-starter.md), a [Claude Code plugin](docs/adapters/claude-plugin.md) and a [GitHub extension](docs/adapters/github.md).

## Get started

```sh
curl -fsSL https://raw.githubusercontent.com/maxence-lefebvre/priory/main/install.sh | sh
# Or with Nix: nix profile install github:maxence-lefebvre/priory
```

[How to install Priory](docs/installing-a-release.md) covers what the script checks, flakes and
building from a clone with `cargo install --path crates/priory`. Then follow
[GETTING_STARTED.md](GETTING_STARTED.md) to a factory of your own and a first ask answered.

## Documentation

[maxence-lefebvre.github.io/priory](https://maxence-lefebvre.github.io/priory/) holds every page, with search.

- Tutorial: [GETTING_STARTED.md](GETTING_STARTED.md), from a build to a first answered ask.
- How-to guides: one task per file in [docs/](docs/), listed on the site.
- Reference: [docs/reference/](docs/reference/README.md), every command, file key, endpoint and message.
- How it works: [concepts](docs/concepts.md), [the daemon](docs/daemon/README.md), [the intake](docs/intake/README.md).
- Adapters: [Herdr](docs/adapters/herdr.md), [GitHub](docs/adapters/github.md), [Claude Code plugin](docs/adapters/claude-plugin.md).
- Project: [requirements and milestones](docs/prd.md), [CONTRIBUTING.md](CONTRIBUTING.md), [DESIGN.md](DESIGN.md).

## License

MIT. See [LICENSE](LICENSE).
