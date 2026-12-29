------------------------------- MODULE claims -------------------------------
(***************************************************************************)
(* How runners claim, keep, lose and hand over tasks on one shared log.   *)
(* docs/daemon/claims-model.md says what this proves and how to run it.   *)
(* Each action names the Rust function it stands for, in                  *)
(* crates/priory-core/src unless the path says otherwise.                 *)
(***************************************************************************)
EXTENDS Naturals, Integers, Sequences, FiniteSets

CONSTANTS
    Runners,      \* the runner files of the factory
    Steady,       \* the runner whose clock is the true one: only the other's offset matters
    Keys,         \* the task keys requests name
    None,         \* no runner
    Lease,        \* ticks from a runner's last alive message to the end of its lease
    MaxTime,      \* the last tick of the true clock
    Skew,         \* how far a runner's clock may run ahead of or behind the true one
    LogStamps,    \* TRUE: the log stamps runner messages (Postgres); FALSE: senders do (herdr-bus)
    ReadBack,     \* TRUE as in the code; FALSE drops the read-back gate before a first run
    Consent,      \* TRUE as in the code: a key offered moves at its owner's `moved`; FALSE: at the claim
    OwnerCheck,   \* TRUE as in the code: an owner consents only with nothing of the key queued
    Void,         \* TRUE as in the code: a hold or a claim between an offer and its claim voids it
    Eager,        \* FALSE as in the code; TRUE: a destination takes the key at its own claim
    ById,         \* TRUE as in the code: a consent finds its claim by id; FALSE: in the open offer
    Overtaken,    \* TRUE as in the code: a claim that beats a consent leaves its says to a note
    Beats,        \* TRUE as in the code; FALSE: no alive messages and no lease that ends
    MaxLog, MaxRequests, MaxFaults, MaxGifts, MaxSays, MaxUnsays, MaxOffers

ASSUME Lease \in Nat \ {0} /\ Skew \in Nat /\ None \notin Runners /\ Steady \in Runners

VARIABLES
    log,        \* the shared log: a sequence of messages in its one order
    now,        \* the true time
    skew,       \* each runner's clock offset, fixed at the start
    up,         \* each runner's daemon runs
    conn,       \* each runner reaches the log
    cur,        \* how much of the log each runner has read (its consumer cursor)
    kills,      \* the tmux sessions a runner will kill once its transaction committed (memory)
    own,        \* claims.runner, per runner and key
    hold,       \* claims.hold
    pub,        \* claims.published
    won,        \* claims.won: the inbox seq of the winning claim
    req,        \* claims.request: the request the owner's task came from
    lease,      \* leases.alive, per reader and runner; -100 when none was read
    said,       \* the true time of the alive message each runner queued last
    task,       \* tasks.state of a runner's newest task of a key
    started,    \* EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
    reqs,       \* the requests routed into a runner's task of a key
    heard,      \* the says a runner's task of a key keeps for its next run
    delivered,  \* the says a run of a runner's task of a key was given (history)
    pane,       \* a run's tmux pane is alive
    sends,      \* the sends table: what a runner queued for the log
    outcome,    \* inbox.outcome of each request, per runner
    applied,    \* every say a runner applied, per key (history, never shrinks)
    refused,    \* every say a runner refused (history)
    faults, gifts, says,
    lateStart,  \* a run started after the log gave its key to another runner, with no gift
    carried,    \* claim_holds.says: the says of the owner's last held, per reader and key
    pubSays,    \* claim_holds.published_says: the says a runner last published for its task
    noted,      \* every say a runner told the person it could not carry (history)
    unsaid,     \* every say a runner took back (history)
    unsays,
    offs,       \* task_offers.seq: the open offer of a key each runner read, 0 for none
    ocl,        \* task_offers.claim: the claim that answered it, 0 before one
    offers,
    ansd,       \* the log places of the claims a runner recorded `answered`
    drained     \* where a runner's last tick found the end of the log, -1 for nowhere

vars == <<log, now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said,
          task, started, reqs, heard, delivered, pane, sends, outcome, applied, refused, faults, gifts,
          says, lateStart, carried, pubSays, noted, unsaid, unsays, offs, ocl, offers, ansd,
          drained>>

sayVars == <<carried, pubSays, noted, unsaid, unsays>>
offerVars == <<offs, ocl, offers, ansd>>

\* The variables of says, offers and the flush, which most actions leave alone.
quiet == <<sayVars, offerVars, drained>>

NoTime == -100

\* `to` names the destination of an offer and of a `moved` consent, `o` the offer's place in the log.
Msg(t, k, r, from, given, rq, h, time) ==
    [t |-> t, k |-> k, r |-> r, from |-> from, given |-> given, rq |-> rq, h |-> h,
     time |-> time, hs |-> FALSE, s |-> {}, p |-> 0, to |-> None, o |-> 0]

\* A held message with its `says`: hs says the message has the field, as a build before it sends none.
HeldMsg(k, r, h, time, s) == [Msg("held", k, r, None, FALSE, 0, h, time) EXCEPT !.hs = TRUE, !.s = s]

Clock(r) == now + skew[r]

\* ownership::lapsed, with no diocese. Without beats no lease ends: only a forced give moves a key.
Lapsed(alive, at) == Beats /\ at - alive >= Lease

Active(r, k) == task[r][k] \in {"queued", "running"}

\* ownership::hold
HoldOf(r, k) ==
    CASE task[r][k] = "dropped" -> "ended"
      [] task[r][k] = "queued" /\ ~started[r][k] -> "waiting"
      [] OTHER -> "kept"

\* serving.rs: `behind`, a drain that did not reach the end of a log it could read.
Behind(r) == conn[r] /\ cur[r] < Len(log)

IsReq(p, k) == log[p].t = "req" /\ log[p].k = k

\* The time a message carries once on the log: ownership::clocked.
Stamped(m) == IF LogStamps THEN [m EXCEPT !.time = now] ELSE m

