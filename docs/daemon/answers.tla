------------------------------- MODULE answers -------------------------------
(***************************************************************************)
(* An answer's way, from a press on a device to what its agent gets.     *)
(* docs/daemon/answers-model.md says what this proves and how to run it. *)
(* Each action names the Rust function it stands for, in                 *)
(* crates/priory-core/src unless the path says otherwise.                *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Near,        \* devices whose page reaches the ask's own runner: they may hold an answer
    Far,         \* devices on another machine: their answer travels on the log, with no hold
    Kind,        \* "agent": an agent's ask; "command": an ask whose answer runs a command;
                 \* "plan": an outside ask whose approval a later request carries to a build
    Requests,    \* for "plan": the requests that name the ask, in log order
    MaxRev,      \* the ask's last revision
    MaxResends,  \* how many lines in all a page sends again
    MaxFaults,   \* how many times the daemon stops
    MaxMoves,    \* how many times the task moves meanwhile (a cancel or a revive)
    Mutation     \* "none" as in the code; a name breaks one check on purpose

Devices == Near \cup Far
None == "none"

ASSUME Near \cap Far = {} /\ Kind \in {"agent", "command", "plan"} /\ MaxRev \in Nat \ {0}

VARIABLES
    up,        \* the daemon runs
    faults, moves, resends,
    rev,       \* asks.revision
    answer,    \* asks.answer: the device whose answer stands at the current revision, or None
    open,      \* asks.withdrawn IS NULL
    sent,      \* what each device's page sent: None, "hold" or "plain"
    named,     \* the revision each device's answer names: the one its page showed
    inflight,  \* the socket lines and log messages not read yet, per device and kind
    undone,    \* the device's page pressed Undo inside its window
    reply,     \* what the page was told of its Undo: None, "withdrawn" or "too late"
    pending,   \* pending_answers.outcome by call: None, "held", "applied", "refused",
               \* "withdrawn", or "early" for the mark a withdraw leaves before its answer
    due,       \* the held answer's deadline passed
    called,    \* calls: the call's reply is stored, so a resend gets it again
    applied,   \* the revision current when each answer applied, 0 when it never did (history)
    prompt,    \* outbox.state of the prompt that carries each answer to its agent
    landed,    \* how many times the agent's input took each answer (history)
    hook,      \* a UserPromptSubmit that fired and has not reached the daemon yet
    idle,      \* the task's run is between turns
    act,       \* actions.status of the command each answer runs, as the daemon sees it
    ran,       \* how many times each answer's command ran (history)
    bound,     \* plan_bindings: the request bound to each revision, or 0
    stage,     \* each request's task: None, "read", "asks" (its step asks), "build" (carried),
               \* "started"
    carried,   \* plan_carries: the revisions whose approval carried over (history)
    startedOk  \* each build that started saw the approval holding then (history)

vars == <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone, reply,
          pending, due, called, applied, prompt, landed, hook, idle, act, ran, bound, stage,
          carried, startedOk>>

agentVars == <<prompt, landed, hook, idle>>
commandVars == <<act, ran>>
planVars == <<bound, stage, carried, startedOk>>

Lines == {"hold", "plain", "withdraw"}

\* tools::undo::waiting: a held answer waits on the ask's current revision.
Waiting == \E e \in Near : pending[e] = "held" /\ named[e] = rev

\* tools::answers::answer_in: what refuses an answer however it came.
Refused(d) ==
    \/ ~open
    \/ answer # None
    \/ named[d] # rev /\ Mutation # "no revision check"

\* tools::undo::undoable: an answer that may not wait for an undo.
Unholdable == answer # None \/ Kind = "command"

\* The effects of an answer that applied, by the ask's kind.
Effects(d) ==
    /\ prompt' = [prompt EXCEPT ![d] = IF Kind = "agent" THEN "queued" ELSE @]
    /\ act' = [act EXCEPT ![d] = IF Kind = "command" THEN "stored" ELSE @]

Apply(d) ==
    /\ answer' = d
    /\ applied' = [applied EXCEPT ![d] = rev]
    /\ Effects(d)

-----------------------------------------------------------------------------
Init ==
    /\ up = TRUE /\ faults = 0 /\ moves = 0 /\ resends = 0
    /\ rev = 1 /\ answer = None /\ open = TRUE
    /\ sent = [d \in Devices |-> None]
    /\ named = [d \in Devices |-> 0]
    /\ inflight = [d \in Devices |-> [l \in Lines |-> 0]]
    /\ undone = [d \in Devices |-> FALSE]
    /\ reply = [d \in Devices |-> None]
    /\ pending = [d \in Devices |-> None]
    /\ due = [d \in Devices |-> FALSE]
    /\ called = [d \in Devices |-> FALSE]
    /\ applied = [d \in Devices |-> 0]
    /\ prompt = [d \in Devices |-> None]
    /\ landed = [d \in Devices |-> 0]
    /\ hook = [d \in Devices |-> FALSE]
    /\ idle = TRUE
    /\ act = [d \in Devices |-> None]
    /\ ran = [d \in Devices |-> 0]
    /\ bound = [r \in 1..MaxRev |-> 0]
    /\ stage = [q \in Requests |-> None]
    /\ carried = {}
    /\ startedOk = TRUE

-----------------------------------------------------------------------------
\* The page sends one answer from what it last read, maybe an older revision: with a hold as the
\* web view's one-tap answer does (serve/lines.rs, `hold_ms`), or plain. A far device publishes
\* `priory.ask.answered` (runners::asks::submit), which takes no hold.
Press(d, how, r) ==
    /\ sent[d] = None /\ r \in 1..rev
    /\ how = "hold" => d \in Near
    /\ sent' = [sent EXCEPT ![d] = how]
    /\ named' = [named EXCEPT ![d] = r]
    /\ inflight' = [inflight EXCEPT ![d][how] = 1]
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, undone, reply, pending, due,
                   called, applied>>
    /\ UNCHANGED <<agentVars, commandVars, planVars>>

\* The page sends a line again, as after a dropped connection. A far device's resend has the same
\* message id (runners::asks::called), which the log holds once, so only a near page's counts.
Resend(d, l) ==
    /\ d \in Near /\ resends < MaxResends
    /\ (l = "withdraw" /\ undone[d]) \/ (l = sent[d] /\ l # None)
    /\ inflight' = [inflight EXCEPT ![d][l] = @ + 1]
    /\ resends' = resends + 1
    /\ UNCHANGED <<up, faults, moves, rev, answer, open, sent, named, undone, reply, pending, due,
                   called, applied>>
    /\ UNCHANGED <<agentVars, commandVars, planVars>>

\* The person presses Undo inside the window: `DELETE /api/asks/{id}/answer/{call}`.
Undo(d) ==
    /\ sent[d] = "hold" /\ ~undone[d] /\ ~due[d]
    /\ undone' = [undone EXCEPT ![d] = TRUE]
    /\ inflight' = [inflight EXCEPT ![d]["withdraw"] = 1]
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, reply, pending, due,
                   called, applied>>
    /\ UNCHANGED <<agentVars, commandVars, planVars>>

\* The hold's time passes. The window closes with it, so no Undo is pressed after.
Expire(d) ==
    /\ sent[d] = "hold" /\ ~due[d]
    /\ due' = [due EXCEPT ![d] = TRUE]
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, called, applied>>
    /\ UNCHANGED <<agentVars, commandVars, planVars>>

-----------------------------------------------------------------------------
\* tools::undo::hold, one transaction: `Called::before` gives a stored reply again; `known`
\* refuses a call withdrawn first or that held already; `undoable` refuses what an undo cannot
\* take back; the answer applies in a savepoint and is rolled back, so it refuses what it would.
ReadHold(d) ==
    /\ up /\ inflight[d]["hold"] > 0
    /\ inflight' = [inflight EXCEPT ![d]["hold"] = @ - 1]
    /\ IF called[d] \/ pending[d] # None \/ Unholdable \/ Refused(d) \/ Waiting THEN
          UNCHANGED <<pending, called>>
       ELSE /\ pending' = [pending EXCEPT ![d] = "held"]
            /\ called' = [called EXCEPT ![d] = TRUE]
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, undone, reply, due,
                   applied>>
    /\ UNCHANGED <<agentVars, commandVars, planVars>>

\* tools::undo::withdraw, one transaction under the same write lock as the deadline's.
ReadWithdraw(d) ==
    /\ up /\ inflight[d]["withdraw"] > 0
    /\ inflight' = [inflight EXCEPT ![d]["withdraw"] = @ - 1]
    /\ CASE pending[d] = None ->
              /\ pending' = [pending EXCEPT ![d] = "early"]
              /\ reply' = [reply EXCEPT ![d] = "withdrawn"]
         [] pending[d] = "held" /\ (Mutation # "withdraw after the deadline" \/ ~due[d]) ->
              /\ pending' = [pending EXCEPT ![d] = "withdrawn"]
              /\ reply' = [reply EXCEPT ![d] = "withdrawn"]
         [] pending[d] = "held" ->
              \* The broken check: the withdraw says withdrawn, and the deadline still applies it.
              /\ reply' = [reply EXCEPT ![d] = "withdrawn"]
              /\ UNCHANGED pending
         [] pending[d] \in {"withdrawn", "early"} ->
              /\ reply' = [reply EXCEPT ![d] = "withdrawn"]
              /\ UNCHANGED pending
         [] OTHER ->
              /\ reply' = [reply EXCEPT ![d] = "too late"]
              /\ UNCHANGED pending
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, undone, due, called,
                   applied>>
    /\ UNCHANGED <<agentVars, commandVars, planVars>>

\* tools::undo::tick: one transaction per held answer past its deadline. It marks the row applied
\* where it is still held, then applies the answer as one with no hold, or records the refusal.
Tick(d) ==
    /\ up /\ due[d] /\ pending[d] = "held"
    /\ IF Refused(d) THEN
          /\ pending' = [pending EXCEPT ![d] = "refused"]
          /\ UNCHANGED <<answer, applied, prompt, act>>
       ELSE
          /\ pending' = [pending EXCEPT ![d] = "applied"]
          /\ Apply(d)
    /\ UNCHANGED <<up, faults, moves, resends, rev, open, sent, named, inflight, undone, reply, due,
                   called>>
    /\ UNCHANGED <<landed, hook, idle, ran, planVars>>

\* tools::answers::answer for a near line with no hold, and runners::messages::handle for a far
\* device's `priory.ask.answered`: the same check, the first answer to a revision stands.
ReadPlain(d) ==
    /\ up /\ inflight[d]["plain"] > 0
    /\ inflight' = [inflight EXCEPT ![d]["plain"] = @ - 1]
    /\ IF called[d] \/ Refused(d) \/ (Waiting /\ Mutation # "no waiting check") THEN
          UNCHANGED <<answer, applied, called, prompt, act>>
       ELSE /\ called' = [called EXCEPT ![d] = TRUE]
            /\ Apply(d)
    /\ UNCHANGED <<up, faults, moves, resends, rev, open, sent, named, undone, reply, pending, due>>
    /\ UNCHANGED <<landed, hook, idle, ran, planVars>>

\* The open ask is asked again at a new revision, as when the plan it shows changed. The held
\* answer was for the old question.
Revise ==
    /\ rev < MaxRev /\ open /\ answer = None
    /\ rev' = rev + 1
    /\ answer' = None
    /\ UNCHANGED <<up, faults, moves, resends, open, sent, named, inflight, undone, reply, pending,
                   due, called, applied>>
    /\ UNCHANGED <<agentVars, commandVars, planVars>>

\* The task moves meanwhile: tools::cancel or a revive withdraws its ask and its queued prompts,
\* and state::command_wanted turns false. For "plan", a dismiss of the outside ask.
Move ==
    /\ moves < MaxMoves /\ open
    /\ open' = FALSE
    /\ moves' = moves + 1
    /\ prompt' = [d \in Devices |-> IF prompt[d] = "queued" THEN "withdrawn" ELSE prompt[d]]
    /\ UNCHANGED <<up, faults, resends, rev, answer, sent, named, inflight, undone, reply, pending,
                   due, called, applied, landed, hook, idle>>
    /\ UNCHANGED <<commandVars, planVars>>

-----------------------------------------------------------------------------
\* The outbox, for an agent's ask (docs/daemon/outbox.md). Typing records `attempted` first.
Type(d) ==
    /\ Kind = "agent" /\ up /\ idle /\ prompt[d] = "queued"
    /\ \A e \in Devices : prompt[e] # "attempted"
    /\ prompt' = [prompt EXCEPT ![d] = "attempted"]
    /\ UNCHANGED <<landed, hook, idle>>
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, commandVars, planVars>>

\* The paste and its Enter take: the agent has the text, and UserPromptSubmit fires.
Take(d) ==
    /\ Kind = "agent" /\ prompt[d] \in {"attempted", "uncertain"} /\ ~hook[d] /\ idle
    /\ landed[d] = 0
    /\ landed' = [landed EXCEPT ![d] = @ + 1]
    /\ hook' = [hook EXCEPT ![d] = TRUE]
    /\ idle' = FALSE
    /\ UNCHANGED <<prompt, up, faults, moves, resends, rev, answer, open, sent, named, inflight,
                   undone, reply, pending, due, called, applied, commandVars, planVars>>

\* `priory hook UserPromptSubmit` reaches the daemon, waiting while it is down: `confirmed`.
Confirm(d) ==
    /\ Kind = "agent" /\ up /\ hook[d]
    /\ hook' = [hook EXCEPT ![d] = FALSE]
    /\ prompt' = [prompt EXCEPT ![d] = "confirmed"]
    /\ UNCHANGED <<landed, idle>>
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, commandVars, planVars>>

\* The turn the prompt started ends with its Stop.
Stop ==
    /\ Kind = "agent" /\ ~idle /\ \A d \in Devices : ~hook[d]
    /\ idle' = TRUE
    /\ UNCHANGED <<prompt, landed, hook>>
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, commandVars, planVars>>

\* Two Enters and 10 s bring no submit: `uncertain`, shown to the person, never pasted again.
Unsure(d) ==
    /\ Kind = "agent" /\ up /\ prompt[d] = "attempted" /\ ~hook[d] /\ landed[d] = 0
    /\ prompt' = [prompt EXCEPT ![d] = "uncertain"]
    /\ UNCHANGED <<landed, hook, idle>>
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, commandVars, planVars>>

-----------------------------------------------------------------------------
\* daemon/actions.rs start_answers: an answer's command, for an ask whose answer runs one.
\* script::spawn_held starts a child that waits for its release and dies with the daemon.
Spawn(d) ==
    /\ Kind = "command" /\ up /\ act[d] = "stored"
    /\ act' = [act EXCEPT ![d] = IF open THEN "spawned" ELSE "ended"]
    /\ UNCHANGED ran
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, agentVars, planVars>>

\* state::command_spawned records the process group, then Script::release lets it run.
Record(d) ==
    /\ Kind = "command" /\ up /\ act[d] = "spawned"
    /\ act' = [act EXCEPT ![d] = IF Mutation = "release before the record" THEN "loose"
                                 ELSE "recorded"]
    /\ ran' = [ran EXCEPT ![d] = IF Mutation = "release before the record" THEN @ + 1 ELSE @]
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, agentVars, planVars>>

Release(d) ==
    /\ Kind = "command" /\ up /\ act[d] = "recorded"
    /\ act' = [act EXCEPT ![d] = "running"]
    /\ ran' = [ran EXCEPT ![d] = @ + 1]
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, agentVars, planVars>>

\* daemon/actions.rs run_commands: the command ends and tools::ran records it.
Finish(d) ==
    /\ Kind = "command" /\ up /\ act[d] \in {"running", "loose"}
    /\ act' = [act EXCEPT ![d] = "ended"]
    /\ UNCHANGED ran
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, agentVars, planVars>>

-----------------------------------------------------------------------------
\* For "plan": state/routing.rs reads each request in log order, and plan::carried::bind binds
\* the first one to the ask's current revision (INSERT OR IGNORE).
Bind(q) ==
    /\ Kind = "plan" /\ up /\ stage[q] = None
    /\ \A p \in Requests : p < q => stage[p] # None
    /\ bound' = [bound EXCEPT ![rev] = IF @ = 0 THEN q ELSE @]
    /\ stage' = [stage EXCEPT ![q] = "read"]
    /\ UNCHANGED <<carried, startedOk>>
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, agentVars, commandVars>>

\* tools/steps.rs raises the task's approval step: plan::carried::check, then record in the same
\* transaction. It passes only with a standing answer, the binding to this request, and no
\* earlier carry of the revision. Otherwise the step asks the person, once and for good.
Raise(q) ==
    /\ Kind = "plan" /\ up /\ stage[q] = "read"
    /\ LET carries == answer # None /\ open /\ bound[rev] = q /\ rev \notin carried
       IN /\ stage' = [stage EXCEPT ![q] = IF carries THEN "build" ELSE "asks"]
          /\ carried' = IF carries THEN carried \cup {rev} ELSE carried
    /\ UNCHANGED startedOk
    /\ UNCHANGED <<bound, up, faults, moves, resends, rev, answer, open, sent, named, inflight,
                   undone, reply, pending, due, called, applied, agentVars, commandVars>>

\* daemon/tending.rs: plan::carried::recheck before the build's run starts. A withdrawn or changed
\* answer sends the task back to its approval step, which asks.
Build(q) ==
    /\ Kind = "plan" /\ up /\ stage[q] = "build"
    /\ LET holds == answer # None /\ open IN
       /\ stage' = [stage EXCEPT ![q] = IF holds \/ Mutation = "no recheck" THEN "started"
                                        ELSE "asks"]
       /\ startedOk' = (startedOk /\ (holds \/ stage'[q] # "started"))
    /\ UNCHANGED <<bound, carried>>
    /\ UNCHANGED <<up, faults, moves, resends, rev, answer, open, sent, named, inflight, undone,
                   reply, pending, due, called, applied, agentVars, commandVars>>

-----------------------------------------------------------------------------
\* The daemon stops between two transactions. A child waiting for its release dies with it.
Crash ==
    /\ up /\ faults < MaxFaults
    /\ up' = FALSE
    /\ faults' = faults + 1
    \* "loose": a child released before its record, which only the mutation makes.
    /\ act' = [d \in Devices |-> CASE act[d] \in {"spawned", "loose"} -> "stored"
                                   [] act[d] \in {"recorded", "running"} -> "orphan"
                                   [] OTHER -> act[d]]
    /\ UNCHANGED <<moves, resends, rev, answer, open, sent, named, inflight, undone, reply, pending,
                   due, called, applied, ran, agentVars, planVars>>

\* daemon/serving.rs on start: state::uncertain marks each typed prompt that no submit confirmed,
\* and each answer command a stopped daemon left ends `uncertain`, killed if it still runs.
Restart ==
    /\ ~up
    /\ up' = TRUE
    /\ prompt' = [d \in Devices |-> IF prompt[d] = "attempted" THEN "uncertain" ELSE prompt[d]]
    /\ act' = [d \in Devices |-> IF act[d] = "orphan" THEN "ended" ELSE act[d]]
    /\ UNCHANGED <<faults, moves, resends, rev, answer, open, sent, named, inflight, undone, reply,
                   pending, due, called, applied, landed, hook, idle, ran, planVars>>

Next ==
    \/ \E d \in Devices, how \in {"hold", "plain"}, r \in 1..MaxRev : Press(d, how, r)
    \/ \E d \in Devices, l \in Lines : Resend(d, l)
    \/ \E d \in Devices :
         \/ Undo(d) \/ Expire(d) \/ ReadHold(d) \/ ReadWithdraw(d) \/ Tick(d) \/ ReadPlain(d)
         \/ Type(d) \/ Take(d) \/ Confirm(d) \/ Unsure(d)
         \/ Spawn(d) \/ Record(d) \/ Release(d) \/ Finish(d)
    \/ \E q \in Requests : Bind(q) \/ Raise(q) \/ Build(q)
    \/ Revise \/ Move \/ Stop \/ Crash \/ Restart

\* The daemon keeps reading lines and ticking; time passes; a stopped daemon starts again; a hook
\* reaches it; a turn ends.
Fairness ==
    /\ WF_vars(Restart) /\ WF_vars(Stop)
    /\ \A d \in Devices :
         /\ WF_vars(Expire(d)) /\ WF_vars(ReadHold(d)) /\ WF_vars(ReadWithdraw(d))
         /\ WF_vars(Tick(d)) /\ WF_vars(ReadPlain(d)) /\ WF_vars(Type(d)) /\ WF_vars(Confirm(d))
         /\ WF_vars(Unsure(d)) /\ WF_vars(Spawn(d)) /\ WF_vars(Record(d)) /\ WF_vars(Release(d))
         /\ WF_vars(Finish(d))
    /\ \A q \in Requests : WF_vars(Bind(q)) /\ WF_vars(Raise(q)) /\ WF_vars(Build(q))

Spec == Init /\ [][Next]_vars /\ Fairness

-----------------------------------------------------------------------------
\* Properties.

\* An Undo the page was told worked never applies its answer, so nothing of it reaches the agent.
UndoneNeverApplies ==
    \A d \in Devices : reply[d] = "withdrawn" => applied[d] = 0 /\ landed[d] = 0 /\ ran[d] = 0

\* An answer applies only at the revision it named, while that revision is the ask's.
NoStaleAnswer == \A d \in Devices : applied[d] # 0 => applied[d] = named[d]

\* The agent's input takes each answer at most once, and one answer of each revision at most.
DeliveredOnce ==
    /\ \A d \in Devices : landed[d] <= 1
    /\ \A d, e \in Devices : (d # e /\ landed[d] > 0 /\ landed[e] > 0) => named[d] # named[e]

\* An answer's command runs at most once, and only one answer's command runs.
RunsOnce == \A d, e \in Devices : ran[d] <= 1 /\ (d # e => ran[d] + ran[e] <= 1)

\* An answer whose hold the daemon took applies, unless its ask was asked again or withdrawn.
HeldStands ==
    \A d \in Near : pending[d] = "refused" => named[d] < rev \/ ~open

\* A carried approval starts one build at most, and only while it still holds.
CarriedOnce ==
    /\ Cardinality({q \in Requests : stage[q] = "started"}) <= 1
    /\ startedOk

Safety == UndoneNeverApplies /\ HeldStands /\ NoStaleAnswer /\ DeliveredOnce /\ RunsOnce /\ CarriedOnce

\* A held answer that nobody withdrew applies or is refused, also after a stop.
HeldEnds == \A d \in Near : pending[d] = "held" ~> pending[d] \in {"applied", "refused", "withdrawn"}

\* An agent's answer that applied reaches the agent, or waits on the desk as uncertain, unless the
\* task moved first.
AnswerReaches ==
    \A d \in Devices :
        (Kind = "agent" /\ applied[d] # 0)
            ~> (landed[d] = 1 \/ prompt[d] \in {"uncertain", "withdrawn"})

=============================================================================
