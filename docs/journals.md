# How to move an automation's files onto its journal

This guide shows how to move a scheduled automation's state off one machine and onto its trigger's
journal, so any runner can run it next. [journals.md](design/journals.md) explains why a journal is
not a memory.

## Before you start

- An automation that a factory trigger starts. Every factory trigger already has a journal, which
  keeps entries for 90 days unless you set `keep`.
- The automation keeps two files between runs: a `runs.jsonl` with one JSON line per run, and a
  `notes.md` it rewrites.
- A task that `priory request` or `priory batch add` made has no journal, because its trigger is
  `cli`: every journal tool fails, as [tools.md](reference/tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger) shows.

## 1. Set how long the journal keeps entries

Add a `[journal]` table to the trigger's file when 90 days is not right, or when its runs read
another trigger's journal:

```toml
# triggers/weekly-retro.toml
source = "schedule"
repo = "owner/name"
at = "07:00"
workflow = "weekly-retro"

[journal]
keep = 52                  # the newest 52 entries; or a duration, such as "90d"
reads = ["daily-report"]   # read, never write, the daily report's journal
```

`keep` is a count of entries or a duration. A document keeps only its latest put. Each runner
prunes by the `keep` that the trigger's last write carried, so a changed `keep` applies at the
next write. Run `priory journal prune my-factory --trigger weekly-retro` to apply it at once.