\* outbox::flush keeps only the newest queued alive message.
Queue(q, m) ==
    IF m.t = "alive" THEN SelectSeq(q, LAMBDA x: x.t # "alive") \o <<m>> ELSE q \o <<m>>

SetToSeq(S) ==
    LET F[T \in SUBSET S] ==
        IF T = {} THEN <<>> ELSE LET x == CHOOSE y \in T : TRUE IN <<x>> \o F[T \ {x}]
    IN F[S]

-----------------------------------------------------------------------------
\* The owner of a key as the whole log says: what every runner computes once it has read it all.
Renewed(l, m) == [l EXCEPT ![m.r] = IF m.time > @ THEN m.time ELSE @]

\* Whether claim `m` answers the open offer `of` of owner `o`, unanswered so far, of a waiting key.
Answers(m, o, h, of, oc) ==
    m.o # 0 /\ m.o = of /\ oc = 0 /\ m.from = o /\ h = "waiting" /\ log[of].to = m.r

\* The claim that answered the offer of consent `m`: by id among the claims `ans` recorded
\* answered, as moves::consented finds it, or the open offer's claim `oc`.
ClaimOf(m, of, oc, ans) ==
    IF ById THEN LET qs == {q \in ans : log[q].o = m.o /\ log[q].r = m.to}
                 IN IF qs = {} THEN 0 ELSE CHOOSE q \in qs : TRUE
    ELSE IF m.o = of /\ oc # 0 /\ log[oc].r = m.to THEN oc ELSE 0

\* Whether held `m` is the owner's consent to the claim that answered its offer.
Consents(m, o, h, of, oc, ans) ==
    m.to # None /\ m.r = o /\ h # "ended" /\ ClaimOf(m, of, oc, ans) # 0

\* Whether message `m`, read while the key's owner is `o` and the offer still open, voids it.
Voids(m, o, oc) ==
    IF m.t = "held" THEN (m.r = o /\ (oc # 0 \/ Void)) \/ (m.r # o /\ oc = 0 /\ Void)
    ELSE oc = 0 /\ Void

RECURSIVE Fold(_, _, _)
\* Folds the claims, holds and offers of log[p..] for key k into the owner `o`, its hold `h`, the
\* winning claim `w`, the place `since` where `o` got the key, the open offer `of` and its claim
\* `oc`, the claims `ans` answered so far, the leases `l`, and `bad`: an owner gave its consent and
\* the log refused it.
Fold(k, p, f) ==
    IF p > Len(log) THEN f
    ELSE LET m == log[p] IN
      IF m.t = "claim" /\ m.k = k THEN
         LET wins == IF m.from = None THEN m.rq > f.w /\ (f.o = None \/ f.h = "ended")
                     ELSE f.o = m.from /\ f.h # "ended"
                          /\ (m.given \/ (f.h = "waiting" /\ Lapsed(f.l[f.o], m.time)))
             answers == ~wins /\ Answers(m, f.o, f.h, f.of, f.oc)
         IN IF wins \/ (answers /\ ~Consent) THEN
               Fold(k, p + 1, [f EXCEPT !.o = m.r, !.h = IF m.given THEN "kept" ELSE "waiting",
                                        !.w = p, !.since = p, !.of = 0, !.oc = 0])
            ELSE IF answers THEN Fold(k, p + 1, [f EXCEPT !.oc = p, !.ans = @ \cup {p}])
            ELSE IF Voids(m, f.o, f.oc) THEN Fold(k, p + 1, [f EXCEPT !.of = 0])
            ELSE Fold(k, p + 1, f)
      ELSE IF m.t = "offer" /\ m.k = k THEN
         Fold(k, p + 1, IF m.r = f.o /\ f.h = "waiting" THEN [f EXCEPT !.of = p, !.oc = 0] ELSE f)
      ELSE IF m.t = "decline" /\ m.k = k THEN
         Fold(k, p + 1, IF m.o = f.of /\ f.oc = 0 THEN [f EXCEPT !.of = 0] ELSE f)
      ELSE IF m.t = "held" /\ m.k = k /\ Consents(m, f.o, f.h, f.of, f.oc, f.ans) THEN
         Fold(k, p + 1, [f EXCEPT !.o = m.to, !.h = "waiting", !.w = ClaimOf(m, f.of, f.oc, f.ans),
                                  !.since = p,
                                  !.of = 0, !.oc = 0, !.l = Renewed(f.l, m)])
      ELSE IF m.t = "held" /\ m.k = k THEN
         LET g == [f EXCEPT !.l = Renewed(f.l, m), !.bad = f.bad \/ (m.to # None /\ m.r = f.o),
                            !.h = IF m.r = f.o THEN m.h ELSE f.h]
         IN Fold(k, p + 1, IF Voids(m, f.o, f.oc) THEN [g EXCEPT !.of = 0, !.oc = 0] ELSE g)
      ELSE IF m.t \in {"held", "alive"} THEN Fold(k, p + 1, [f EXCEPT !.l = Renewed(f.l, m)])
      ELSE Fold(k, p + 1, f)

Folded(k) == Fold(k, 1, [o |-> None, h |-> "none", w |-> 0, since |-> 0, of |-> 0, oc |-> 0,
                         ans |-> {}, l |-> [r \in Runners |-> NoTime], bad |-> FALSE])

TrueOwner(k) == Folded(k).o

-----------------------------------------------------------------------------
Init ==
    /\ log = <<>>
    /\ now = 0
    /\ skew \in {f \in [Runners -> -Skew..Skew] : f[Steady] = 0}
    /\ up = [r \in Runners |-> TRUE]
    /\ conn = [r \in Runners |-> TRUE]
    /\ cur = [r \in Runners |-> 0]
    /\ kills = [r \in Runners |-> {}]
    /\ own = [r \in Runners |-> [k \in Keys |-> None]]
    /\ hold = [r \in Runners |-> [k \in Keys |-> "none"]]
    /\ pub = [r \in Runners |-> [k \in Keys |-> "none"]]
    /\ won = [r \in Runners |-> [k \in Keys |-> 0]]
    /\ req = [r \in Runners |-> [k \in Keys |-> 0]]
    /\ lease = [r \in Runners |-> [s \in Runners |-> NoTime]]
    /\ said = [r \in Runners |-> NoTime]
    /\ task = [r \in Runners |-> [k \in Keys |-> "none"]]
    /\ started = [r \in Runners |-> [k \in Keys |-> FALSE]]
    /\ reqs = [r \in Runners |-> [k \in Keys |-> {}]]
    /\ heard = [r \in Runners |-> [k \in Keys |-> {}]]
    /\ delivered = [r \in Runners |-> [k \in Keys |-> {}]]
    /\ pane = [r \in Runners |-> [k \in Keys |-> FALSE]]
    /\ sends = [r \in Runners |-> <<>>]
    /\ outcome = [r \in Runners |-> [p \in 1..MaxLog |-> "none"]]
    /\ applied = [r \in Runners |-> [k \in Keys |-> {}]]
    /\ refused = [r \in Runners |-> {}]
    /\ faults = 0 /\ gifts = 0 /\ says = 0
    /\ lateStart = FALSE
    /\ carried = [r \in Runners |-> [k \in Keys |-> {}]]
    /\ pubSays = [r \in Runners |-> [k \in Keys |-> {}]]
    /\ noted = {} /\ unsaid = {} /\ unsays = 0
    /\ offs = [r \in Runners |-> [k \in Keys |-> 0]]
    /\ ocl = [r \in Runners |-> [k \in Keys |-> 0]]
    /\ offers = 0
    /\ ansd = [r \in Runners |-> {}]
    /\ drained = [r \in Runners |-> -1]

-----------------------------------------------------------------------------
\* A person's request reaches the log: the intake publishes factory.task.requested.
Request(k) ==
    /\ UNCHANGED quiet
    /\ Cardinality({p \in 1..Len(log) : IsReq(p, k)}) < MaxRequests /\ Len(log) < MaxLog
    /\ log' = Append(log, Msg("req", k, None, None, FALSE, 0, "none", now))
    /\ UNCHANGED <<now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said,
                   task, started, reqs, heard, delivered, pane, sends, outcome, applied, refused, faults,
                   gifts, says, lateStart>>

\* Each reader's view of the log moves one message: messages::handle, per message type.
Next1(r) == up[r] /\ conn[r] /\ cur[r] < Len(log)
Here(r) == log[cur[r] + 1]

\* runners::requests::requested, with its claim and the routing of a request a task here owns.
ReadRequest(r) ==
    /\ UNCHANGED quiet
    /\ Next1(r) /\ Here(r).t = "req"
    /\ LET p == cur[r] + 1
           k == Here(r).k
       IN
       /\ cur' = [cur EXCEPT ![r] = p]
       /\ IF own[r][k] # None /\ hold[r][k] # "ended" /\ own[r][k] # r THEN
             /\ outcome' = [outcome EXCEPT ![r][p] = "elsewhere"]
             /\ UNCHANGED <<reqs, sends>>
          ELSE IF Active(r, k) THEN
             /\ outcome' = [outcome EXCEPT ![r][p] = "routed"]
             /\ reqs' = [reqs EXCEPT ![r][k] = @ \cup {p}]
             /\ UNCHANGED sends
          ELSE
             \* requests::claim queues the claim; it carries no time of its own.
             /\ outcome' = [outcome EXCEPT ![r][p] = "claiming"]
             /\ sends' = [sends EXCEPT ![r] =
                    Queue(@, Msg("claim", k, r, None, FALSE, p, "none", Clock(r)))]
             /\ UNCHANGED reqs
    /\ UNCHANGED <<log, now, skew, up, conn, kills, own, hold, pub, won, req, lease, said, task,
                   started, heard, delivered, pane, applied, refused, faults, gifts, says, lateStart>>

\* The key passes to `to` at place `p` of the log on runner r: the claim's or the consent's half of
\* runners::claims::claimed. `w` is the claim that won it, `rq` its request and `carry` the says the
\* new owner keeps for its first run.
Take(r, k, p, to, given, rq, w, carry) ==
    LET pending == {q \in 1..p : IsReq(q, k) /\ q > rq /\ outcome[r][q] \in {"claiming", "elsewhere"}}
        drop == Active(r, k)
    IN
    /\ own' = [own EXCEPT ![r][k] = to]
    /\ hold' = [hold EXCEPT ![r][k] = IF given THEN "kept" ELSE "waiting"]
    /\ pub' = [pub EXCEPT ![r][k] = "none"]
    /\ won' = [won EXCEPT ![r][k] = w]
    /\ req' = [req EXCEPT ![r][k] = rq]
    /\ offs' = [offs EXCEPT ![r][k] = 0]
    /\ ocl' = [ocl EXCEPT ![r][k] = 0]
    /\ IF to # r THEN
          \* "moved to runner", "given to runner" or "claimed by runner".
          /\ task' = [task EXCEPT ![r][k] = IF drop THEN "dropped" ELSE @]
          /\ kills' = [kills EXCEPT ![r] = IF drop /\ pane[r][k] THEN @ \cup {k} ELSE @]
          /\ outcome' = [outcome EXCEPT ![r] = [q \in 1..MaxLog |->
                 IF q \in pending \cup {rq} /\ outcome[r][q] = "claiming"
                 THEN "elsewhere" ELSE outcome[r][q]]]
          /\ UNCHANGED <<started, reqs, heard, delivered>>
       ELSE IF Active(r, k) THEN
          \* A runner given its own task back already has it.
          /\ reqs' = [reqs EXCEPT ![r][k] = @ \cup pending]
          /\ UNCHANGED <<task, kills, outcome, started, heard, delivered>>
       ELSE
          \* state::route_in creates the task from its request and the later ones.
          /\ task' = [task EXCEPT ![r][k] = "queued"]
          /\ started' = [started EXCEPT ![r][k] = FALSE]
          /\ reqs' = [reqs EXCEPT ![r][k] = {rq} \cup pending]
          /\ heard' = [heard EXCEPT ![r][k] = carry]
          /\ UNCHANGED <<kills, outcome, delivered>>

\* The says a log unsay from `src` took back up to place p.
Taken(k, p, src) == {log[q].p : q \in {q \in 1..p : log[q].t = "unsay" /\ log[q].k = k
                                                     /\ log[q].r = src}}

\* Whether `m` is a consent to move key k to runner x.
IsConsent(m, k, x) == m.t = "held" /\ m.k = k /\ m.to = x

\* Whether runner r has a message of key k queued for the log.
Queued(r, k) == \E i \in 1..Len(sends[r]) : sends[r][i].k = k

\* runners::claims::claimed, with ownership::wins and tools::cancel of a copy here. A claim that
\* answers an open offer is moves::answered: it waits for the owner's consent, which the owner
\* gives as it reads the claim unless its task started or anything of the key waits to go out.
ReadClaim(r) ==
    /\ Next1(r) /\ Here(r).t = "claim"
    /\ LET p == cur[r] + 1
           m == Here(r)
           k == m.k
           o == own[r][k]
           wins == IF m.from = None THEN m.rq > won[r][k] /\ (o = None \/ hold[r][k] = "ended")
                   ELSE o = m.from /\ hold[r][k] # "ended"
                        /\ (m.given \/ (hold[r][k] = "waiting" /\ Lapsed(lease[r][o], m.time)))
           answers == ~wins /\ Answers(m, o, hold[r][k], offs[r][k], ocl[r][k])
           takes == wins \/ (answers /\ ~Consent)
           drop == Active(r, k)
           \* carried::carry: the says of the old owner's last held, less those a log unsay before
           \* the claim took back. Loser and taker read the same prefix of the log.
           src == m.from
           carry == IF src \in {None, m.r} THEN {} ELSE carried[r][k] \ Taken(k, p, src)
           consents == answers /\ Consent /\ m.from = r /\ task[r][k] = "queued" /\ ~started[r][k]
                       /\ (~OwnerCheck \/ (pub[r][k] # "kept" /\ ~Queued(r, k)))
           consent == [HeldMsg(k, r, "ended", Clock(r), heard[r][k]) EXCEPT !.to = m.r, !.o = m.o]
           \* moves::overtaken: the says of r's own consent of k that has yet to reach the log.
           pending == UNION {sends[r][i].s : i \in {i \in 1..Len(sends[r]) :
                                                     IsConsent(sends[r][i], k, sends[r][i].to)}}
                      \cup UNION {log[q].s : q \in {q \in p + 1..Len(log) :
                                                    IsConsent(log[q], k, log[q].to) /\ log[q].r = r}}
       IN
       /\ cur' = [cur EXCEPT ![r] = p]
       /\ carried' = [carried EXCEPT ![r][k] = IF takes THEN {} ELSE @]
       /\ pubSays' = [pubSays EXCEPT ![r][k] = IF takes THEN {}
                                               ELSE IF consents THEN heard[r][k] ELSE @]
       /\ noted' = IF takes /\ m.r # r /\ o = r
                   THEN noted \cup ((IF drop THEN heard[r][k] ELSE {}) \ carry)
                              \cup (IF Overtaken THEN pending \ carry ELSE {})
                   ELSE noted
       /\ ansd' = [ansd EXCEPT ![r] = IF answers THEN @ \cup {p} ELSE @]
       /\ UNCHANGED <<unsaid, unsays, offers, drained>>
       /\ sends' = IF consents THEN [sends EXCEPT ![r] = Queue(@, consent)] ELSE sends
       /\ IF takes \/ (answers /\ Eager /\ m.r = r) THEN Take(r, k, p, m.r, m.given, m.rq, p, carry)
          ELSE IF answers THEN
             /\ ocl' = [ocl EXCEPT ![r][k] = p]
             /\ UNCHANGED <<own, hold, won, req, outcome, started, reqs, heard, delivered, kills,
                            offs>>
             \* "moved to runner": the owner drops its copy as it consents.
             /\ task' = [task EXCEPT ![r][k] = IF consents THEN "dropped" ELSE @]
             /\ pub' = [pub EXCEPT ![r][k] = IF consents THEN "ended" ELSE @]
          ELSE
             /\ UNCHANGED <<own, hold, pub, won, req, outcome, started, reqs, heard, delivered, ocl>>
             /\ offs' = [offs EXCEPT ![r][k] = IF Voids(m, o, ocl[r][k]) THEN 0 ELSE @]
             \* "owned by runner": a copy here whose own claim lost can never run.
             /\ IF m.r = r /\ o \notin {None, r} /\ drop THEN
                   /\ task' = [task EXCEPT ![r][k] = "dropped"]
                   /\ kills' = [kills EXCEPT ![r] = IF pane[r][k] THEN @ \cup {k} ELSE @]
                ELSE UNCHANGED <<task, kills>>
    /\ UNCHANGED <<log, now, skew, up, conn, lease, said, pane, applied, refused, faults,
                   gifts, says, lateStart>>

\* messages::handle, HELD: the hold counts only from the key's owner; it renews the lease. The
\* owner's consent to the claim that answered its offer passes the key, as moves::consented does.
ReadHeld(r) ==
    /\ Next1(r) /\ Here(r).t = "held"
    /\ LET p == cur[r] + 1
           m == Here(r)
           k == m.k
           o == own[r][k]
       IN
       /\ lease' = [lease EXCEPT ![r][m.r] = IF m.time > @ THEN m.time ELSE @]
       /\ UNCHANGED <<noted, unsaid, unsays, offers, ansd, drained>>
       /\ IF Consents(m, o, hold[r][k], offs[r][k], ocl[r][k], ansd[r]) THEN
             /\ Take(r, k, p, m.to, FALSE, req[r][k], ClaimOf(m, offs[r][k], ocl[r][k], ansd[r]),
                     m.s \ Taken(k, p, o))
             \* The new owner holds what the move carried, for a takeover before its first hold.
             /\ carried' = [carried EXCEPT ![r][k] = m.s \ Taken(k, p, o)]
             /\ pubSays' = [pubSays EXCEPT ![r][k] = {}]
          ELSE
             /\ hold' = [hold EXCEPT ![r][k] = IF o = m.r THEN m.h ELSE @]
             \* carried::heard keeps `says` only from the key's owner, and only when the message has it.
             /\ carried' = [carried EXCEPT ![r][k] = IF m.hs /\ o = m.r THEN m.s ELSE @]
             /\ offs' = [offs EXCEPT ![r][k] = IF Voids(m, o, ocl[r][k]) THEN 0 ELSE @]
             /\ ocl' = [ocl EXCEPT ![r][k] = IF Voids(m, o, ocl[r][k]) THEN 0 ELSE @]
             /\ UNCHANGED <<pubSays, kills, own, pub, won, req, task, started, reqs, heard,
                            delivered, outcome>>
    /\ cur' = [cur EXCEPT ![r] = @ + 1]
    /\ UNCHANGED <<log, now, skew, up, conn, said, pane, sends, applied, refused, faults, gifts,
                   says, lateStart>>

\* messages::handle, ALIVE: leases::renew, and on its own alive claims::take_over.
ReadAlive(r) ==
    /\ UNCHANGED quiet
    /\ Next1(r) /\ Here(r).t = "alive"
    /\ LET m == Here(r)
           lapsed == {k \in Keys : m.r = r /\ own[r][k] \notin {None, r}
                                   /\ hold[r][k] = "waiting"
                                   /\ Lapsed(lease[r][own[r][k]], m.time)}
           claims == [i \in 1..Cardinality(lapsed) |->
                        LET k == SetToSeq(lapsed)[i] IN
                        Msg("claim", k, r, own[r][k], FALSE, req[r][k], "none", m.time)]
       IN
       /\ lease' = [lease EXCEPT ![r][m.r] = IF m.time > @ THEN m.time ELSE @]
       /\ sends' = [sends EXCEPT ![r] = @ \o claims]
    /\ cur' = [cur EXCEPT ![r] = @ + 1]
    /\ UNCHANGED <<log, now, skew, up, conn, kills, own, hold, pub, won, req, said, task, started,
                   reqs, heard, delivered, pane, outcome, applied, refused, faults, gifts, says, lateStart>>

\* messages::apply_act for a say: tools::acts say_or_hold keeps it for the task's next run.
ReadSay(r) ==
    /\ UNCHANGED quiet
    /\ Next1(r) /\ Here(r).t = "say"
    /\ LET p == cur[r] + 1
           m == Here(r)
           ok == m.r = r /\ own[r][m.k] = r /\ Active(r, m.k)
       IN
       \* A running task's agent gets the say at once; a queued one keeps it for its next run.
       /\ heard' = [heard EXCEPT ![r][m.k] =
              IF ok /\ task[r][m.k] = "queued" THEN @ \cup {p} ELSE @]
       /\ delivered' = [delivered EXCEPT ![r][m.k] =
              IF ok /\ task[r][m.k] = "running" THEN @ \cup {p} ELSE @]
       /\ applied' = [applied EXCEPT ![r][m.k] = IF ok THEN @ \cup {p} ELSE @]
       /\ refused' = [refused EXCEPT ![r] = IF m.r = r /\ ~ok THEN @ \cup {p} ELSE @]
    /\ cur' = [cur EXCEPT ![r] = @ + 1]
    /\ UNCHANGED <<log, now, skew, up, conn, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, pane, sends, outcome, faults, gifts, says, lateStart>>

