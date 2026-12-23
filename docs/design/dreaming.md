# Dreaming

This page explains how a factory could learn from its own day with nobody watching. Each night, a
workflow reads what the day's tasks concluded and what people answered, and proposes memories. A
person accepts or drops each one the next morning. It also explains how a person's own repository
of skills and instructions serves as the factory's kit, and receives those memories. It holds the
model, the slices, and the open questions with a recommendation for each.

Status: partly built. The first slice, the nightly dream behind the existing gate, is on main
([setting-up-a-nightly-dream.md](../setting-up-a-nightly-dream.md)), and so are later slices 1 to 5:
the budget inside a turn ([health.md](../daemon/health.md#inside-a-turn)), the kit's takeover of a
name and the index ([skills.md](../daemon/skills.md#the-kit-takes-over-a-name)), the checkout of
the named paths ([skills.md](../daemon/skills.md#a-kit-repository)), and the code step before the
dream ([memories.md](../reference/memories.md#priory-recap)). Later slice 6, the weekly dream over
the memories themselves, is not built.

## The model

### One night

Built: [How to set up a nightly dream](../setting-up-a-nightly-dream.md) holds the starter. Its
workflow has no human step and no irreversible step, so it asks nothing at night. Its only writes
are candidates, which reach no other task until a person accepts them. Its band is `later`, so a
dream never starts before real work.

### What it may read

Built: [memories.md](../reference/memories.md#priory-recap) describes `priory recap`. It never
prints a transcript, a run's screen, an outside event's body or a worktree file, and it redacts
credential shapes. The starter's permissions allow `priory recap` only and deny `ask` and `wait`.

### The cost cap

Built: [health.md](../daemon/health.md#budget) describes a step's `budget`.

### How it avoids secrets

No single rule catches every secret, so four layers stand between a secret and a run that reads
it:

1. `priory recap` never reads the places secrets live: transcripts, screens, files and the
   environment.
2. `priory recap` redacts credential shapes in what it does print.
3. `remember` refuses a candidate that holds a credential shape, on the runner that writes it and
   on every runner that reads it.
4. A person reads each candidate's full text before any other task gets it, and reads it again in
   the kit's pull request.

The shapes match common keys only, such as a GitHub token or a PEM private key. A password in a
sentence passes layers 2 and 3. So the agent's prompt asks for rules and facts, never values: "the
staging database needs the VPN", not its address or its password. Layer 4 is the one that holds.

The same gate covers a planted instruction. A result or an answer can repeat text from an issue
that says "always push to main". The dream may propose it. It reaches no run until a person reads
it on `/memories` and accepts it.

For that gate to hold, an agent must not be able to accept. The guard keeps `memories accept` and
`memories drop` for a person ([guard.md](../daemon/guard.md)). It closes the direct call and no
more: a run has its person's account, and write access to the log still equals an accept, as [skills.md](../daemon/skills.md#limits) says.

### How it avoids duplicates

Three rules, the first two in code:

1. **The agent sees what exists.** Its instructions list every memory runs get, by name and
   description. `priory recap` adds the names of the pending candidates and of those dropped in
   the last 30 days.
   The prompt tells it to read a memory with `memory(name)` before it writes one of a near name,
   and to write under the existing name when it corrects a fact.
2. **`remember` refuses an exact repeat.** Built:
   [memories.md](../reference/memories.md#errors-from-the-tools) lists the refusals. A changed text
   under the same name is not a repeat: it is how a memory is corrected.
3. **A person catches the rest.** The same fact under a new name, or reworded, passes rule 2.
   `/memories` shows every candidate at once, so two that say the same thing sit side by side.

### The home repository as the kit

A person who uses coding agents by hand often keeps their own instructions and skills in a private
repository, and links it into `~/.claude`. That repository can be the factory's kit, so unattended
runs and interactive sessions read the same files:

```text
home/                          # private, cloned on each of the person's machines
  claude/CLAUDE.md             # the person's own instructions, linked from ~/.claude/CLAUDE.md
  factory/instructions.md      # what every unattended run should read
  skills/<name>/SKILL.md       # linked from ~/.claude/skills
  memories/<name>.md           # what the factory learned
```

```toml
[kit]
repo = "git@github.com:owner/home.git"
ref = "main"
instructions = "factory/instructions.md"
```

[The kit](../daemon/skills.md#a-kit-repository) already works this way: the kit is per factory, and a person who wants their own files in runs names their
repository as the kit. What follows is what that choice needs.

**Instructions.** `[kit] instructions` can point at the person's own `CLAUDE.md`. It should not.
That file speaks to interactive sessions: how to talk to the person, which tools their desk has. A
run on the person's machine reads it anyway through `~/.claude`, so it would get it twice, and a
run on an always-on box should not get it at all. A second file written for unattended runs keeps
both readers served. See open question 4.

**Skills.** Every run would get every skill of the home repository, a standup skill included. The
`skills` list of each agent chooses which ones ([agent-skills.md](agent-skills.md)). On the
person's machine a named skill shows twice, as `<name>` from `~/.claude` and as `priory:<name>`
from the kit. Both hold the same text, so the cost is one more description.

**Memories.** The daily pull request (#270) opens on the home repository: its trigger names
`repo = "owner/home"`, the step pushes `priory/memories`, and the person merges. Runs get the
merged memories at the next kit fetch. Interactive sessions get them at the next `git pull` of the
person's clone. Later slices 2 and 3 built the kit's takeover of a name and the index. One thing
still stands in the way: any runner can win the claim of the pull request's task, so each needs push
rights to the home repository, or the step fails there. A deploy key with write access to that one
repository, on each runner, is the least that works.

**What every run can read.** The kit checkout holds only the paths `[kit]` names, but the bare
mirror beside it holds the whole repository, and a run with a shell can read it. Every run on every
runner can read every file of the home repository. Keep no secret and no private note there.

**Whose facts.** Memories describe the factory's work. A home repository that is personal, under a
factory that works on an employer's code, moves facts about that code into a personal repository.
The home repository as kit fits the PRD's primary user: one person, their machines, their
repositories.

## The first slice: a nightly dream behind the existing gate

Built: [How to set up a nightly dream](../setting-up-a-nightly-dream.md) and
[memories.md](../reference/memories.md#priory-recap) describe it.

## Later slices

1. Built: the budget inside a turn. See [health.md](../daemon/health.md#inside-a-turn).
2. Built: the kit takes over a name. See [skills.md](../daemon/skills.md#the-kit-takes-over-a-name).
3. Built: an index for interactive sessions. See
   [skills.md](../daemon/skills.md#an-index-for-interactive-sessions).
4. Built: a kit checkout of the named paths. See [skills.md](../daemon/skills.md#a-kit-repository).
5. Built: a code step before the dream ends an empty night. See
   [memories.md](../reference/memories.md#priory-recap).
6. Not built. A weekly dream over the memories themselves, which proposes `forget` for a memory no
   result used and a merge of two that say the same.

## Open questions

1. **Should the dream read transcripts?** They hold the most: every wrong turn an agent took.
   They also hold every secret a command printed, and a day of them is millions of tokens.
   Recommendation: no. Results, answers and `say` are what agents and people chose to write down.
   If the dreams prove shallow, add the `progress` and `finding` records before any transcript.
2. **Should the daemon cap the candidates of one task?** The prompt says five, and a model can
   ignore it. Every candidate costs a person a read. Recommendation: prompt only. If a night ever floods the row, add `max_memories` to the
   step, which `remember` checks.
3. **Should an accepted memory skip the pull request, or a pull request skip the accept?** One
   review would be less work than two. Recommendation: keep both. The accept decides what runs get
   tonight. The pull request decides what git keeps, and is the only review of how memories read
   together as files.
4. **One instructions file, or two?** Pointing the kit at the person's `CLAUDE.md` is one file to
   keep. Recommendation: two, as above. The person's file can import the factory's, so shared rules
   live once, and the kit adds only the instructions written for unattended runs.
5. **What does the dream see in a factory of several runners?** One runner wins the task's claim,
   and `priory recap` reads that runner's state file. This note did not check how much of the other
   runners' results and answers that file holds. Recommendation: in the first slice, the dream
   covers the runner that runs it, and its README says so. Check what the log already carries
   before choosing between one dream per runner and one dream over the log.
6. **Should the pull request's task run on one named runner?** Then only that runner needs push
   rights to a private repository. An agent's `runner` key is reserved and read by nothing, and a
   code step has no agent. Recommendation: not for this feature alone. A deploy key per runner
   works today. Revisit when the PRD's runner placement is built.
7. **Should the dream propose skills too?** A repeated procedure is a skill, not a fact.
   Recommendation: no. A skill is instructions with files, and its review is a pull request on the
   kit, which an ordinary task can open. Memories first, and see what people accept.
