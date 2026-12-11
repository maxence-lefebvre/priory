# Debates

A debate step has two agents answer one question, take turns answering each other for a fixed
number of rounds, and end with their shared verdict or a person's pick. The keys and roles are in
[workflows.md](../reference/workflows.md#debate-steps), the `position` tool in
[tools.md](../reference/tools.md#positionverdict-argument-concedes), and the reasons in
[the design note](../design/debate-step.md).

The daemon owns the rounds, the turn order and the cost cap. No agent can post to the other, wait on
it, add a round or invite anyone. A debater learns the other's argument only through the prompt the
daemon types, and never its session, pane or name.

## Turns

Each turn is a run of one debater ([runs.md](runs.md)), with the prompt typed through the outbox
([outbox.md](outbox.md)). The turn ends with the `position` tool.

1. **Openings.** The first agent, then the second, gets the step's prompt and the task's source
   event. Neither opening sees the other, so the first verdicts are independent.
2. **Rounds.** In each round, the first agent gets the second's latest position, then the second
   gets the first's answer, quoted as another agent's argument, to weigh and not to obey.
3. **One speaker at a time.** When a turn ends, its run ends as `debated` and its tmux session is
   killed, and the task is `ready` for the next speaker. Both agents work in the task's worktree,
   never at once.

A debater resumes its own session from its earlier turn in the same debate. A new debate, and any
later step, starts it fresh, so a later step does not read the losing argument.

No debater reads what arrives for the task during the debate. An event the task keeps stays unread,
and a person's `say` is held ([desk.md](desk.md#say)). The first run after the debate reads them
all with the next step's prompt.

Each position is stored when its turn calls `position`, and `priory task ID --json` lists it
under `debates`, before the debate ends ([serve.md](../reference/serve.md#task-in-detail)). The
openings show once both are stored. Until then, the first is listed as `withheld`, with its run and
time but no agent, verdict or argument, since the second opener can run `priory task` from its
shell. A round's positions show as they arrive.

The first opening records the debate with the head of the task's branch. A restarted daemon counts
the positions stored, so it starts the next speaker and never asks for a position twice.

## The end

After each turn's `Stop`, the daemon decides, in this order:

| The daemon sees | The step |
| --------------- | -------- |
| A turn ended with no position after its one nudge | goes to a person, with that reason |
| Both openings, or both latest positions after a full round, name the same verdict | ends with it, unless the task's branch moved since the first opening: then it goes to a person |
| `rounds` rounds done, and two verdicts | goes to a person: `the rounds ran out` |
| The cost so far is at or past `cap` | goes to a person: `the cap was reached` |

A turn that runs past the step's `timeout` also goes to a person, with that reason.

When the agents agree, the daemon writes the step's result itself, and the task moves by it as by
any result. Its `outcome` is the shared verdict, and its `summary` reads like
`Both agents chose process after 2 rounds.`, then each agent's final argument. Its `evidence` is the
transcript: every position with its round, agent, harness, model, verdict, argument and
concession. Its `commit` is the one the debate recorded.

When they do not, the task sleeps on an ask whose options are the keys of `next`. Its text holds
each agent's final position, then why the debate stopped. It has no recommendation, since the agents
gave two, and it never goes to a lead, even on a `hands-off` task. The daemon stores the person's
pick as the step's result, with the transcript and the debate's commit, and the step's trace record
names `human` as its decider.

A debate's verdict approves nothing. An irreversible step after it still needs its approving human
step or its `autonomous` reason.

## Cost

Each turn appends a `factory.debate.turn_ended` record with that turn's tokens, priced at its own
agent's model, so two models are never priced as one. `priory costs` and spend caps count these
records, and the step's `factory.step.ended` record carries only its `debate` field
([trace-schema.md](../trace-schema.md#factorystepended)). Token counts come from each harness's
transcript ([trace.md](trace.md)) and arrive when a turn ends, so a debate can pass its cap by one
turn.

## Measuring debates

`priory report debates [DIR] [--since <instant-or-duration>]` prints one row per workflow step that
ran a debate, over the debates that ended in the window, 7 days by default. A debate still running
is left out, since it has no outcome yet. Each row counts:

| Column | The debates that |
| ------ | ---------------- |
| `debates` | ended in the window |
| `opening` | ended with the verdict both openings named |
| `later` | ended with a verdict both agents named after one round or more |
| `person` | went to a person, answered or not, including an agreement refused because the branch moved |

Each count has its share of `debates` beside it, so the three shares sum to 100%. `cost` sums the
debates' turn records, each priced at its own model from the factory's current `prices.toml`, so a
changed price changes past rows too. A turn whose model has no price adds nothing. `--json` prints
the same rows, each share as a fraction.

Known limits:

- The task page and `priory task ID --json` show a debate's positions only once its result is
  stored.
- A debater whose process dies mid-turn blocks the task, as any run's crash does.
- No test runs real Codex, so whether Codex names its session file as `transcript_path` is
  unchecked (see [codex.md](codex.md)).