\* outbox::tick: the alive message once a minute, and each changed hold of a key this runner owns.
Tick(r) ==
    /\ up[r] /\ ~Behind(r)
    /\ LET changed == {k \in Keys : own[r][k] = r /\ task[r][k] # "none"
                         /\ ~(hold[r][k] = "kept" /\ pub[r][k] = "waiting")
                         /\ \/ pub[r][k] # (IF pub[r][k] = "kept" /\ HoldOf(r, k) = "waiting"
                                            THEN "kept" ELSE HoldOf(r, k))
                            \/ pubSays[r][k] # heard[r][k]}
           newHold(k) == IF pub[r][k] = "kept" /\ HoldOf(r, k) = "waiting"
                         THEN "kept" ELSE HoldOf(r, k)
           helds == [i \in 1..Cardinality(changed) |->
                       LET k == SetToSeq(changed)[i] IN
                       HeldMsg(k, r, newHold(k), Clock(r), heard[r][k])]
           alive == Beats /\ said[r] # now
       IN
       /\ alive \/ changed # {}
       /\ sends' = [sends EXCEPT ![r] =
              (IF alive THEN Queue(@, Msg("alive", None, r, None, FALSE, 0, "none", Clock(r)))
               ELSE @) \o helds]
       /\ said' = [said EXCEPT ![r] = now]
       /\ pub' = [pub EXCEPT ![r] = [k \in Keys |-> IF k \in changed THEN newHold(k) ELSE pub[r][k]]]
       /\ pubSays' = [pubSays EXCEPT ![r] =
              [k \in Keys |-> IF k \in changed THEN heard[r][k] ELSE pubSays[r][k]]]
       /\ drained' = [drained EXCEPT ![r] = IF conn[r] /\ cur[r] = Len(log) THEN cur[r] ELSE -1]
    /\ UNCHANGED <<carried, noted, unsaid, unsays>> /\ UNCHANGED offerVars
    /\ UNCHANGED <<log, now, skew, up, conn, cur, kills, own, hold, won, req, lease, task,
                   started, reqs, heard, delivered, pane, outcome, applied, refused, faults, gifts, says,
                   lateStart>>

