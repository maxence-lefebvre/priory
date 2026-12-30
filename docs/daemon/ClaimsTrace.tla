----------------------------- MODULE ClaimsTrace -----------------------------
(***************************************************************************)
(* Checks a sequence of what the daemon really did against claims.tla.    *)
(* The shuffled test writes the sequence, one record a step: the model's  *)
(* action, its key, and what the state file held after it. TLC looks for  *)
(* a behavior of the model whose states match every record, in order.     *)
(* docs/daemon/claims-trace.md says how to run it.                        *)
(***************************************************************************)
EXTENDS claims, TLC

CONSTANTS
    Trace,  \* the records, as the shuffle's trace module defines them
    Me,     \* the runner the shuffle's daemon is
    Other   \* any other runner, which a record may name as a key's owner

VARIABLE i  \* how many records the behavior matched

traceVars == <<vars, i>>

ASSUME TLCSet(1, 0)

\* What the record says the state file held: the claims of each key and its newest task.
Matches(e) ==
    /\ Len(log') = e.log
    /\ cur'[Me] = e.cur
    /\ \A k \in Keys :
         /\ own'[Me][k] = e.keys[k].own
         /\ hold'[Me][k] = e.keys[k].hold
         /\ pub'[Me][k] = e.keys[k].pub
         /\ task'[Me][k] = e.keys[k].task
         /\ started'[Me][k] = e.keys[k].started

\* Code the model leaves out moved a task: a result, a merge, a revive, a hold. It changes the
\* task's state and runs only, never a claim, a lease or the log.
Outside(e) ==
    /\ task' = [task EXCEPT ![Me] = [k \in Keys |-> e.keys[k].task]]
    /\ started' = [started EXCEPT ![Me] = [k \in Keys |-> e.keys[k].started]]
    /\ pane' = [pane EXCEPT ![Me] = [k \in Keys |-> e.keys[k].task = "running"]]
    /\ UNCHANGED <<log, now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said,
                   reqs, heard, delivered, sends, outcome, applied, refused, faults, gifts, says,
                   lateStart, sayVars, offerVars, drained>>

\* runners::outbox::adopt, inside the tick: a claim for an active task whose key no claim holds,
\* or whose claim the log holds as ended, as after a revive. The model has no revive.
Adopt(e) ==
    /\ up[Me] /\ ~Behind(Me)
    /\ own[Me][e.k] \in {None, Me}
    /\ own[Me][e.k] = Me => hold[Me][e.k] = "ended"
    /\ Active(Me, e.k)
    /\ sends' = [sends EXCEPT ![Me] =
           Queue(@, Msg("claim", e.k, Me, None, FALSE, Len(log) + 1, "none", Clock(Me)))]
    /\ UNCHANGED <<log, now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said,
                   task, started, reqs, heard, delivered, pane, outcome, applied, refused, faults,
                   gifts, says, lateStart, sayVars, offerVars, drained>>

Step(e) ==
    CASE e.a = "Request" -> Request(e.k)
      [] e.a = "ReadRequest" -> ReadRequest(Me)
      [] e.a = "ReadClaim" -> ReadClaim(Me)
      [] e.a = "ReadHeld" -> ReadHeld(Me)
      [] e.a = "ReadAlive" -> ReadAlive(Me)
      [] e.a = "Tick" -> Tick(Me)
      [] e.a = "Flush" -> Flush(Me)
      [] e.a = "Reserve" -> Reserve(Me, e.k)
      [] e.a = "StartRun" -> StartRun(Me, e.k)
      [] e.a = "Crash" -> Crash(Me)
      [] e.a = "Restart" -> Restart(Me)
      [] e.a = "Advance" -> Advance
      [] e.a = "Outside" -> Outside(e)
      [] e.a = "Adopt" -> Adopt(e)

TraceInit == Init /\ i = 0

TraceNext ==
    /\ i < Len(Trace)
    /\ Step(Trace[i + 1])
    /\ Matches(Trace[i + 1])
    /\ i' = i + 1

TraceSpec == TraceInit /\ [][TraceNext]_traceVars

\* Prints each new record a behavior matched, so a refused trace names its first refused record.
Reached == IF i > TLCGet(1) THEN TLCSet(1, i) /\ PrintT(<<"matched", i>>) ELSE TRUE

\* TLC breaks this once a behavior matched every record: then the model allows the trace.
Unmatched == i < Len(Trace)

=============================================================================
