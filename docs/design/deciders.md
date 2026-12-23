# Decision models

This page explains how Priory asks a small, fast model typed questions, such as a choice between
three options or a yes or no, and acts on the answers' probabilities. It keeps what the one slice
left to build needs.

Status: partly built. The first slice, triage, and later slices 1 to 4, the person's ask at the
threshold, intake's noise and band, the second confidence for approve-by-confidence, and the
`decision` scorer kind, are built: [decisions.md](../daemon/decisions.md) and
[score.md](../daemon/score.md#a-decision-scorer) describe them, and
[`examples/decisions/`](../../examples/decisions/README.md) is the triage starter. Later slice 5 is
not built.

Principle 2 of the [PRD](../prd.md#principles) does not move: code decides what code can decide,
and models judge. A decision model judges. Priory's code reads its answer against a threshold a
person set, and decides.

## The interface

Built: [decisions.md](../daemon/decisions.md#what-priory-sends-and-reads) describes what a factory
names, what Priory sends and reads, and the key, [calibration](../daemon/decisions.md#calibration)
and [the fallback](../daemon/decisions.md#fallback). [factory.md](../reference/factory.md) lists the
keys, and [trace-schema.md](../trace-schema.md) the records.

## The decision points, in order

Built: [triage](../daemon/decisions.md#triage), [intake](../daemon/decisions.md#intake),
[asks](../daemon/decisions.md#asks) and [a decision scorer](../daemon/score.md#a-decision-scorer).

## The first slice: triage

Built: [decisions.md](../daemon/decisions.md#triage).

## Later slices

1. Built. Triage's `persons-call` at the threshold raises the ask itself
   ([decisions.md](../daemon/decisions.md#triage)).
2. Built. The noise and band of a trigger's `pre` script
   ([decisions.md](../daemon/decisions.md#intake)).
3. Built. The second confidence for approve-by-confidence
   ([decisions.md](../daemon/decisions.md#asks)).
4. Built. The `decision` scorer kind ([score.md](../daemon/score.md#a-decision-scorer)).
5. Not built. The task page and the desk say which items a decision model sorted.

## Open questions

1. **Should the call leave the routing path?** The first slice blocks routing for up to `timeout`
   per feedback item. Feedback arrives a few times an hour, and Jev answers in well under a
   second. Recommendation: keep it inline in the first slice, and move it to a thread when the
   trace's milliseconds show a p95 over one second.
2. **Where do labels come from?** A person writes the first ten cases by hand. The task's `triage`
   holds the agent's classes, which are not a person's. Recommendation: labels from a person only.
   A later verb could turn a feedback item a person sorted into a case.
3. **Should a decision model see untrusted text?** The state is a comment anyone with access to
   the pull request wrote. A decision model generates no text and calls no tool, so a comment can
   at most bend its answer. The costly-miss rule and the threshold bound that, and the item still
   reaches the agent with the next wake. Recommendation: send it, and never send a decision
   model's answer to an agent as an instruction.
