# A model of an answer's way

[`answers.tla`](answers.tla) is a TLA+ model of a person's answer, from a press on a device to the
text its agent gets, as [waits.md](waits.md#asks-and-answers) and
[outbox.md](outbox.md) describe it. TLC checks it against every order in which pages, the daemon,
its stops, a new revision of the ask and a move of its task can happen, within small bounds. This
page says what it proves, what it leaves out, how to run it and when to change it. It follows
[the claims model](claims-model.md) in its way of working.

## What it models

One ask, and the devices that answer it. A near device's page reaches the ask's own runner and may
hold its answer for an Undo. A far device is on another machine: its answer travels on the log and
takes no hold. Each action names the Rust function it stands for:

- A press, with a hold or without, naming the revision its page showed, maybe an older one. A page
  may send a line again, as after a dropped connection.
- An Undo inside the window, and the hold's time running out.
- `tools::undo::hold`: a call's stored reply comes back again, a call withdrawn first or that held
  already holds nothing, an answer an undo cannot take back holds nothing, and the answer is
  refused now when it would be refused at its deadline.
- `tools::undo::withdraw`, before or after its answer arrived, and `tools::undo::tick`, which
  applies a held answer past its deadline in one transaction.
- `tools::answers::answer` for an answer with no hold, and a far device's `priory.ask.answered`,
  each refused while a held answer waits on the ask's current revision.
- A new revision of the open ask, and a move of its task: a cancel or a revive withdraws the ask
  and its queued prompts.
- For an agent's ask, the outbox: `attempted` before the paste, the agent's input taking the text,
  its `UserPromptSubmit`, the turn's `Stop`, and `uncertain` after a submit that never came.
- For an ask whose answer runs a command, `daemon/actions.rs`: `script::spawn_held` starts a child
  that waits for its release, `state::command_spawned` records it, and then it runs.
- For an outside ask whose approval a request carries: `plan::carried::bind` binds the first
  request read, `plan::carried::check` and `record` pass the task's approval step, and
  `plan::carried::recheck` checks again before the build's run starts.
- A daemon that stops between two transactions, and starts again: `state::uncertain` marks each
  typed prompt no submit confirmed, and an answer's command left running ends `uncertain`.

## What it proves

TLC checks five configs. With 4 workers on a shared desktop:

| Config | What it holds | Distinct states | Depth | Time |
| ------ | ------------- | --------------- | ----- | ---- |
| `answers.cfg` | an agent's ask, two pages of its runner | 150,840 | 23 | 10 s |
| `answers-far.cfg` | an agent's ask, a page here and a device on another machine | 17,178 | 19 | 11 s |
| `answers-command.cfg` | an ask whose answer runs a command | 2,338 | 16 | 7 s |
| `answers-plan.cfg` | an outside ask whose approval two requests name | 20,520 | 18 | 4 s |
| `answers-live.cfg` | liveness, a page here and a device elsewhere, no resend | 5,259 | 17 | 17 s |

Each holds two revisions of the ask, except `answers-command.cfg` with one, one stop of the daemon,
one move of the task, and one resend, except `answers-live.cfg`. In every state they reach:

- `UndoneNeverApplies`: an Undo the page was told worked never applies its answer, so the agent
  never gets it and its command never runs.
- `HeldStands`: an answer whose hold the daemon took applies, unless its ask was asked again or
  withdrawn. A second device's answer, here or elsewhere, is refused meanwhile.
- `NoStaleAnswer`: an answer applies only at the revision it named, while that is the ask's.
- `DeliveredOnce`: the agent's input takes each answer once at most, and one answer of a revision.
- `RunsOnce`: an answer's command runs once at most, and only one answer's command runs, also
  when the daemon stops between its start and its release.
- `CarriedOnce`: a carried approval starts one build at most, and only while the answer still
  stands and its ask is not withdrawn.

And on every behavior of `answers-live.cfg`:

- `HeldEnds`: a held answer that nobody withdrew applies or is refused, also after a stop.
- `AnswerReaches`: an agent's answer that applied reaches the agent, or waits on the desk as
  `uncertain`, unless the task moved first.

Each of these breaks the model on purpose, through its `Mutation` constant, and TLC catches it:

| Mutation | Config | Broken | Steps |
| -------- | ------ | ------ | ----- |
| `no revision check` | `answers.cfg` | `NoStaleAnswer` | 3 |
| `withdraw after the deadline` | `answers.cfg` | `UndoneNeverApplies` | 7 |
| `no waiting check` | `answers-far.cfg` | `HeldStands` | 7 |
| `release before the record` | `answers-command.cfg` | `RunsOnce` | 8 |
| `no recheck` | `answers-plan.cfg` | `CarriedOnce` | 6 |

`withdraw after the deadline` stands for a withdraw that answers `withdrawn` without taking the
write lock, so the tick applies the answer after the page said it was undone.
`release before the record` lets the child run before its process group is recorded: a stop in
between leaves an action with no process, which the next daemon starts again.
`no recheck` starts the build of a task whose approval's ask was dismissed after the step passed.

No mutation breaks `DeliveredOnce` within these bounds: the model's paste always brings its
submit, so the outbox never meets a paste that landed with no `UserPromptSubmit`. The outbox's own
tests hold that case.

## What it found

No fault. Two behaviors differ from what the pages say:

- A withdraw that arrives after the deadline, but before the tick applied the answer, still
  withdraws it, while [waits.md](waits.md#held-answers) says it gets `409`. Both keep the Undo
  honest: the page is told what happened.
- A request that names an outside ask during that ask's hold binds the approval, but the task's
  approval step finds no answer yet, so it asks the person again. The page's 5 s window makes it
  rare.

## What it leaves out

- One ask, and two devices. A third device or a second ask multiplies the states.
- Each device presses once. A second press is a new call, as a second device's.
- The checks of an answer's text, its options, comments on a plan, autopilot and auto answers,
  and leads. An answer here is valid or refused for its revision, its ask's state or a held answer.
- The answers the daemon writes itself and that skip the held answer's check, such as a hold's
  `drop` when its pull request closed: the held answer then meets an answered ask and is refused.
- A prompt the outbox queues again after its paste was lost, and Enters that fail.
- An approval's documents and their hashes, the 72 hours, and another runner's approval post.

## How to run it

With Nix, from `docs/daemon`:

```sh
nix shell nixpkgs#tlaplus -c tlc -workers 4 -config answers.cfg answers.tla
```

Name another config to check it. Set `Mutation` in a config to one of the names above to see TLC
catch it. Delete the `states` folder TLC leaves behind.

## When to change it

A change to `tools/undo.rs`, `tools/answers.rs`, the outbox's states, `daemon/actions.rs`
`start_answers`, or `plan/carried.rs` names this model in its review: either the model still stands
for the code, or the change updates the action that stands for the function it changed, and runs
TLC again.