\* Admission's claims test (state/admission.rs) and outbox::cleared: a first run waits until
\* this runner has read its own `kept` back.
Admitted(r, k) ==
    /\ up[r] /\ ~Behind(r)
    /\ task[r][k] = "queued" /\ own[r][k] = r
    /\ ~(hold[r][k] # "kept" /\ pub[r][k] = "kept")
    /\ ~(hold[r][k] = "kept" /\ pub[r][k] = "waiting")

Reserve(r, k) ==
    /\ UNCHANGED quiet
    /\ Admitted(r, k) /\ hold[r][k] # "kept" /\ pub[r][k] # "kept"
    /\ ReadBack
    /\ sends' = [sends EXCEPT ![r] = Queue(@, Msg("held", k, r, None, FALSE, 0, "kept", Clock(r)))]
    /\ pub' = [pub EXCEPT ![r][k] = "kept"]
    /\ UNCHANGED <<log, now, skew, up, conn, cur, kills, own, hold, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, outcome, applied, refused, faults, gifts, says,
                   lateStart>>

\* daemon/tending.rs starts the run once outbox::cleared says yes.
StartRun(r, k) ==
    /\ UNCHANGED quiet
    /\ Admitted(r, k)
    /\ hold[r][k] = "kept" \/ ~ReadBack
    /\ task' = [task EXCEPT ![r][k] = "running"]
    /\ started' = [started EXCEPT ![r][k] = TRUE]
    /\ pane' = [pane EXCEPT ![r][k] = TRUE]
    /\ delivered' = [delivered EXCEPT ![r][k] = @ \cup heard[r][k]]
    /\ heard' = [heard EXCEPT ![r][k] = {}]
    /\ lateStart' = (lateStart \/ (TrueOwner(k) # r
                     /\ ~\E q \in 1..Len(log) : log[q].t = "claim" /\ log[q].k = k
                                                /\ log[q].given /\ log[q].from = r))
    /\ UNCHANGED <<log, now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said,
                   reqs, sends, outcome, applied, refused, faults, gifts, says>>

