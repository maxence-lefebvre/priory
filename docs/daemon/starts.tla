------------------------------- MODULE starts -------------------------------
(***************************************************************************)
(* A start that makes its task's worktree on a thread: the `starts` row,  *)
(* the thread and its git, a cancel, a hold, a give, a stop, and a        *)
(* release before 264 that ignores the row.                               *)
(* docs/daemon/starts-model.md says what this proves and how to run it.   *)
(* Each action names the Rust function it stands for, in                  *)
(* crates/priory-core/src/daemon unless the path says otherwise.          *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS
    MaxFaults,   \* how many times a daemon stops
    MaxOld,      \* how many times a release before 264 starts on the state file
    MaxEdits,    \* how many times someone changes the folder while no daemon runs
    MaxHolds,    \* how many times a person holds the task
    Mutation     \* "none" as in the code; a name puts back an older form of the code

VARIABLES
    daemon,    \* which daemon runs: "none", "new" or "old"
    booting,   \* the new daemon has not run Making::recover yet
    task,      \* tasks.state: "queued", "held", "blocked", "running" or "dropped"
    row,       \* the `starts` row is there
    rowRuns,   \* starts.runs: the runs of the task when the row was written
    runs,      \* how many runs of the task started
    git,       \* the add's git process: "none", "writing" or "done"; it outlives a daemon
    thread,    \* the thread that waits for git, in the new daemon's memory: "none", "making",
               \* "done" or "failed"
    folder,    \* the worktree folder: "absent", "half", "whole", or "odd" when something else
               \* is in it, as a commit on a detached HEAD
    recorded,  \* making::found recorded the folder's add, and the setup it owes
    failed,    \* Making.failed: why the task's next start blocks, in memory
    stale,     \* Making.stale: a row whose folder a later pass clears again, in memory
    halfRun,   \* a new daemon started a run on a folder no add of it recorded (history)
    oldHalf,   \* a release before 264 did (history)
    usedThenRemoved, \* a folder a run used went to the trash (history)
    used,      \* a run used the folder now there
    faults, olds, edits, holds

vars == <<daemon, booting, task, row, rowRuns, runs, git, thread, folder, recorded, failed, stale,
          halfRun, oldHalf, usedThenRemoved, used, faults, olds, edits, holds>>

Waits == task = "queued"
Ended == task = "dropped"

Init ==
    /\ daemon = "new" /\ booting = FALSE
    /\ task = "queued" /\ row = FALSE /\ rowRuns = 0 /\ runs = 0
    /\ git = "none" /\ thread = "none" /\ folder = "absent" /\ recorded = FALSE
    /\ failed = FALSE /\ stale = FALSE
    /\ halfRun = FALSE /\ oldHalf = FALSE /\ usedThenRemoved = FALSE /\ used = FALSE
    /\ faults = 0 /\ olds = 0 /\ edits = 0 /\ holds = 0

Up == daemon = "new" /\ ~booting

-----------------------------------------------------------------------------
\* starts.rs worktree_of finds no folder: Making::begin writes the row and starts the thread.
Begin ==
    /\ Up /\ Waits /\ ~row /\ ~failed /\ folder = "absent" /\ thread = "none" /\ git = "none"
    /\ row' = TRUE /\ rowRuns' = runs
    /\ thread' = "making" /\ git' = "writing"
    /\ UNCHANGED <<daemon, booting, task, runs, folder, recorded, failed, stale, halfRun, oldHalf,
                   usedThenRemoved, used, faults, olds, edits, holds>>

\* The thread's git writes the folder, then ends, and the thread with it. A failed add leaves no
\* folder. Git outlives a daemon that stopped, and nothing waits for it then.
Write ==
    /\ git = "writing"
    /\ \/ folder = "absent" /\ folder' = "half" /\ UNCHANGED <<git, thread>>
       \/ folder' = "whole" /\ git' = "none"
          /\ thread' = IF thread = "making" THEN "done" ELSE thread
       \/ folder' = "absent" /\ git' = "none"
          /\ thread' = IF thread = "making" THEN "failed" ELSE thread
    /\ UNCHANGED <<daemon, booting, task, row, rowRuns, runs, recorded, failed, stale, halfRun,
                   oldHalf, usedThenRemoved, used, faults, olds, edits, holds>>

\* Making::collect: a finished thread's worktree is recorded and its row dropped in one
\* transaction; a failure is kept for the start.
Collect ==
    /\ Up /\ thread \in {"done", "failed"}
    /\ thread' = "none"
    /\ row' = FALSE
    /\ recorded' = (thread = "done")
    /\ failed' = (thread = "failed" /\ ~Ended)
    /\ UNCHANGED <<daemon, booting, task, rowRuns, runs, git, folder, stale, halfRun, oldHalf,
                   usedThenRemoved, used, faults, olds, edits, holds>>

\* The queue admits the task: state/admission.rs skips it while its row is there. The start
\* blocks on a failure it was kept; else runtime::worktree takes a folder that is there as kept,
\* with no setup, and the run starts.
Start ==
    /\ Up /\ Waits /\ ~row /\ thread = "none"
    /\ folder # "absent" \/ failed
    /\ IF failed THEN
          /\ task' = "blocked" /\ failed' = FALSE
          /\ UNCHANGED <<runs, halfRun, used>>
       ELSE
          /\ task' = "running" /\ runs' = runs + 1 /\ used' = TRUE
          /\ halfRun' = (halfRun \/ ~recorded)
          /\ UNCHANGED failed
    /\ UNCHANGED <<daemon, booting, row, rowRuns, git, thread, folder, recorded, stale, oldHalf,
                   usedThenRemoved, faults, olds, edits, holds>>

\* Making::collect drops what no start took once its task left the queue.
Forget ==
    /\ Up /\ failed /\ ~Waits /\ task # "blocked"
    /\ Mutation = "kept in memory"
    /\ failed' = FALSE
    /\ UNCHANGED <<daemon, booting, task, row, rowRuns, runs, git, thread, folder, recorded, stale,
                   halfRun, oldHalf, usedThenRemoved, used, faults, olds, edits, holds>>

\* Making::clear, for a row a stopped daemon left. `ran`: a run started after the row, as a release
\* before 264 can start one. The fix: only a waiting task's folder is judged, and a folder that
\* stays blocks the task in the state file, with the row's drop.
Judge ==
    LET ran == runs > rowRuns IN
    CASE ran \/ (Ended /\ (git = "writing" \/ folder = "odd")) ->
           \* A task that ended keeps its reason: its row goes whatever git says.
           /\ row' = FALSE
           /\ UNCHANGED <<task, folder, recorded, failed, stale, usedThenRemoved>>
      [] ~Waits /\ ~Ended /\ Mutation # "kept in memory" ->
           \* Left for a pass that finds the task waiting.
           /\ UNCHANGED <<row, task, folder, recorded, failed, stale, usedThenRemoved>>
      [] git = "writing" ->
           \* Unmade::Busy: tried again 10 s later, the row stays.
           /\ stale' = TRUE
           /\ UNCHANGED <<row, task, folder, recorded, failed, usedThenRemoved>>
      [] folder = "odd" ->
           \* Unmade::Kept: the folder stays as it is, and the task blocks.
           /\ row' = FALSE /\ stale' = FALSE
           /\ IF Mutation = "kept in memory" THEN
                 /\ failed' = TRUE /\ UNCHANGED task
              ELSE
                 /\ task' = "blocked" /\ UNCHANGED failed
           /\ UNCHANGED <<folder, recorded, usedThenRemoved>>
      [] OTHER ->
           \* Unmade::Cleared or Gone: the folder goes to the trash, the next start makes it again.
           /\ row' = FALSE /\ stale' = FALSE
           /\ usedThenRemoved' = (usedThenRemoved \/ (used /\ folder # "absent"))
           /\ folder' = "absent" /\ recorded' = FALSE
           /\ UNCHANGED <<task, failed>>

\* Making::recover, as the new daemon starts, before its first pass.
Recover ==
    /\ daemon = "new" /\ booting
    /\ booting' = FALSE
    /\ IF row THEN Judge ELSE UNCHANGED <<row, task, folder, recorded, failed, stale,
                                          usedThenRemoved>>
    /\ UNCHANGED <<daemon, rowRuns, runs, git, thread, halfRun, oldHalf, used, faults, olds, edits,
                   holds>>

\* A later pass: a stale row when due, and, with the fix, a row no thread or retry holds once its
\* task waits.
Retry ==
    /\ Up /\ row /\ thread = "none"
    /\ stale \/ (Mutation # "kept in memory" /\ Waits)
    /\ Judge
    /\ UNCHANGED <<daemon, booting, rowRuns, runs, git, thread, halfRun, oldHalf, used, faults, olds,
                   edits, holds>>

-----------------------------------------------------------------------------
\* A release before 264 runs on the same state file: it knows no row and makes worktrees inside
\* its tick, setup and all, or takes a folder that is there.
OldStart ==
    /\ daemon = "old" /\ Waits
    /\ task' = "running" /\ runs' = runs + 1 /\ used' = TRUE
    /\ IF folder = "absent" THEN
          /\ folder' = "whole" /\ recorded' = TRUE /\ UNCHANGED oldHalf
       ELSE
          /\ oldHalf' = (oldHalf \/ ~recorded)
          /\ UNCHANGED <<folder, recorded>>
    /\ UNCHANGED <<daemon, booting, row, rowRuns, git, thread, failed, stale, halfRun,
                   usedThenRemoved, faults, olds, edits, holds>>

\* A person cancels the task, or gives it to another runner: either ends it here.
Cancel ==
    /\ task \in {"queued", "held", "blocked"}
    /\ task' = "dropped"
    /\ UNCHANGED <<daemon, booting, row, rowRuns, runs, git, thread, folder, recorded, failed, stale,
                   halfRun, oldHalf, usedThenRemoved, used, faults, olds, edits, holds>>

\* A person holds the waiting task, and releases it.
Hold ==
    /\ holds < MaxHolds /\ Waits
    /\ task' = "held" /\ holds' = holds + 1
    /\ UNCHANGED <<daemon, booting, row, rowRuns, runs, git, thread, folder, recorded, failed, stale,
                   halfRun, oldHalf, usedThenRemoved, used, faults, olds, edits>>

Release ==
    /\ task = "held"
    /\ task' = "queued"
    /\ UNCHANGED <<daemon, booting, row, rowRuns, runs, git, thread, folder, recorded, failed, stale,
                   halfRun, oldHalf, usedThenRemoved, used, faults, olds, edits, holds>>

\* The run ends, and the task with it.
Finish ==
    /\ task = "running"
    /\ task' = "dropped"
    /\ UNCHANGED <<daemon, booting, row, rowRuns, runs, git, thread, folder, recorded, failed, stale,
                   halfRun, oldHalf, usedThenRemoved, used, faults, olds, edits, holds>>

\* The daemon stops between two transactions: its threads and memory go, its git may go on.
Stop ==
    /\ daemon # "none" /\ faults < MaxFaults
    /\ daemon' = "none" /\ faults' = faults + 1
    /\ thread' = "none" /\ failed' = FALSE /\ stale' = FALSE
    /\ UNCHANGED <<booting, task, row, rowRuns, runs, git, folder, recorded, halfRun, oldHalf,
                   usedThenRemoved, used, olds, edits, holds>>

\* Someone changes a folder a stopped daemon's thread was making, as a commit on a detached HEAD.
Edit ==
    /\ daemon = "none" /\ edits < MaxEdits /\ folder \in {"half", "whole"} /\ ~recorded
    /\ folder' = "odd" /\ edits' = edits + 1
    /\ UNCHANGED <<daemon, booting, task, row, rowRuns, runs, git, thread, recorded, failed, stale,
                   halfRun, oldHalf, usedThenRemoved, used, faults, olds, holds>>

\* A daemon starts on the state file: this release, or one before 264.
Boot(which) ==
    /\ daemon = "none"
    /\ which = "old" => olds < MaxOld
    /\ daemon' = which /\ booting' = (which = "new")
    /\ olds' = IF which = "old" THEN olds + 1 ELSE olds
    /\ UNCHANGED <<task, row, rowRuns, runs, git, thread, folder, recorded, failed, stale, halfRun,
                   oldHalf, usedThenRemoved, used, faults, edits, holds>>

Next ==
    \/ Begin \/ Write \/ Collect \/ Start \/ Forget \/ Recover \/ Retry
    \/ OldStart \/ Cancel \/ Hold \/ Release \/ Finish \/ Stop \/ Edit
    \/ Boot("new") \/ Boot("old")

\* A daemon keeps passing, and a stopped one starts again.
Fairness ==
    /\ WF_vars(Begin) /\ WF_vars(Write) /\ WF_vars(Collect) /\ WF_vars(Start)
    /\ WF_vars(Recover) /\ WF_vars(Retry) /\ WF_vars(OldStart) /\ WF_vars(Boot("new"))

Spec == Init /\ [][Next]_vars /\ Fairness

-----------------------------------------------------------------------------
\* One run at most: the task has one step and is never revived here.
OneRun == runs <= 1

\* This release starts no run on a folder that no add of it recorded, so none without its setup.
NoHalfRun == ~halfRun

\* No release starts a run on such a folder: a release before 264 breaks it, as runs.md says.
OldNoHalfRun == ~oldHalf

\* No folder that a run used goes to the trash.
KeepsUsed == ~usedThenRemoved

Safety == OneRun /\ NoHalfRun /\ KeepsUsed

\* A task that waits for its start runs, blocks, is held or ends: no row strands it.
StartsOrBlocks == Waits ~> (task \in {"running", "blocked", "held", "dropped"})

=============================================================================
