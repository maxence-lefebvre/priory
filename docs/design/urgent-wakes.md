# Urgent wakes

This page explains how a task in a high band gets room at once, by stopping a run of a lower band
at the end of its turn. It keeps the slices that are not built and their open questions.

Status: partly built. The first slice and later slices 1 (`[queue] age`) and 2 (`wake_band`) are
built. Later slices 3 to 5 are not built.

## The model

Built: [room.md](../daemon/room.md#urgent-wakes) describes which runs an urgent wake marks, what is
never stopped, what happens at the turn end and what the desk shows.
[runs.md](../daemon/runs.md#aging) describes `[queue] age`, and
[runs.md](../daemon/runs.md#wake-band) describes `wake_band`.

## Later slices

1. Built: `[queue] age`. [runs.md](../daemon/runs.md#aging) describes it.
2. Built: `wake_band` on a workflow. [runs.md](../daemon/runs.md#wake-band) describes it.
3. Not built. A stop inside a turn, after the head has waited a set time. See open question 1.
4. Not built. A count of stops on the web Desk, from a design a person reviewed.
5. Not built. A hand-over in a factory of several runners: give the head to a runner with room
   before stopping a run here. See open question 2.

## Open questions

1. **Should Priory stop a run inside a turn?** A turn can last hours, and an alarm should not wait
   that long. Sending the harness its interrupt key would end the turn early, and the keyboard
   endpoint already sends keys to a pane. But a command may be half done, and Claude Code's hook
   documentation says `Stop` does not run after a user interrupt, so the daemon would have to end
   the run by itself. Nobody has checked that by hand. A turn end is the only stop point today
   because no tool call is half done there and the conversation on disk is whole. Recommendation:
   read the wait in `factory.run.preempted` for a month, and build slice 3 with
   `[queue] preempt_after = "10m"` only if heads often wait longer.
2. **Should the head move to another runner instead?** In a factory of several runners, another
   machine may have room, and `priory give` moves a task. A move costs a clone and loses the local
   session of a woken task. Recommendation: later, for new tasks only, once a factory of several
   runners has used urgent wakes for a while.
3. **Which band wins when two triggers match one issue?** A focus trigger and a general trigger
   can both match, and each publishes a request. The first one the daemon reads creates the task
   with its band. This note did not trace what happens to the second. Recommendation: a later
   request for an active key that names a higher band raises the task's band, and never lowers
   it. Check the routing first, and write the rule in [routing.md](../daemon/routing.md).
4. **Should a load shortage stop a run?** Load is not declared per agent, so the daemon cannot tell
   which run to stop or whether stopping it helps. Recommendation: no, until runs report their own
   use.