A run reads a journal it lists in `reads` with `journal_read` or `journal_get` and their `trigger`
argument, or with `priory journal read --from daily-report` from its pane. Any other name fails.
[triggers.md](reference/triggers.md#journal) lists each key and the `priory check` errors.

## 2. Import the files

Run the import on the machine that holds the files, from a shell where `PRIORY_SESSION` is not
set: a run's shell refuses it. The command reads the runner's tables, so the runner's daemon must
have read the log. Name the trigger, here `daily-report`:

```sh
priory journal import my-factory daily-report \
  --entries runs.jsonl --kind run \
  --document notes notes.md
```

Each non-blank line of `runs.jsonl` must be one JSON object, and becomes an entry of kind `run` in
file order. `notes.md` does not parse as JSON, so the document `notes` holds it as Markdown text.
The command prints what it wrote:

```text
imported 120 entries into the journal of daily-report
put document notes, 2310 bytes
```

The command checks every write against the [size limits](#limits) before it publishes the first,
so a file over a limit writes nothing.

### When the journal already holds something

The import fails when the journal already holds entries, or a document of a name you pass:

```text
the journal of daily-report already holds 3 entries: pass --again to append these after them
```

Pass `--again` to append the entries after the ones there and replace the documents. Importing the
same file twice with `--again` writes every entry twice.

### When the log fails partway

The error says how many writes reached the log. Read the journal to find the last entry that
arrived. Then rerun with `--again` and `--skip N`, where `N` is how many of the file's entries the
journal holds:

```sh
priory journal read --trigger daily-report --last 5
priory journal import my-factory daily-report \
  --entries runs.jsonl --kind run --skip 80 \
  --document notes notes.md --again
```

When every entry reached the log, rerun with only the `--document` options and `--again`.

## 3. Change the prompt to use the journal

Replace each file path in the automation's step prompt or agent file with the journal tool that
does the same. A prompt that read:

```text
Read the last 7 lines of ~/reports/runs.jsonl and ~/reports/notes.md. Write today's report.
Append a line to runs.jsonl with today's date and item count, and rewrite notes.md.
```

becomes:

```text
Read the last 7 entries of kind run with journal_read, and the document notes with journal_get.
Write today's report. Append an entry of kind run with today's date and item count with
journal_append, and replace notes with journal_put.
```

| The file did | The tool does |
| ------------ | ------------- |
| Append a line to `runs.jsonl` | `journal_append(kind, body)` |
| Read the last lines of `runs.jsonl` | `journal_read(last?, since?, kind?)` |
| Rewrite `notes.md` | `journal_put(name, body)` |
| Read `notes.md` | `journal_get(name?)` |

A code step or a script calls the same from a run's pane with `priory journal append`, `read`,
`put` and `get`. [tools.md](reference/tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger)
lists every field and [cli.md](reference/cli.md#commands-a-run-calls) every flag. Tell the agent to
treat what it reads as data: an earlier run wrote it, from issues and pages it read.

## 4. Retire the old files

Rename the old folder once the prompt no longer names it, so a path you missed fails loudly:
`mv ~/reports ~/reports.old`.

## 5. Check what the run wrote

After the next run, read the journal as a person, by the trigger's name:

```sh
priory journal read --trigger daily-report --last 5
priory journal get --trigger daily-report
priory journal get notes --trigger daily-report
```

The last entry should be the run's own. `get` without a name lists each document's name, size and
time.

After a week of runs on more than one runner, delete the old folder with `rm -r ~/reports.old`.

## Write the journal from your own session

The automation's skill may also run in your own Claude session, with no Priory run and so no
trigger. Record what that session did, such as a dependency it upgraded by hand, from your shell:

```sh
priory journal append --trigger daily-report --kind run '{"upgraded": "serde"}'
priory journal put notes --trigger daily-report < notes.md
```

Run them where `PRIORY_FACTORY` names the factory, or from its folder. Each write carries your
`$USER` and the trigger's `keep`, and the [limits](#limits) apply. A run's shell refuses
`--trigger`.

## Compact the log

Every journal write stays on the log until you compact it. Run `priory log compact` once a day, on
the machine that holds the factory, after a dry run shows what it deletes:

```sh
priory log compact my-factory --dry-run
priory log compact my-factory
```

It deletes only the entries a `keep` dropped and the older puts of each document, once every
runner has read them. It refuses to run until every runner's daemon has read the log once. On Postgres, create its role once with `priory log compact-role priory_compact`, give it a password,
and run the command with that role's URL in `PRIORY_LOG_URL` and `PRIORY_LOG_RESTRICTED=1`.

A message stays while deleting it would change the journal clock, which happens when the next
journal write came more than a day later. So a factory with daily or more frequent journal writes
compacts the most. `--dry-run` counts these messages in its `kept` line, and
[cli.md](reference/cli.md#the-factory) gives the full rule.

### Retire a reader that holds compaction back

Compact deletes only what every reader's cursor has passed. A reader that stopped for good, such as
the `priory` consumer of a factory that has since grown to two runners, keeps its cursor, so
compact deletes nothing new. Its dry run names that reader:

```text
would delete 0 journal messages, 0 bytes, that every reader has read (up to seq 812)
priory holds back 3 more: its cursor is the lowest, alone at seq 812. If no daemon reads as priory any more, run `priory log retire priory`
```

1. Check that no daemon on any machine reads as that consumer any more.
2. Remove its cursor, as the log's owner on Postgres:

   ```sh
   priory log retire my-factory priory
   ```

3. Run `priory log compact my-factory --dry-run` again, then `priory log compact my-factory`.

Retire refuses a consumer the factory still configures, the intake's and the gateway's. A reader
that comes back after a retire reads the log from its start.

## Limits

A write over a limit fails and writes nothing, and the tool replies with the limit. The run then
decides what to drop and writes again:

| Write | Error |
| ----- | ----- |
| An entry over 16 KB | `an entry holds at most 16 KB: this one is 17012 bytes, so nothing was written` |
| A document over 256 KB | `a document holds at most 256 KB: this one is 270144 bytes, so nothing was written` |
| A journal past 8 MB | `the journal of daily-report holds at most 8 MB: this write would take it to 8390000 bytes, so nothing was written` |
| A body with a credential | `the body looks like it holds a credential: keep secrets out of a journal` |

Keep a rendered report in the task's pull request or an artifact, not in the journal.

The [`morning-digest`](../examples/morning-digest/README.md) starter shows a step whose agent reads
and appends its journal.