\* runtime::kill of a session that tools::cancel returned, after its transaction committed.
Kill(r, k) ==
    /\ UNCHANGED quiet
    /\ up[r] /\ k \in kills[r]
    /\ pane' = [pane EXCEPT ![r][k] = FALSE]
    /\ kills' = [kills EXCEPT ![r] = @ \ {k}]
    /\ UNCHANGED <<log, now, skew, up, conn, cur, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, sends, outcome, applied, refused, faults, gifts, says,
                   lateStart>>

\* outbox::flush: only a runner that read the log to its end publishes its queue, oldest first.
\* That end may be its last tick's: other runners' messages may land between that read and this.
Flush(r) ==
    /\ UNCHANGED quiet
    /\ up[r] /\ conn[r] /\ cur[r] \in {Len(log), drained[r]} /\ sends[r] # <<>>
    /\ Len(log) + Len(sends[r]) <= MaxLog
    /\ log' = log \o [i \in 1..Len(sends[r]) |-> Stamped(sends[r][i])]
    /\ sends' = [sends EXCEPT ![r] = <<>>]
    /\ UNCHANGED <<now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, outcome, applied, refused, faults, gifts, says,
                   lateStart>>

\* runners::acts::give from any machine `m` that reaches the log: a claim straight to the log.
\* Without force it refuses while the owner's lease is live on m's clock.
Give(m, k, to, force) ==
    /\ UNCHANGED quiet
    /\ gifts < MaxGifts /\ conn[m] /\ Len(log) < MaxLog
    /\ own[m][k] \notin {None, to} /\ hold[m][k] # "ended"
    /\ force \/ Lapsed(lease[m][own[m][k]], Clock(m))
    /\ log' = Append(log, Msg("claim", k, to, own[m][k], TRUE, req[m][k], "none", Clock(m)))
    /\ gifts' = gifts + 1
    /\ UNCHANGED <<now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, sends, outcome, applied, refused, faults, says,
                   lateStart>>

