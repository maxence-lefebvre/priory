# Concepts

This page explains the terms Priory uses, one definition per term, each with the page that covers
it in depth. The first group follows the Concepts table of the [PRD](prd.md#concepts), in its
order. The second group names the parts of a factory that build on them.

The drawing shows how a task moves, from an event to `done`. The terms below name its parts.

![How a task moves, from top to bottom. GitHub, Linear, Slack and schedules reach the intake, and a webhook or a request you type goes straight to the log. The daemon finds the task each message concerns, and a task request creates a task or joins the active one. A run starts a model step's agent in the task's git worktree and a tmux session. The agent ends its turn with result, wait or ask. A result picks the next step, done or stop. A wait or an ask puts the task to sleep until an event or a person's answer wakes it, and the next run resumes the agent's session.](images/diagrams/task-flow.svg)

## The core terms

**Factory.** The folder of files that defines everything else: `factory.toml`, `agents/`,
`workflows/`, `triggers/` and `runners/`, plus optional files such as `views/`, `memories/` and
`skills/`. Changing the factory is a pull request. See [docs/reference/](reference/README.md).

**Agent.** Who runs a model step: a harness, a model, an effort, MCP servers, skills and a prompt.
See [agents.md](reference/agents.md).

**Runner.** A machine that runs agents, named by its Tailscale hostname. See
[runners.md](daemon/runners.md).

**Trigger.** One event source, a filter and the workflow its events start. Its `key` says which
events are the same work, and a factory holds at most one active task per key. See
[docs/intake/README.md](intake/README.md) and [triggers.md](reference/triggers.md).

**Workflow.** A graph of steps a task goes through. A `model` step runs an agent, a `human` step
asks a person and a `code` step runs a built-in action such as `open-pr`. Each outcome leads to the
next step, `done` or `stop`. See [workflows.md](reference/workflows.md) and
[tools.md](daemon/tools.md).

**Task.** One unit of work, from its event to `done`, `failed` or `dropped`. See
[runs.md](daemon/runs.md).

**Run.** One agent process working on a task's step, from its start to its sleep or exit. A task
can have many runs. See [runs.md](daemon/runs.md).

**Cloud run.** A run in a Claude cloud session on Anthropic's machines, for an agent with
`harness = "claude-cloud"`. It cannot ask, and it ends its step by pushing a branch Priory names.
See [cloud.md](daemon/cloud.md).

**Session.** An agent's conversation. It survives the runs that resume it. See
[sessions.md](daemon/sessions.md).

**Event.** Something that happened: a poll result, a webhook, a schedule or a person's answer. See
[events.md](reference/events.md).

**Intake.** The process that polls sources, matches triggers and publishes events. Webhooks reach
the log without it. See [docs/intake/README.md](intake/README.md).

**Inbox.** The durable list of events, each routed to the task it concerns. `priory inbox
--unrouted` lists the events that reached no task. See [routing.md](daemon/routing.md).

**Desk.** Everything that waits on a person, in one list: asks, blocked and failed tasks, reports
and banners. See [desk.md](daemon/desk.md).

**Wait.** The conditions an agent names before it sleeps. A waiting agent has no process. See
[waits.md](daemon/waits.md).

**News.** An event that may end a task's work, such as its issue marked a duplicate, handed to its
run during a turn. See [routing.md](daemon/routing.md#news-during-a-turn).

**Ask.** A question to a person, with options, a recommendation and a trade-off. The task sleeps
until the answer. See [asks.md](daemon/asks.md).

**Autopilot.** A window, set with `priory autopilot on`, in which the daemon answers eligible asks
in a person's place and reports what it answered. See [waits.md](daemon/waits.md#autopilot).

**Result.** The immutable record of a run's outcome and its evidence. It picks the task's next
step. See [waits.md](daemon/waits.md).

**Trace.** One record per step: its decider, effect, outcome, tokens and time. `priory report`
reads them, and the daemon can export them as OpenTelemetry spans. See [trace.md](daemon/trace.md)
and [trace-schema.md](trace-schema.md).

**View.** A layout of panels that shows the factory and acts on it, in the web view. See
[views.md](reference/views.md).

**Queue.** The tasks waiting for a run, in band order (`blocker`, `now`, `today`, `later`), then a
person's order, then age. A run starts only when its machine has room. See
[runs.md](daemon/runs.md#queue) and [room.md](daemon/room.md).

**Lane.** A `<team>/<theme>` label, such as `core/intake`, that groups tasks in views and reports.
See [lanes.md](reference/lanes.md).

**Relation.** How one task relates to another: it builds on, fixes, takes up or relates to it. See
[relations.md](daemon/relations.md).

**Batch.** A set of issues that one planning task orders into tasks under one ask. See
[batches.md](daemon/batches.md).

**Pattern.** The tasks that stopped at one step for the same reason, kept as one desk item. See
[patterns.md](daemon/patterns.md).

**Label.** A `key=value` pair, such as `project=oss`, that a trigger or a request sets on a task.
It differs from the marks `priory label` writes and from a GitHub issue's labels. See
[runners.md](daemon/runners.md#placing-tasks-with-filters).

**Runner filter.** A runner's rule on labels, such as `!project=oss`, with optional days and hours.
A runner claims only the tasks its filters accept. See
[runners.md](daemon/runners.md#placing-tasks-with-filters).

**Diocese.** An always-on VM that holds what every runner shares: the log, the intake, the traces
and an MCP gateway for cloud runs. It runs no agent. See [diocese.md](design/diocese.md).

**Journal.** The entries and documents one trigger keeps between its runs, on the log, so the next
run finds them on any runner. See [docs/journals.md](journals.md).

**Abbot.** An unattended assistant with a name and an avatar. Priory wakes it on its intakes,
it acts on reversible work and asks before the rest, within its own spend caps. See [abbots.md](design/abbots.md).

## Terms that build on them

**Intervention.** A trigger's `intervention` sets how much a person steps in: `plan` makes a person
approve each plan, and `hands-off` lets a lead agent answer the task's asks first. See
[triggers.md](reference/triggers.md#intervention-and-lead).

**Auto-answer.** A trigger's `auto_answer` lets the daemon answer an ask with the agent's own
recommendation when the agent states enough confidence. It never answers an approval. See
[waits.md](daemon/waits.md#answered-by-auto).

**Staged trigger.** A trigger whose tasks run as a trial: the model steps run, and no irreversible
step does. See [tools.md](daemon/tools.md#staged-tasks).

**Later check.** A held task that an agent leaves with `check_later`, so its own task can end done
and a check still runs at a date, or a delay after a deploy. Its workflow file names the check's workflow. See
[tools.md](reference/tools.md#check_latertitle-text-when).

**Debate step.** A step in which two agents answer one question in turns and end with a shared
verdict or a person's pick. See [debates.md](daemon/debates.md).

**Recipe.** A repository's commands that prepare and clean up its worktrees. See
[runs.md](daemon/runs.md#recipes).

**Review limit.** The number of pull requests waiting for a person past which new starts wait. See
[runs.md](daemon/runs.md#review-limit).

**Urgent wake.** A setting that lets a task in a band you name stop a lower band's run at the end
of its turn. See [room.md](daemon/room.md#urgent-wakes).

**Health.** The daemon's check, every second, of each run for an unexpected exit, a timeout or a
permission prompt. A crashed run gets one repair attempt. See [health.md](daemon/health.md).

**Spend cap.** The most a task, a trigger, a lane or the factory may spend, in dollars, per task,
day or week. Past it, new runs wait. See [spend.md](daemon/spend.md).

**Skill.** A folder of instructions an agent follows when its description fits the task. See
[skills.md](daemon/skills.md).

**Memory.** One fact in one file. An agent proposes one with `remember`, a
[nightly dream](setting-up-a-nightly-dream.md) proposes them from the day's tasks, and a person
accepts each before other runs get it. See [skills.md](daemon/skills.md#memories).

**Scorer.** A check that grades a finished run. A `judge` scorer asks a model, and counts only once
it agrees with a person's labels. See [score.md](daemon/score.md).

**Gate.** A scorer that refuses a step's result when it fails. See [score.md](daemon/score.md).

**Benchmark.** A replay of past tasks that compares two commits of the factory. See
[bench.md](daemon/bench.md).

**Evidence.** Screenshots and recordings a run attaches to its result, so a person sees the change
work before reading the diff. See [evidence.md](daemon/evidence.md).

**Decision model.** A command that answers a typed question with a probability for each option.
Once it agrees with a person's labels, it settles review feedback that asks the agent for nothing.
See [decisions.md](daemon/decisions.md).

**Consult.** A run's question to an investigator, an agent that only reads with MCP servers of its
own. The answer comes back in the run's next prompt. See
[tools.md](daemon/tools.md#consulting-an-investigator).

**Connector.** An MCP server a person connects once in claude.ai. An agent names the ones its runs
get in `connectors`. See [agents.md](reference/agents.md#connectors).

**Repository readiness.** A score, from `priory check --repo PATH`, of what an unattended agent
needs from a repository. See [readiness.md](reference/readiness.md).
