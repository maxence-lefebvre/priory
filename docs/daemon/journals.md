# Journals

A journal is the state one trigger keeps between its runs: entries in log order and documents by
name. It lives on the log every runner reads, so any runner can run an automation and start from
where its last run stopped. [How to move an automation's files onto its
journal](../journals.md) sets one up, [triggers.md](../reference/triggers.md#journal) lists its
keys, [tools.md](../reference/tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger)
its tools, and [events.md](../reference/events.md#journals) its messages and how every runner
folds and prunes them.

## Why one journal per trigger

A schedule trigger without a fixed `key` starts a new task on each firing, and that task may land
on any runner. A journal per task would start empty on every run. A journal per trigger reaches
every run of the automation, and a trigger with a fixed `key` gets the same journal either way. A
task that a person requests, whose trigger is `cli`, has no journal.

## Why a journal is not a memory

| | Memory | Journal |
| - | ------ | ------- |
| What it holds | One fact for every run of the factory | One automation's working state |
| Who reads it | Every task's runs, once a person accepts it | The runs of one trigger, and the triggers that list it in `reads` |
| Who checks it | A person accepts each candidate | Nobody: the next run trusts it as it trusted its own files |
| Size | 4096 bytes | Entries up to 16 KB, documents up to 256 KB, 8 MB a journal |
| Lifetime | Until a person retires it | Pruned by the trigger's `keep` |

A memory reaches the instructions of every later run, so a person reviews it. A journal reaches
only the next runs of one automation, which writes one or more entries a run. Reviewing those would
bury the desk. A run that learns a fact every task should know still calls `remember`.

## Why the log

Each write is a message on the log, and every runner folds it into its own state file. A run then
reads its journal from its own runner's tables, even while the log is away. The log gives every
runner one order, an offline runner catches up on its next tick, and herdr-bus works as Postgres
does with no second store or role. The cost is that every runner stores every journal, and the log
grows with every write until [`priory log compact`](../journals.md#compact-the-log) deletes what
every reader passed. Every decision a runner makes reads only the message and the log before it, so
runners that replay the log keep the same tables.

## Security

- The intake's and the gateway's log roles list the types each may insert, and neither lists a
  `priory.journal.*` type.
- A run writes only its own task's trigger's journal: the daemon finds the trigger from the run's
  session, so a run cannot name another. A runner refuses a write whose `task` no request of its
  `trigger` names. A runner whose log password leaks can still write any journal, as it can answer
  any ask.
- Journal text is untrusted: the last run wrote it from issues and pages it read. A run gets it as
  a tool result, never in its instructions.

## Failure modes

| What fails | What happens |
| ---------- | ------------ |
| The log is away during a run | The run reads its runner's tables, which may lack another runner's last writes. Its own writes wait in `sends` |
| Two runs of one trigger at once | Their entries interleave in log order, and the later put of a document wins. A trigger that cannot take this sets a fixed `key` |
| A write over a limit | The tool fails and writes nothing; the run decides what to drop |
| A clock that runs ahead | Each message moves the shared journal clock by at most one day, so entries stay longer than `keep`, never shorter |

## Known limits

- A write is screened for credentials, not for the factory's private terms.
- The CLI reaches a journal from a run's pane through `PRIORY_SESSION` only, not from a `run`
  action through `PRIORY_TASK`.
- When a Linear issue moves to another team, a run of the renamed task finds no request of its new
  key, so its journal writes fail. `priory log compact` keeps every write of such a trigger.
- Every runner must run the same version, since an older one counts entries the others pruned.
- A factory whose journal writes come less often than daily has a clock that trails real time, so
  it keeps entries longer and compacts little.
- An import trusts the log's writer roles: only a runner's daemon role may publish journal types,
  and a run's shell refuses `import`. `import` has no log role of its own yet.

## Open questions

- **Documents over 256 KB.** A blob table on the diocese, keyed by hash, would carry them, at the
  price of a second store and a second path on herdr-bus. No known automation needs one yet.
- **Dreaming.** The dreaming step could read journals, read-only, through `reads` on its trigger,
  so its proposed memories draw on what automations noted ([dreaming.md](../design/dreaming.md)).