\* priory say KEY from machine `m`: sent to the runner m's state says owns the key.
Say(m, k) ==
    /\ UNCHANGED quiet
    /\ says < MaxSays /\ conn[m] /\ Len(log) < MaxLog
    /\ own[m][k] # None
    /\ log' = Append(log, Msg("say", k, own[m][k], None, FALSE, 0, "none", Clock(m)))
    /\ says' = says + 1
    /\ UNCHANGED <<now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, sends, outcome, applied, refused, faults, gifts,
                   lateStart>>

\* messages::apply_act for an unsay: tools::says::unsay takes back a say its task still keeps.
ReadUnsay(r) ==
    /\ Next1(r) /\ Here(r).t = "unsay"
    /\ LET m == Here(r)
           ok == m.r = r /\ own[r][m.k] = r /\ Active(r, m.k) /\ m.p \in heard[r][m.k]
       IN
       /\ heard' = [heard EXCEPT ![r][m.k] = IF ok THEN @ \ {m.p} ELSE @]
       /\ unsaid' = IF ok THEN unsaid \cup {m.p} ELSE unsaid
    /\ cur' = [cur EXCEPT ![r] = @ + 1]
    /\ UNCHANGED <<carried, pubSays, noted, unsays, drained>> /\ UNCHANGED offerVars
    /\ UNCHANGED <<log, now, skew, up, conn, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, delivered, pane, sends, outcome, applied, refused, faults, gifts,
                   says, lateStart>>

\* priory unsay KEY SAY from machine `m`: sent to the runner m's state says owns the key.
Unsay(m, k) ==
    /\ unsays < MaxUnsays /\ conn[m] /\ Len(log) < MaxLog
    /\ own[m][k] # None
    /\ \E q \in 1..Len(log) :
         /\ log[q].t = "say" /\ log[q].k = k
         /\ log' = Append(log, [Msg("unsay", k, own[m][k], None, FALSE, 0, "none", Clock(m))
                                 EXCEPT !.p = q])
    /\ unsays' = unsays + 1
    /\ UNCHANGED <<carried, pubSays, noted, unsaid, drained>> /\ UNCHANGED offerVars
    /\ UNCHANGED <<now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, sends, outcome, applied, refused, faults,
                   gifts, says, lateStart>>

