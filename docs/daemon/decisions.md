# Decision models

A decision model is a command that answers typed questions with a probability for each option,
such as TypeSafe's Jev. The daemon asks one before it routes a person's feedback on a task. It
settles the feedback when the model is sure it asks the agent for nothing, and asks the person
directly when the model is sure the feedback is the person's call. A factory names it in
[`[decisions.triage]`](../reference/factory.md#decisionstriage), and
[the design note](../design/deciders.md) explains the choices behind it.

## Triage

Before it routes an event, the daemon removes any `decided` field the event arrived with, then
asks the triage model when all of these hold:

- the event is a [feedback item](../reference/tools.md#review-feedback) the agent would sort;
- its author is not an outsider (see [routing.md](routing.md));
- a task that is not done owns or subscribes to the resource it is on. Feedback on a done task
  reopens it, so it is never settled;
- the factory names `[decisions.triage]`.

The model gets the item's event type, body, file path and review state, and one `choice` question
among `trivial`, `persons-call` and `nothing-to-do`. When it answers `nothing-to-do` at or above
`threshold`, the daemon marks the event `decided`, and the item settles. It fires no wait and no
checks gate, and wakes no task that subscribes to it. It stays unread, and the Inbox does not list
it as unheard. The next prompt that wakes the task for another reason carries it, and a running
task reads it at once. The task's next result records it as `nothing-to-do`, unless the agent's
`feedback` gives it a class of its own.

When the model answers `persons-call` at or above `threshold` and every task the item reaches is
asleep, the daemon marks the event `decided` and raises one ask on each of those tasks, with no
run. The ask quotes the item's author, URL and body, escaped, with a body over 400 characters cut
and ended with `…`. It names the model's probability and the threshold. It takes a written answer
or a dismissal, as an agent's ask about a persons-call does. The item fires no wait and no gate.
The ask is named `triage-<event>-<task>`, so a redelivered event raises no second one.

While the ask is open, the item stays out of the task's prompts. A prompt that wakes the task for
another reason, such as a check run or another comment, says instead that the person's call on the
item's URL is pending. The person's answer, or the dismissal, wakes the task as an agent's ask does,
and that prompt carries the item. The task's next result records it as `persons-call`, with no ask
needed from the agent.

Any other answer leaves the item to the agent to sort.

## What Priory sends and reads

The daemon runs `run` with `sh -c` in the factory's folder, writes the question on stdin and reads
the answer from stdout, both as JSON in the shape of Jev's System One API:

```json
{"state": {"kind": "github.pull_request.comment", "body": "Thanks, looks good."},
 "questions": {"triage": {"type": "choice", "instructions": "How should the agent that wrote this pull request treat this feedback?",
   "criteria": {"trivial": "...", "nothing-to-do": "...", "persons-call": "..."}}}}
```

When the task has an [`intent` or `noop`](../reference/triggers.md#intent-and-noop), the state
carries them too, so the model can weigh the item against what the task is for. Calibration cases
carry neither. An item whose state is over 16 KB is not sent. The command sees only `PATH`,
`HOME` and the variable `key_env` names.

The answer names its `model` and, under `answers.triage`, a `choice` and its `probabilities`, as
[`examples/decisions/jev.py`](../../examples/decisions/jev.py) does for Jev. It counts when it
names a model, picks one of the options, and gives that option a probability from 0 to 1.

## Calibration

The model's answers count only once it sorted a person's labeled cases as the person did.
`priory calibrate triage` ([cli.md](../reference/cli.md)) asks the model each case of the
`evaluation` file, prints one row per case and the agreement, and appends a
`factory.decision.calibrated` record ([the trace schema](../trace-schema.md#factorydecisioncalibrated)).
The record holds a SHA-256 of the evaluation file, and one over `run`, Priory's question and each
file `run` names in the factory's folder. A script outside the folder, or a module it imports, is
not hashed: name the script by its path in the folder.

The point counts as calibrated while the latest record that matches `run`, the evaluation file
and `threshold` as they are now:

- has an agreement of at least `agreement`;
- has no miss: no case labeled `trivial` or `persons-call` that the model sorted `nothing-to-do`
  at the threshold, since that item would have been kept from the agent.

A calibration with a failed call, or answered by two models, stores nothing. The daemon acts only
on the calibrated `model`, so an alias that moves to a new release needs a new calibration.

## Fallback

When the daemon does not act, the item reaches the agent as it would with no model, and the
`why` of a `factory.decision.answered` record
([the trace schema](../trace-schema.md#factorydecisionanswered)) says why. The daemon makes no
call when the point is `not calibrated: ...`, when `the day's <n> calls are spent` (failed calls
count against `daily_calls`), or when `the item is over 16384 bytes`. A call fails with
`<key_env> is unset`, `cannot run it: ...`, `it exited <code>: ...` or `it was killed: ...` (the
first line of stderr, cut to 200 characters, with the key's value masked), `it ran past <n>s`
(Priory kills its process group), or `the answer ...`. Priory does not act on an answer
`answered by <model>, calibrated on <model>`, `under the threshold <n>`, or with
`Priory leaves trivial to the agent`, or a `persons-call` while
`task <id> is <state>: its agent asks`, since a task that is awake reads the item at once. The
call runs while the daemon routes events, so
a slow call delays the events behind it, by `timeout` at most (see [the daemon](README.md)).
