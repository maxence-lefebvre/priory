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

The newest source wins, by the time its entry gives, and a time later than the read is the read's.
The same sentence said again keeps its new time only once it is a minute later: each write makes
every open page read the desk again, so 10 busy runs move the desk's revision 100 times in 10
minutes, not 600. A task with no source has no `doing`, and the reader writes its own line. Priory never makes up a sentence, and no model writes one.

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
- A transcript that is not a regular file, such as a FIFO, or that links out of its folder, is
  refused without a wait, by this reader and by the one that counts tokens.
- Codex session files work too: their function, custom and shell calls, and assistant messages.

Thirty live transcripts of 12 MB cost about 2 ms on a first read and about 1 ms on a steady read.
Reading them whole would cost about 2 seconds.

## What leaves the machine

The sentence crosses the log to every other machine, so it is treated as outside text. Priory does
not hunt for secrets in it and show the rest: it shows only what it knows to be safe.

- **A shell command** names a program only when the program is in a fixed list in the code, such
  as `cargo`, `git`, `gh`, `pnpm`, `node`, `python`, `make`, `rg` and `ls`. It names a subcommand
  only from that program's own list: `git push`, never `git push https://user:pass@host`, and
  `make`, never `make` with its target. Any other command reads "Running a command", so an inline
  variable, a wrapper such as `env` or `time`, or an array such as `KEYS=(...)` never shows. Setup
  commands such as `cd` are skipped. A Codex command list is read as its words, never joined into
  a script and split again.
- **A file** is named relative to the run's worktree, or by its base name when it lies outside it.
  It shows only when the file is there or the call creates it, and when the name holds letters,
  digits, `.`, `_`, `-` and `/`, at most 60 of them, with no part that starts as a token does,
  such as `ghp_`. Any other name reads "a file", so a name cannot carry words that look like
  Priory's.
- **Any other tool** is named by a fixed phrase, such as "Searching the files" for Grep, or by its
  own name when it is a Claude Code or Codex tool in a fixed list, else "Using a tool". An MCP
  tool shows as its tool and its server only when the server is Priory's or one the factory names
  for an agent or in its settings, else "Calling a tool".
- **A call** whose file or tool name holds one of the factory's secret values or a token's shape
  does not show, and the act before it does.
- **A message or progress line** is dropped whole when its text holds one of the factory's secret
  values or a token's shape. The check reads the raw text, the text with its escape sequences and
  control characters gone, and the text with its spaces and line breaks gone, so neither a code
  nor a line break can split a value. Then the first sentence, on one line with no escape, control
  or format character, is dropped when it names a credential:
  - `password`, `passphrase`, `passcode`, `secret`, `token`, `jwt`, `authorization`, `bearer`,
    `credential`, `cookie` and `apikey` anywhere in a word, so `dbPassword` and `accessToken`
    count;
  - the word for password in French, German, Spanish, Italian and Portuguese;
  - `pin`, `otp`, `creds` and `pw` as a whole word or part of a name;
  - "pass word", "one-time code", "seed phrase" and "recovery phrase";
  - `key` after `api`, `private`, `access`, `signing`, `ssh` or `secret`;
  - `pass`, `key` and `auth` inside a name or with a value, such as `DB_PASS=`.

  It is dropped too when a word mixes Latin letters with Cyrillic or Greek ones, as a word that
  looks like `password` but is not would. Each other word shows only when it is plain: letters
  with ordinary punctuation around them, at most 24 of them; a number of at most 6 digits, such as
  `#1202` or `80%`; or a relative path that exists in the worktree. A word that starts as a token
  does is never plain. Any other word reads "…". The sentence is then cut at a word to 140
  characters.

When the newest message or progress line may not show, the card falls back to the act before it in
the transcript, such as the tool call that came first.

**What can still show**: a secret that is a plain word, such as a password made of letters only,
in a sentence that does not name it as one. "The answer is hunter." shows whole.

A machine that receives a sentence keeps it only when it would write it itself, since the sender
may run another release, or an altered one. A `tool` sentence must be one of the templates above,
with a program from the list, a safe name with no token's shape, and an MCP server this machine's
factory knows. A `message` or `progress` sentence must pass the word rules again. The receiver
cannot see the worktree, so it checks a file name by its shape alone: a sender of an altered
release can show a made-up file name such as `Your-turn/approve`. A time later than the
post's own is cut to the post's time.

## How often it crosses the log

A task post carries the task's whole page, about 12 KB, so a post on every change of `doing` would
grow the log by about 415 MB a day for 30 busy tasks. So a change of `doing` alone sends a short
`priory.task.posted` that carries `doing` and no `task`. A runner sends one at most every 5 minutes
for each task, and only when the sentence or its time changed, so the same sentence said an hour
later shows its new time. A task post carries the latest `doing` as well, so a change of state
brings it at once. A new task's post carries its own `doing`, or none: another machine never shows
the sentence of the task before it. A short post goes only on the task post of its own version.

For 30 tasks that are busy all day, that is at most 8,640 short posts, about 3 MB a day. The
sentence changes in about 80% of an agent's busy minutes. Another machine's sentence can lag by up
to 5 minutes, and it shows its age. The runner's own view reads it at once.

A runner of a release before `doing` skips a post with no `task`, and records nothing for it. A
task that such a runner posts has no `doing`.