\* moves::offer: the owner of a task that waits, unstarted and unreserved, offers it to runner
\* `to`, whose live want this stands for. Its room, filters and wait are left to `to`'s answer.
Offer(r, k, to) ==
    /\ offers < MaxOffers /\ to # r /\ up[r] /\ ~Behind(r)
    /\ own[r][k] = r /\ hold[r][k] = "waiting" /\ task[r][k] = "queued" /\ ~started[r][k]
    /\ pub[r][k] # "kept" /\ offs[r][k] = 0
    /\ ~\E i \in 1..Len(sends[r]) : sends[r][i].t = "offer" /\ sends[r][i].k = k
    /\ sends' = [sends EXCEPT ![r] =
           Queue(@, [Msg("offer", k, r, None, FALSE, req[r][k], "none", Clock(r)) EXCEPT !.to = to])]
    /\ offers' = offers + 1
    /\ UNCHANGED <<carried, pubSays, noted, unsaid, unsays, offs, ocl, ansd, drained>>
    /\ UNCHANGED <<log, now, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, outcome, applied, refused, faults, gifts,
                   says, lateStart>>

\* messages::handle, OFFERED: every runner keeps the open offer of a waiting key from its owner.
\* Its destination claims it, naming the offer, or declines it when its own checks fail.
ReadOffer(r, accept) ==
    /\ Next1(r) /\ Here(r).t = "offer"
    /\ LET p == cur[r] + 1
           m == Here(r)
           k == m.k
           open == own[r][k] = m.r /\ hold[r][k] = "waiting"
           answer == IF accept THEN [Msg("claim", k, r, m.r, FALSE, m.rq, "none", Clock(r))
                                       EXCEPT !.o = p]
                     ELSE [Msg("decline", k, r, None, FALSE, 0, "none", Clock(r)) EXCEPT !.o = p]
       IN
       /\ offs' = [offs EXCEPT ![r][k] = IF open THEN p ELSE @]
       /\ ocl' = [ocl EXCEPT ![r][k] = IF open THEN 0 ELSE @]
       /\ sends' = IF open /\ m.to = r /\ ~Active(r, k) THEN [sends EXCEPT ![r] = Queue(@, answer)]
                   ELSE sends
       /\ cur' = [cur EXCEPT ![r] = p]
    /\ UNCHANGED <<carried, pubSays, noted, unsaid, unsays, offers, ansd, drained>>
    /\ UNCHANGED <<log, now, skew, up, conn, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, outcome, applied, refused, faults, gifts,
                   says, lateStart>>

\* messages::handle, DECLINED: an unanswered offer closes, and its owner may offer again.
ReadDecline(r) ==
    /\ Next1(r) /\ Here(r).t = "decline"
    /\ LET m == Here(r) IN
       offs' = [offs EXCEPT ![r][m.k] = IF @ = m.o /\ ocl[r][m.k] = 0 THEN 0 ELSE @]
    /\ cur' = [cur EXCEPT ![r] = @ + 1]
    /\ UNCHANGED <<carried, pubSays, noted, unsaid, unsays, offers, ocl, ansd, drained>>
    /\ UNCHANGED <<log, now, skew, up, conn, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, sends, outcome, applied, refused, faults,
                   gifts, says, lateStart>>

\* A daemon stops between two transactions: a crash, a stop, or an upgrade's swap. Its state file
\* and its runs' tmux panes stay; the sessions it meant to kill are forgotten.
Crash(r) ==
    /\ UNCHANGED <<sayVars, offerVars>>
    /\ drained' = [drained EXCEPT ![r] = -1]
    /\ up[r] /\ faults < MaxFaults
    /\ up' = [up EXCEPT ![r] = FALSE]
    /\ kills' = [kills EXCEPT ![r] = {}]
    /\ faults' = faults + 1
    /\ UNCHANGED <<log, now, skew, conn, cur, own, hold, pub, won, req, lease, said, task, started,
                   reqs, heard, delivered, pane, sends, outcome, applied, refused, gifts, says, lateStart>>

\* The daemon starts again: reconcile::kill_ended kills the panes of runs that ended.
Restart(r) ==
    /\ UNCHANGED quiet
    /\ ~up[r]
    /\ up' = [up EXCEPT ![r] = TRUE]
    /\ pane' = [pane EXCEPT ![r] = [k \in Keys |-> @[k] /\ task[r][k] = "running"]]
    /\ UNCHANGED <<log, now, skew, conn, cur, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, sends, outcome, applied, refused, faults, gifts, says,
                   lateStart>>

\* The runner's link to the log is cut, and comes back.
Cut(r) ==
    /\ UNCHANGED <<sayVars, offerVars>>
    /\ drained' = [drained EXCEPT ![r] = -1]
    /\ conn[r] /\ faults < MaxFaults
    /\ conn' = [conn EXCEPT ![r] = FALSE]
    /\ faults' = faults + 1
    /\ UNCHANGED <<log, now, skew, up, cur, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, sends, outcome, applied, refused, gifts, says,
                   lateStart>>

Heal(r) ==
    /\ UNCHANGED quiet
    /\ ~conn[r]
    /\ conn' = [conn EXCEPT ![r] = TRUE]
    /\ UNCHANGED <<log, now, skew, up, cur, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, sends, outcome, applied, refused, faults, gifts,
                   says, lateStart>>

Advance ==
    /\ UNCHANGED quiet
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<log, skew, up, conn, cur, kills, own, hold, pub, won, req, lease, said, task,
                   started, reqs, heard, delivered, pane, sends, outcome, applied, refused, faults, gifts,
                   says, lateStart>>

Next ==
    \/ \E k \in Keys : Request(k)
    \/ \E r \in Runners :
         \/ ReadRequest(r) \/ ReadClaim(r) \/ ReadHeld(r) \/ ReadAlive(r) \/ ReadSay(r)
         \/ ReadUnsay(r) \/ Tick(r) \/ Flush(r) \/ Crash(r) \/ Restart(r) \/ Cut(r) \/ Heal(r)
         \/ \E k \in Keys : Reserve(r, k) \/ StartRun(r, k) \/ Kill(r, k)
         \/ ReadDecline(r) \/ \E accept \in BOOLEAN : ReadOffer(r, accept)
         \/ \E k \in Keys, to \in Runners : Offer(r, k, to)
    \/ \E m \in Runners, k \in Keys : Say(m, k) \/ Unsay(m, k)
    \/ \E m, to \in Runners, k \in Keys, force \in BOOLEAN : Give(m, k, to, force)
    \/ Advance

