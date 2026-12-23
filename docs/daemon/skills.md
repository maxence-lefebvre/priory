# Skills, instructions and memories

Skills, instructions and memories are the factory's shared know-how: how to do a kind of work, the
text before every agent's own prompt, and facts every run gets. Sharing them means each run starts
with what the factory already knows, on whichever runner it lands.

A factory's `skills/` folder, `instructions.md` and `memories/` folder reach every run on every
runner, through the factory checkout each runner already has (R11.1). A kit repository that `[kit]`
names adds its own, and a memories repository that `[memories]` names adds memories. This page
explains how each harness gets them, how a run records what it got, and how memories that agents
write reach other runs once a person accepts them.

```text
instructions.md                    # optional: text before every agent's own prompt
skills/<name>/SKILL.md             # one folder per skill, with any files beside SKILL.md
memories/<name>.md                 # one fact per file, with a description
```

`SKILL.md` starts with a YAML frontmatter, as Claude Code's skills do. `priory check` refuses a skill
whose frontmatter has no `name` or no `description`, or whose `name` differs from its folder. Priory
also reads `paths` (see [Skills and memories by path](#skills-and-memories-by-path)) and passes the
other keys through to the harness.

These files belong to the factory, not to a person: runs are the factory's work, and one task must
behave the same on every runner. A run keeps reading the person's own `~/.claude` or `~/.codex`:
Priory adds the factory's files through launch flags, for that run only, and writes nothing in
either folder. A claude.ai cloud session is not a runner and gets none of this. A cloud machine
that runs a Priory daemon is an ordinary runner.

## A Claude Code run

Before the run starts, the daemon writes a plugin folder for the factory's skills,
`$PRIORY_HOME/kit/<hash>/plugin/`, with `.claude-plugin/plugin.json` naming the plugin `priory` and
each skill under `skills/<name>/`, byte for byte. The hash covers the skills' names, paths and bytes,
so a later run with the same skills reuses the folder. The folder is written under a temporary name,
made read-only and renamed into place, so a crash never leaves half a plugin. The run gets
`--plugin-dir <that folder>`, and Claude Code shows its skills as `priory:<name>` for that session
only.

With instructions or memories, the run gets `--append-system-prompt-file` in place of
`--append-system-prompt`. The file, `$PRIORY_HOME/prompts/<session>.system.md`, holds the
instructions, the memory index, then the agent's own prompt and the [writing guide](writing.md),
each after a blank line. tmux refuses a command over about 16 KiB, so instructions of any size reach
Claude through the file. The daemon writes it again at each launch, so a resumed session gets the
current text.

## A Codex run

A Codex run gets the instructions, the memory index, the skill index and the agent's own prompt in
`developer_instructions`, on its command line. `priory check` refuses a Codex agent whose
`developer_instructions` pass 8192 bytes, which keeps the command under tmux's limit with Priory's
hooks and tools (see [agents.md](../reference/agents.md) for the error).

Codex reads skills only from its own home folder, the repository's `.agents/skills` and its installed
plugins, and no `-c` override adds a folder. So a Codex run gets an index instead: the path of the
same read-only plugin folder's `skills/`, then one line per skill with its `SKILL.md` path and
description. Codex's sandbox reads any file, so the agent reads a skill where it is. Codex does not
list these skills in its own picker.

## Memories

A memory is one fact in `memories/<name>.md`, with a `name` and a `description` in its frontmatter.
[memories.md](../reference/memories.md) holds the file's rules, the index's text and the
`priory check` errors.

Before a run starts, the daemon copies the memories, byte for byte, into a snapshot,
`$PRIORY_HOME/kit/<hash>/memories/`, named by a hash of the memories. A later run with the same
memories reuses the folder. A changed memory gets a new folder, and an earlier run's folder stays as
it was. The run gets an index after the instructions and before the agent's own prompt: the
snapshot's folder, then one line per memory with its file name and description. The agent reads a
memory's file when its description fits its task, so a long memory costs nothing until it is
needed. A Claude Code run also gets `--add-dir <snapshot>`, so it reads the files without a
permission prompt.

An agent writes memories with the `remember` and `forget` tools (see
[Memories agents write](#memories-agents-write)). A memory in git changes only through a pull
request, which a person reviews.

## Skills and memories by path

An index works only when the agent picks the right line from it, and a long kit makes it miss more
often. So a skill or memory can name the files it is about, with `paths` in its frontmatter: globs
relative to the root of the task's repository (see
[memories.md](../reference/memories.md#path-globs)).

When a Claude Code run reads, edits or creates a file a glob matches, Priory adds that skill's
`SKILL.md` or that memory's file to the run's context, before the tool runs. Code decides, so
nothing relies on the model picking the line. A run gets each file once, however many matching
files it touches. The skill or memory stays in the index too.

1. Before the run starts, the daemon writes the skills and memories with `paths`, each with its
   globs and text, to a read-only `$PRIORY_HOME/kit/<hash>/paths/paths.json`. The run's pane gets
   `PRIORY_PATHS`, that file, and `PRIORY_WORKTREE`, the task's worktree.
2. Claude runs `priory hook PreToolUse` before every `Read`, `Edit`, `Write`, `MultiEdit` and
   `NotebookEdit` call, as it does before `Bash` and MCP calls for the [tool guard](guard.md). The
   hook matches the file the call names, relative to the worktree, against each glob. A file
   outside the worktree matches nothing.
3. On a match, the hook asks the daemon which matching files the run has not got yet, and waits up
   to 1 second. The daemon records each new one against the run and replies with them.
4. The hook prints each new file's text as the call's `additionalContext`, after a line that names
   the skill or memory, its file, and the path and glob that matched. It never denies the call.

A daemon that does not answer counts every match as new, so a run then gets a file again rather than
never. A resumed session is a new run, so it gets each file again at its first match.

Limits: a Codex run gets no file by path, since Codex reads files through its shell. A `cat` in
`Bash`, or a search with `Grep` or `Glob`, brings in nothing. A memory written with `remember` has no
`paths`.

## Memories agents write

A memory reaches every later run, so it is a path for a prompt injection to persist. That is why a
memory travels on the log as a candidate, reaches other tasks only once a person accepts it, and
reaches git only through a pull request a person merges. A run never pushes to the kit itself:
every runner would need push rights, and an agent would write into every later run's instructions
with no review.

A memory one run learns must reach runs on every runner, and a poisoned memory must not. So an
agent's memory travels on the log, as a candidate, and a person accepts it before other tasks get
it.

### Candidates

Each `remember` or `forget` call is one candidate (see
[tools.md](../reference/tools.md#remembername-description-text-forgetname-and-memoryname)). The daemon
stores it in its state file, then publishes it as `priory.memory.written` through its queue, as it
does a claim, so a runner cut off from the log publishes it once the link is back. A later write of
the same name is a new candidate, never an edit. A forget is a tombstone for its name.

`remember` refuses an exact repeat of the memory the task sees, of a candidate that waits for a
person, or of one a person dropped, while a changed text under the same name is a correction (see
[memories.md](../reference/memories.md#errors-from-the-tools)). The runner that serves the call
applies this rule, and only to its own writes: two runners can write the same text before either
reads the other.

Every runner records each candidate as it reads the log, in log order, including a
[view-only machine](runners.md#a-machine-that-only-views), where a person can accept or drop one too.
A runner refuses a candidate that breaks the rules of `remember`, since anyone who can publish on the
log can write one.

The daemon writes one kind of candidate itself: a lesson, when a person rejects an approval with a
note. The factory's pre-review reads it before that step asks a person (see
[score.md](score.md#pre-review) and [memories.md](../reference/memories.md#lessons)).

### Which run gets which candidate

A run gets the kit's memories, then the memories repository's, then the factory's, then, in log
order, each accepted candidate at the place of its accept, and each candidate its own task wrote on
this runner and no person dropped, at the place of its write. One not read back from the log yet
comes last. A forget removes the memory of its name, wherever it came from. So:

- The task that wrote a candidate gets it at its next run, such as the run an answer resumes.
- Another task gets it only once a person accepts it, on any runner, since every runner reads the
  accept.
- Accepting a candidate never accepts a later write of the same name, so unreviewed text never
  inherits an accept.
- Between two accepted candidates of one name, the later accept in log order wins on every runner.

The memories a run gets go into its snapshot and index, as above. An accepted candidate changes the
run's `kit_hash`, so a shared session reads it as a change to its agent's prompt. The `memory(name)`
tool replies with the file the caller's task sees at the time of the call.

### Accepting a candidate

The desk shows one `memories` item while any candidate waits (see
[desk.md](desk.md#memory-candidates)). A person reads the candidates and accepts or drops each with
`priory memories` (see [memories.md](../reference/memories.md#priory-memories)), or with Accept and
Drop on the web Desk, beside each candidate's full text and the text it replaces.

Each verdict goes on the log, and every runner applies it as it reads it. A drop also takes the
candidate from its own task's later runs. A candidate takes one verdict, the first in log order,
with one exception: dropping an accepted candidate retires it, out of every later run and the daily
pull request, so a wrong accept is not kept for good.

### Accepted memories move into the kit

Accepted candidates live in the log and in each state file. A daily pull request moves them into the
memories repository, or into the kit repository when `[memories]` is unset, where a person merges
them. Below, "the kit" means whichever of the two it is. A schedule trigger starts it, and a code
step with the `open-memories-pr` action opens it, as in
[`examples/dreaming/`](../../examples/dreaming/README.md). Each firing is a task request, so one
runner wins its claim and runs the step (see [runners.md](runners.md#claims)). That runner:

1. Fetches the kit's `ref` into its mirror under Priory home.
2. Takes, for each name, the accepted candidate whose accept came last in log order. A pending,
   dropped or retired candidate never goes in.
3. On top of the ref's commit, writes each accepted memory to the memories folder, byte for byte the
   file runs get, and removes the file of each accepted forget. With an `index` key, it also writes
   that file (see [An index for interactive sessions](#an-index-for-interactive-sessions)).
4. When that changes no file, ends `unchanged` and pushes nothing, so after a merge the next firing
   proposes nothing.
5. Otherwise pushes the commit to the kit's `priory/memories` branch with git's own credentials,
   replacing what the branch held.
6. Opens a pull request from `priory/memories` onto the kit's `ref`, or the default branch, with
   `gh pr create`, or edits the one already open.

The body lists each memory the commit adds, changes or removes, with its candidate's id, task,
runner and accept time. The commit is authored by `Priory <priory@localhost>` and dated at the last
accept, so the same memories on the same ref make the same commit. The step needs push rights and a
signed-in `gh` on the runner that wins the claim. A runner without them ends the step `failed`, with
git's or gh's error.

### The kit takes over a name

Once the kit holds an accepted memory, the kit's file of that name is the one to edit. So each time
a runner fetches the kit or the memories repository, it reads the history of the memories folder up
to the commit runs get. An accepted candidate's file counts as held when, byte for byte, the commit
runs get holds it at `<folder>/<name>.md`, or a commit made at or after the accept wrote it there.
For each held one, the repository takes the name over up to that accept. Every candidate and forget
of the name written or accepted up to it stops overriding the repository's file:

- A person merges the pull request, then edits the memory in git. The next fetch gives runs the
  edit, and the next pull request proposes nothing for that name.
- A candidate accepted after the takeover overrides the file again, until the kit holds its text
  too.
- A file that only an older commit held takes nothing over. A candidate that brings back a text
  the kit deleted or replaced before the accept keeps reaching runs until the kit holds it again.
- The candidates stay in the state file, so the repeat rule and `priory memories --all` still read
  them.

Each runner decides from its own fetch, so a takeover reaches each runner within its `every`. An
accepted forget takes nothing over: it hides the name until a later accept of that name is taken
over. A factory memory of the name still hides the kit's file after a takeover, as it does any kit
memory.

### An index for interactive sessions

A person who uses the kit as their own repository of instructions can import an index of its
memories into their `CLAUDE.md`. `index` under `[memories]`, or under `[kit]` without `[memories]`,
names that file (see [factory.md](../reference/factory.md#kit)). Each pull request writes it in the
same commit: a short header that names the memories folder relative to the index file, then
`- <name>.md: <description>` for each memory the folder holds after the commit, sorted by name.
An index that already matches changes nothing, so a merged pull request still ends the next firing
`unchanged`.

### Limits

- A retire does not change a pull request already open: close it.
- `priory/memories` is Priory's own branch: each firing rebuilds it, so a commit pushed to it is
  lost.
- The kit's `ref` must be a branch, or unset, for the pull request to open onto it.
- Write access to the log equals a person's accept, as it does an answer (see
  [runners.md](runners.md#every-runner-reads-the-whole-log)).
- The credential check matches common key shapes only, not the factory's own secret values. A
  memory reaches other tasks only after a person reads it, so read each one for secrets and for
  instructions an issue may have planted.

The plugin folder, the memory snapshot and the kit checkout are read-only: each file is `0444` and
each folder `0555`. An agent can still make them writable with a shell, so before each run the
daemon checks its plugin folder and memory snapshot again, and writes again a folder whose files,
bytes or modes differ. A kit checkout is checked each time the runner loads its commit. An edit made
while a run is live can still reach that run.

## A kit repository

`[kit]` in `factory.toml` names a git repository whose skills, instructions and memories every run
gets too (see [factory.md](../reference/factory.md#kit) for its keys).

Each runner fetches it on its own, with git's own credentials, such as an SSH key or a credential
helper. Priory reads no token, and a fetch that would prompt for one fails. The runner fetches the
ref at daemon start, before it starts any run, and again every `every`, off the daemon's thread. A
new commit applies to runs that start after the fetch. A live run keeps the files it started with,
and a resumed session's next run gets the newer commit.

The fetch goes into a bare mirror, `$PRIORY_HOME/kit/repos/<hash>.git`. The runner checks out the
three paths `[kit]` names, the skills folder, the instructions file and the memories folder, of the
commit into `$PRIORY_HOME/kit/<commit>/`, read-only, and loads them as `priory check` loads a
factory's files. No other file of the commit is checked out. A symbolic link in the kit becomes a
file that holds its target.

The bare mirror still holds the whole repository, and a run with a shell can read it. So keep no
secret and no private note in a kit repository. A kit is code that steers every run, like the
factory: point `[kit]` only at a repository the factory's owner controls.

Offline is normal, so a failed fetch never blocks runs. A runner that had a good commit keeps it,
even across a restart, and one with no good commit yet starts runs without the kit. A commit whose
files `priory check` would refuse is refused whole, as a failed fetch is. Either way the desk says
so after the intake's banner (see [desk.md](desk.md#intake-banner)), until a fetch works:

```text
the kit fails to fetch since 2026-11-21T09:00:00Z: git fetch /srv/abbey.git main: fatal: '/srv/abbey.git' does not appear to be a git repository; runs keep commit 7876b593d4a6
```

The kit's files come first, then the memories repository's, then the factory's. A factory skill or
memory hides the kit's of the same name, and the daemon's log names each one it hides. A run gets the
kit's instructions, a blank line, then the factory's `instructions.md`. The run's plugin folder,
memory snapshot and `kit_hash` cover the merged files.

## A memories repository

`[memories]` in `factory.toml` names a git repository whose memories every run gets too (see
[factory.md](../reference/factory.md#memories)). A person keeps skills in the kit and memories
there, so the frequent commits of accepted memories stay out of the skills' history, and the two
repositories can be shared with different people.

Each runner fetches, checks out and checks it as it does the kit, in a mirror of its own even when it
names the kit's URL. The checkout holds only the memories folder, under
`$PRIORY_HOME/kit/<commit>-memories/`. A failed fetch keeps the last good commit, or starts runs without the
repository's memories, and the desk says so after the kit's banner, as
`the memories repository fails to fetch since ...`.

A memory in this repository hides the kit's of the same name, and a factory memory hides it in turn.
The kit's own `memories` folder still counts. With `[memories]`, the daily pull request of accepted
memories goes to this repository in place of the kit (see
[Accepted memories move into the kit](#accepted-memories-move-into-the-kit)).

## Skills per agent

An agent can name the skills its runs get, with `skills` in its frontmatter (see
[agents.md](../reference/agents.md#frontmatter-keys)): unset gives every skill of the factory and the
kit, a list only the skills it names, and `[]` none, with no plugin folder and no skill index.

Every skill costs every run something, whether the run uses it or not. Claude Code puts each skill's
name and description in the session's context. A Codex run's index shares 8192 bytes with its
instructions and prompt. And a skill is an instruction: a reviewer that sees a `release-notes` skill
may follow it.

The list filters the merged skills: a name stands for the factory's skill when the factory has one,
else the kit's. It holds exact names, with no pattern and no exclusion, so a new kit skill reaches no
agent that names its skills until a pull request adds its name.

The plugin folder and its hash cover only the skills the run gets. So agents whose lists give the
same skills share one folder and record one `kit_hash`, and a reordered list changes nothing. A
change in the skills a shared session's agent gets reads as a change to its prompt, so `onChange`
applies (see [sessions.md](sessions.md#when-the-agent-changes)). The daemon filters the same way when
it compacts an idle shared session, so that launch gets the same folder as the session's runs.

In a factory without `[kit]`, `priory check` refuses a name that is no skill of the factory. With
`[kit]`, it accepts the name, since the kit may hold it. At a run's start, a name that neither the
factory nor the runner's kit commit holds gives no skill, and the daemon's log names it once per run
start. The task is not blocked, since a failed kit fetch never blocks runs either.

### Checking against a kit

`priory check --kit KIT` loads the kit checked out in the folder `KIT`, a path from the current
folder, with the paths `[kit]` names, and checks the kit's files as a runner does a fetched commit.
A `KIT` that is not a folder fails the check with its path. With it:

- A name in `skills` that neither the factory nor the kit holds is an error, with the agent's file
  and line, before any run starts.
- A Codex agent's 8192-byte limit counts the kit's instructions, its memories and its skills the
  agent gets, merged with the factory's as a run gets them.
- Each factory skill or memory that hides the kit's prints a warning, as the daemon logs it:
  `warning: the factory's skill release-notes hides the kit's`.

`KIT` is any checkout of the kit repository, such as a clone at the `ref` runners fetch. `priory
check` does not fetch it, so it checks the commit you have. A factory without `[kit]` refuses the
flag. `priory flows --kit KIT` lists the kit's skills the same way (see
[serve.md](../reference/serve.md#flows)).

### Skills per step

A model step can narrow its agent's list for its own runs, with `skills` on the step (see
[workflows.md](../reference/workflows.md#step-keys)). One agent can then serve a plan step and an
implement step with different skills, in one session. Unset, the step's runs get the agent's list.
The step's list may name only skills its agent's list holds, when the agent has one, and follows
the agent's rules for a name nobody holds.

A process cannot reload its plugins. So a run carries its process into the next step of the same
agent only when both steps have the same `skills`, equal as sets, both unset counting as equal.
Otherwise the run ends `moved`, and the next step starts a new process that resumes the same session
with its own plugin folder, or its own skill index on Codex. A kept run wakes in its process only on
the same condition (see [sessions.md](sessions.md#a-wake)).

`priory check` refuses `skills` on a step with no `agent`, which includes a debate step, and on a
step whose agent has `session = "shared"` or runs in the cloud. A shared session's digest and its
idle compaction follow the agent's list, and a cloud environment's setup script writes the agent's
skills, so none of them can follow a step's list. A Codex agent's limit still counts the agent's
list, not each step's.

The list narrows only what Priory adds. A run still reads the person's own `~/.claude` or `~/.codex`
and the skills of the repository it works in, and every run gets the instructions and the memory
index. The list is not a permission: a run with a shell can read any plugin folder under Priory home.

## What a run records

Each run records `kit_hash`, a hash of the skills, instructions and memories it got, or none when it
got none of them. Both harnesses get all three, so the same files give both the same hash. With
`[kit]`, each run also records `kit_commit`, and with `[memories]`, `memories_commit`. `priory runs`
shows the three in its `kit`, `commit` and `memories` columns, and a model step's
`factory.step.ended` record carries them (see [trace-schema.md](../trace-schema.md)). A run carried
into the next step of the same agent keeps its process, so it records the values of the run it
continues.

Two runners whose factory checkouts differ give the same agent's runs different hashes: that is how
a person sees that a runner needs a pull. Two runners may also run different kit commits for up to
`every`, which the `commit` column shows.

A shared session's prompt digest covers the hash, so a change to any of these files reads as a
change to the agent's prompt (see [sessions.md](sessions.md#when-the-agent-changes)).

## Known limits

- Priory never removes an old plugin folder, memory snapshot, kit or memories repository checkout,
  or `.system.md` file. They are small. Since they are read-only, run
  `chmod -R u+w $PRIORY_HOME/kit` before you remove them yourself.
- Without `--kit`, `priory check` cannot see a kit's files, so it neither warns about a factory
  skill that hides a kit skill nor counts the kit's instructions or skills toward a Codex agent's
  8192-byte limit (see [Checking against a kit](#checking-against-a-kit)). A Codex run whose merged
  instructions pass tmux's limit fails to start.
- No test runs a real Claude Code or Codex: that a Claude run lists and uses `priory:<name>`, and
  that a Codex run reads a skill through its index, is checked by hand.
- Nothing keeps the runners' factory checkouts at one commit: a person pulls each one. The kit is
  fetched, but the factory itself is not.
- A runner never drops a candidate once the kit commit it fetched holds the candidate's result.
  [The kit takes over a name](#the-kit-takes-over-a-name) stops the candidate overriding the file,
  but the candidate stays in the state file.
- Memories travel on the log. On Postgres the log leaves the machine, so it needs the care the
  state file needs.

## Open questions

- **A config folder of Priory's own.** A run reads the person's `~/.claude`. A `CLAUDE_CONFIG_DIR`
  per runner would isolate runs fully, but every runner would need its own login and each clone's
  trust again. Revisit when a factory has more than one person.
