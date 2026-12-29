------------------------------- MODULE passes -------------------------------
(***************************************************************************)
(* The daemon's pass: woken by a message, paced by its clock, and a phase *)
(* that keeps what it computed until a table it read changes.             *)
(* docs/daemon/passes-model.md says what this proves and how to run it.   *)
(* Each action names the Rust function it stands for, in                  *)
(* crates/priory-core/src/daemon unless the path says otherwise.          *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets

CONSTANTS
    Every,      \* pacing::EVERY in ticks: the longest gap between the starts of two passes
    Woken,      \* pacing::WOKEN in ticks: the shortest gap after a pass a message woke
    PassMax,    \* the longest a pass takes, in ticks
    Recompute,  \* watches::RECOMPUTE in ticks: kept lists stand at most this long; 0 for never
    DueAware,   \* TRUE: a kept phase also runs once the next due time it computed passed
    Notices,    \* TRUE: the log's notices wake the pass (wake::listen); FALSE: they are off
    MaxTime, MaxMessages, MaxWrites, MaxDues, MaxFails,
    MessageBound, WriteBound, DueBound  \* the waits the invariants allow, in ticks

ASSUME Every \in Nat \ {0} /\ Woken \in 1..Every /\ PassMax \in Nat \ {0}

VARIABLES
    now,       \* the clock
    pc,        \* where the loop is: "wait", "drain", "marks", "phase" or "end"
    began,     \* when the last pass began
    woken,     \* a wake line arrived for the next pass (pacing::Pass::Woken)
    pending,   \* wake::PENDING: a wake line was sent and not read yet
    arrived,   \* the time each message reached the log, in log order
    read,      \* how many messages the daemon read: its cursor
    count,     \* table_revisions.value of the table the phase reads
    marks,     \* the count Marks::read gave this pass
    written,   \* the time of each row written to that table, by any process
    dues,      \* for each row, the time its work falls due, or 0 when it has none
    kept,      \* the phase's kept result: the rows it saw, its count, when, or none
    seen,      \* the rows the phase's last result holds
    handled,   \* the rows whose due work the phase did
    fails,     \* failed passes so far
    failed     \* the pass now under way failed

vars == <<now, pc, began, woken, pending, arrived, read, count, marks, written, dues, kept, seen,
          handled, fails, failed>>

NoKept == [count |-> -1, at |-> -1, next |-> -1]

Rows == 1..Len(written)

\* The first due time after `at` of the rows that exist: what a due-aware phase keeps.
NextDue(at) ==
    LET later == {dues[r] : r \in {r \in Rows : dues[r] > at}}
    IN IF later = {} THEN -1 ELSE CHOOSE t \in later : \A u \in later : t <= u

\* pacing::Pace::wait: the next pass starts `WOKEN` after the last one began when a message woke
\* it, else `EVERY` after it. A drain reads the log to its end, so no pass is behind.
BeginDue ==
    \/ woken /\ now >= began + Woken
    \/ now >= began + Every

Init ==
    /\ now = 0 /\ pc = "drain" /\ began = 0 /\ woken = FALSE /\ pending = FALSE
    /\ arrived = <<>> /\ read = 0
    /\ count = 0 /\ marks = 0 /\ written = <<>> /\ dues = <<>>
    /\ kept = NoKept /\ seen = {} /\ handled = {}
    /\ fails = 0 /\ failed = FALSE

-----------------------------------------------------------------------------
\* The clock moves. While the loop waits, never past the start of a pass that is due; in a pass,
\* never past PassMax after it began.
Advance ==
    /\ now < MaxTime
    /\ IF pc = "wait" THEN ~BeginDue ELSE now < began + PassMax
    /\ now' = now + 1
    /\ UNCHANGED <<pc, began, woken, pending, arrived, read, count, marks, written, dues, kept,
                   seen, handled, fails, failed>>

\* Another machine or the intake appends a message to the log. Its notice sends a wake line,
\* only one while one waits: wake::listen.
Message ==
    /\ Len(arrived) < MaxMessages
    /\ arrived' = Append(arrived, now)
    /\ pending' = Notices
    /\ woken' = (woken \/ (Notices /\ ~pending))
    /\ UNCHANGED <<now, pc, began, read, count, marks, written, dues, kept, seen, handled, fails,
                   failed>>

\* Any process writes a row of the table: the daemon, the server or a CLI. Its trigger counts the
\* change in table_revisions in the same commit. The row may carry a time its work falls due.
Write(due) ==
    /\ Len(written) < MaxWrites
    /\ due > 0 => Cardinality({r \in Rows : dues[r] > 0}) < MaxDues
    /\ written' = Append(written, now)
    /\ dues' = Append(dues, IF due = 0 THEN 0 ELSE now + due)
    /\ count' = count + 1
    /\ UNCHANGED <<now, pc, began, woken, pending, arrived, read, marks, kept, seen, handled, fails,
                   failed>>

\* The loop starts the next pass: the wake line it read, wake::woken, clears PENDING.
Begin ==
    /\ pc = "wait" /\ BeginDue
    /\ pc' = "drain" /\ began' = now
    /\ woken' = FALSE /\ pending' = FALSE
    /\ UNCHANGED <<now, arrived, read, count, marks, written, dues, kept, seen, handled, fails,
                   failed>>

\* serving.rs drains the log to its end, one transaction a message. A locked state file fails the
\* pass, which then tries again `EVERY` after it began (pacing::Pace::after_lock).
Drain ==
    /\ pc = "drain"
    /\ \/ /\ read' = Len(arrived) /\ pc' = "marks" /\ UNCHANGED <<fails, failed>>
       \/ /\ fails < MaxFails /\ fails' = fails + 1 /\ failed' = TRUE
          /\ pc' = "end" /\ UNCHANGED read
    /\ UNCHANGED <<now, began, woken, pending, arrived, count, marks, written, dues, kept, seen,
                   handled>>

\* shared::tables::Marks::read, before the phase reads its tables.
Marks ==
    /\ pc = "marks"
    /\ marks' = count
    /\ pc' = "phase"
    /\ UNCHANGED <<now, began, woken, pending, arrived, read, count, written, dues, kept, seen,
                   handled, fails, failed>>

\* watches::lists: the kept result stands while the count is the one it was computed at, and for
\* at most `Recompute`. A due-aware phase also runs once the next due time it computed passed.
Stands ==
    /\ kept # NoKept
    /\ kept.count = marks
    /\ Recompute = 0 \/ now - kept.at < Recompute
    /\ DueAware => (kept.next = -1 \/ now < kept.next)

\* The phase: it skips while its kept result stands, else reads the table now, with every row
\* any process committed by then, and does the work of each row that fell due. A read that fails
\* keeps the old result, as `lists` returns before it stores one.
Phase ==
    /\ pc = "phase"
    /\ IF Stands THEN
          /\ UNCHANGED <<kept, seen, handled, fails, failed>>
       ELSE
          \/ /\ kept' = [count |-> marks, at |-> now, next |-> NextDue(now)]
             /\ seen' = Rows
             /\ handled' = handled \cup {r \in Rows : dues[r] > 0 /\ dues[r] <= now}
             /\ UNCHANGED <<fails, failed>>
          \/ /\ fails < MaxFails /\ fails' = fails + 1 /\ failed' = TRUE
             /\ UNCHANGED <<kept, seen, handled>>
    /\ pc' = "end"
    /\ UNCHANGED <<now, began, woken, pending, arrived, read, count, marks, written, dues>>

\* The pass ends. A wake line that came during the pass waits for the next one (wake::seen).
End ==
    /\ pc = "end"
    /\ pc' = "wait"
    /\ failed' = FALSE
    \* After a failed pass the loop takes no line before the retry: Pace::takes_lines.
    /\ woken' = (woken /\ ~failed)
    /\ UNCHANGED <<now, began, pending, arrived, read, count, marks, written, dues, kept, seen,
                   handled, fails>>

Next == Advance \/ Message \/ Write(0) \/ Write(1) \/ Write(2) \/ Begin \/ Drain \/ Marks \/ Phase
        \/ End

Spec == Init /\ [][Next]_vars /\ WF_vars(Begin \/ Drain \/ Marks \/ Phase \/ End)

-----------------------------------------------------------------------------
\* The waits, measured at every state: the oldest message not read, row not seen and due work not
\* done.
MessageWait == \A i \in 1..Len(arrived) : i > read => now - arrived[i] <= MessageBound
WriteWait == \A r \in Rows : r \notin seen => now - written[r] <= WriteBound
DueWait == \A r \in Rows : (dues[r] > 0 /\ dues[r] <= now /\ r \notin handled)
                              => now - dues[r] <= DueBound

Waits == MessageWait /\ WriteWait /\ DueWait

=============================================================================