\* A live runner keeps reading, ticking, publishing and starting; a stopped one starts again.
Fairness ==
    \A r \in Runners :
        /\ WF_vars(ReadRequest(r) \/ ReadClaim(r) \/ ReadHeld(r) \/ ReadAlive(r) \/ ReadSay(r)
                   \/ ReadUnsay(r) \/ ReadDecline(r) \/ ReadOffer(r, TRUE) \/ ReadOffer(r, FALSE))
        /\ WF_vars(Flush(r)) /\ WF_vars(Restart(r)) /\ WF_vars(Heal(r))
        /\ \A k \in Keys : WF_vars(Kill(r, k))

Spec == Init /\ [][Next]_vars /\ Fairness

-----------------------------------------------------------------------------
\* Properties.

Given(k, r) == {q \in 1..Len(log) : log[q].t = "claim" /\ log[q].k = k /\ log[q].given
                                    /\ log[q].from = r}

\* At most one runner runs a key, except after a person's gift of it from the other runner, and
\* only until that runner has read the gift with its daemon up and its kill done.
NoDoubleRun ==
    \A k \in Keys, x, y \in Runners :
        (x # y /\ pane[x][k] /\ pane[y][k]) =>
            \E old \in {x, y} :
                \E q \in Given(k, old) : cur[old] < q \/ ~up[old] \/ k \in kills[old]

\* A runner starts no run of a key the log already gave another runner, except by a gift.
NoStartAfterLoss == ~lateStart

\* A runner that has read a claim taking its key runs nothing of it once its daemon is up and its
\* kill is done: a runner back from silence stops before it writes.
StopsOnceRead ==
    \A r \in Runners, k \in Keys :
        (pane[r][k] /\ up[r] /\ k \notin kills[r]) => own[r][k] = r

\* Each request a runner read after its task's request is routed into that task.
NoLostRequest ==
    \A r \in Runners, k \in Keys :
        (Active(r, k) /\ own[r][k] = r) =>
            \A p \in 1..cur[r] : (IsReq(p, k) /\ p >= req[r][k]) => p \in reqs[r][k]

\* The says of a consent to `x` that `x` has yet to read: queued on its owner, or on the log past x.
InConsent(k, x) ==
    UNION ({log[q].s : q \in {q \in cur[x] + 1..Len(log) : IsConsent(log[q], k, x)}}
           \cup UNION {{sends[y][i].s : i \in {i \in 1..Len(sends[y]) : IsConsent(sends[y][i], k, x)}}
                      : y \in Runners})

\* Each say applied to a task reaches a run of it on any runner, is still kept for the next run
\* of an active task, travels to a runner that has yet to read the claim that gives it the key,
\* or the held message that carries it before that claim,
\* was taken back, or its runner told the person it stayed behind.
NoLostSay ==
    \A r \in Runners, k \in Keys : \A p \in applied[r][k] :
        \/ \E x \in Runners : p \in delivered[x][k]
        \/ \E x \in Runners : p \in heard[x][k] /\ Active(x, k)
        \/ \E x \in Runners : p \in carried[x][k]
               /\ \E q \in cur[x] + 1..Len(log) : log[q].t = "claim" /\ log[q].k = k /\ log[q].r = x
        \/ \E x \in Runners : \E q \in cur[x] + 1..Len(log) :
               /\ log[q].t = "held" /\ log[q].k = k /\ p \in log[q].s
               /\ \E c \in q + 1..Len(log) : log[c].t = "claim" /\ log[c].k = k /\ log[c].r = x
        \/ \E x \in Runners : p \in InConsent(k, x)
        \/ p \in unsaid
        \/ p \in noted

\* No requested key is lost: the log never refuses an owner's consent, which drops its copy, and
\* the key's owner holds an active task of it, has yet to read what gave it the key, or has its
\* consent to a move on the way.
NoLostTask ==
    \A k \in Keys :
        LET f == Folded(k) IN
        /\ ~f.bad
        /\ (f.o # None /\ f.h # "ended") =>
              \/ Active(f.o, k)
              \/ cur[f.o] < f.since
              \/ \E i \in 1..Len(sends[f.o]) : IsConsent(sends[f.o][i], k, sends[f.o][i].to)

\* No say reaches the runs of two runners, unless a person gave the key, which starts it over.
SayOnce ==
    \A k \in Keys, x, y \in Runners :
        (x # y /\ delivered[x][k] \cap delivered[y][k] # {}) =>
            \E q \in 1..Len(log) : log[q].t = "claim" /\ log[q].k = k /\ log[q].given

\* A say a runner took back reaches no run.
NoUnsaidRun ==
    \A k \in Keys, x \in Runners : unsaid \cap delivered[x][k] = {}

NoLostMessage == NoLostRequest /\ NoLostSay /\ SayOnce /\ NoUnsaidRun

\* Each say its target read is applied or refused, and the refusal goes back on the log.
SayOutcome ==
    \A r \in Runners : \A p \in 1..cur[r] :
        (log[p].t = "say" /\ log[p].r = r) => (p \in applied[r][log[p].k] \/ p \in refused[r])

\* Once faults stop, every requested key has an owner on every runner.
AcceptedEventuallyClaimed ==
    \A k \in Keys :
        (\E p \in 1..Len(log) : IsReq(p, k)) ~> (\A r \in Runners : own[r][k] # None)

\* Not a property: TLC breaks it with a trace in which a moved task runs on its destination, which
\* shows that the offer configs reach a move.
NoMovedRun ==
    ~\E x \in Runners, k \in Keys : pane[x][k] /\ \E q \in 1..Len(log) : IsConsent(log[q], k, x)

Bounds == Len(log) <= MaxLog

=============================================================================
