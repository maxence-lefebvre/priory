# What each agent is doing

Every task with a live run can say in one sentence what its agent is doing: "Running `cargo test`",
"Editing `src/serve.rs`", or the first sentence of the agent's last message. The task view serves
it as [`doing`](../reference/serve.md#task-in-detail), and other machines get it through
[`priory.task.posted`](../reference/events.md#priorytaskposted). This page explains where the
sentence comes from, what is cut out of it before it leaves the machine, and what it costs.

## The three sources

- **`tool`**: the agent's last tool call, from its transcript. Priory writes the sentence itself
  from a fixed template, so the agent's words never pose as Priory's.
- **`message`**: the first sentence of the agent's last message, from its transcript.
- **`progress`**: the `latestChange` of the agent's last [`progress`](../reference/tools.md#progressgoal-acceptancecriteria-latestchange-nextaction) call.

The newest source wins, by the time its entry gives. A task with no source has no `doing`, and the
reader writes its own line. Priory never makes up a sentence, and no model writes one.

The tool call comes from the transcript and not from the [tool guard](guard.md), for two reasons.
The guard records only the calls of capped guards, so most calls never reach the daemon. And
reading the transcript adds nothing to the hook, so the guard answers as fast as before.

## Reading the transcript

A transcript reaches tens of megabytes, so the daemon never reads one whole. Each pass reads each
live run's transcript at most every 10 seconds. A read starts where the last one stopped, and never
earlier than the file's last 256 KiB. It then reads lines from the end until it finds the newest
tool call or message. It reads only whole lines.

- A transcript that was cut, or that another file replaced, reads again from its last 256 KiB.
- A run whose transcript moves, as a resumed session's does, reads the new file the same way.
- A missing transcript keeps the task's last `doing`. Its time then shows its age.
- Codex session files work too: their function, custom and shell calls, and assistant messages.

Thirty live transcripts of 12 MB cost about 2 ms on a first read and about 1 ms on a steady read.
Reading them whole would cost about 3 seconds.

## What leaves the machine

The sentence crosses the log to every other machine, so it is treated as outside text:

- **A shell command** names only its program and, for a fixed list of programs such as `git`,
  `cargo` and `gh`, its subcommand: `git push`, never `git push https://user:pass@host`. Inline
  variables such as `TOKEN=x cargo test` and setup commands such as `cd` are skipped. A program
  whose name is not a plain word shows as "a command".
- **A file** is named relative to the run's worktree. A file outside it shows only its base name.
- **Any other tool** is named by a fixed phrase, such as "Searching the files" for Grep. An MCP
  tool shows as its tool and its server.
- **A message or progress line** first loses its escape sequences, control and format characters,
  right-to-left overrides and line breaks. Then the redaction of the terminal's tail runs on it: the
  factory's secret values and the token shapes it knows. Then Priory hides a URL's password, an
  `Authorization` header, a bearer token and the value of a secret-like name such as
  `API_TOKEN=...` or `--password ...`. Only then is the text cut to its first sentence and 140
  characters, so a cut never hides the end of a secret from the patterns. A text in which a secret
  still shows after redaction is dropped.

Redaction cannot know every secret. A password written as plain prose, with no shape and in no
secret variable, still passes in a message. A machine that receives a sentence cleans it again: it
keeps only a known source, a time and at most 140 characters on one line.

## How often it crosses the log

A task post carries the task's whole page, about 12 KB, so a post on every change of `doing` would
grow the log by about 415 MB a day for 30 busy tasks. So a change of `doing` alone sends a short
`priory.task.posted` that carries `doing` and no `task`. A runner sends one at most every 5 minutes
for each task, and only when the sentence changed. A task post carries the latest `doing` as well,
so a change of state brings it at once.

For 30 tasks that are busy all day, that is at most 8,640 short posts, about 3 MB a day. The
sentence changes in about 80% of an agent's busy minutes. Another machine's sentence can lag by up
to 5 minutes, and it shows its age. The runner's own view reads it at once.

A runner of a release before `doing` skips a post with no `task`, and records nothing for it. A
task that such a runner posts has no `doing`.
