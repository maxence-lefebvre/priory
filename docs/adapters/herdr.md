# How the Herdr commands work

Herdr is a terminal workspace, and hc is its terminal hub. Priory ships two commands that use hc:
`deliver` brings an outside ask's answer back to the Claude session that asked, and `attach` opens
a task's runs in a kept terminal. Both live in `adapters/herdr/`, outside the Cargo workspace,
need Python 3 and `hc`, and depend on no Priory crate. `crates/priory/tests/herdr.rs` tests them
with a fake `hc`. [How to set up the Herdr commands](../installing-the-herdr-adapter.md) names them
in a factory.

Priory's views render in the web view. Herdr no longer draws them: the Herdr mods and layout were
removed, and [Remove an earlier install](../installing-the-herdr-adapter.md#remove-an-earlier-install)
says how to clean up what their installer left. Herdr also stays one of the two
[event log backends](../adr/0002-a-factory-chooses-herdr-bus-or-postgres-for-its-event-log.md),
herdr-bus, which this page does not cover.

## Delivering answers

`adapters/herdr/deliver` brings an outside ask's answer to the Claude session that asked, as
[asks.md](../daemon/asks.md) describes. A factory names it with
`[asks] deliver = "adapters/herdr/deliver"`, from a factory folder that holds the adapter. It needs
Python 3 and `hc`, and no other package.

It reads the ask's `session` as an hc terminal, optionally followed by a space and the Claude
session id. `priory ask` run in an hc terminal stores both. Then:

1. `hc get TERMINAL`: when the terminal is live and runs `claude`, and that `claude` runs the
   ask's Claude session, `hc send` types
   `A person answered ask <ID> (revision <N>): <answer>` into it, or
   `A person dismissed ask <ID> without an answer. Continue your task.` The script reads the
   session a `claude` runs from `~/.claude/sessions/<PID>.json`, where `<PID>` is the terminal's
   foreground process. An ask that names no Claude session skips this check.
2. Otherwise it finds the Claude session's transcript under `~/.claude/projects/` and reads the
   folder it ran in. It starts `claude --resume <session> <text>` there with
   `hc run --bg --keep --no-parent`, in a new tab named `ask-<ID>`, in the old terminal's
   `herdr.space` when hc still knows it.
3. With no Claude session id or no transcript, it exits 1, and the delivery is tried again, then
   fails on the desk.

A kept terminal whose `claude` exited runs a shell, so the script never types into it: the shell
would run the answer as a command. Nor does it type into a `claude` that runs another session,
such as a new conversation started in the same kept terminal. The check and the send are two
`hc` calls, so a `claude` that exits between them can still receive the text in its shell.

## Opening runs in Herdr

`adapters/herdr/attach` opens a task in a kept hc terminal when its first run starts, as
[sessions.md](../daemon/sessions.md#opening-a-run-when-it-starts) describes. The terminal follows
the task's runs until the task ends. The terminal waits in
the hc hub even while the Herdr app is closed, and shows in the Herdr space it is labelled with.
A factory names it with `[runs] attach = "adapters/herdr/attach"`, from a factory folder that holds
the adapter, and sets `attach = true` on each step to open. It needs Python 3 and `hc`, and no
other package.

The daemon runs it as `attach TASK RUN`. It reads the space from `PRIORY_HERDR_SPACE` in the
daemon's environment. Then:

1. `hc ls --label priory.task=TASK`: when a live terminal already carries the task's label, it
   exits 0 and opens nothing. So a later run of the task opens no second terminal.
2. Otherwise `priory attach TASK --read-only --follow --print` checks that the task exists, and
   prints the command that follows it. When it fails or prints no command, the script says so and
   exits 1. `hc run --bg` alone would hide that error.
3. `hc run --bg --keep --no-parent --no-notify` starts the printed command, labelled
   `herdr.space=<space>`, `herdr.tab=task-<TASK>` and `priory.task=<TASK>`. The command sets the
   daemon's `PRIORY_DB`, `PRIORY_HOME` and `TMUX_TMPDIR`, so it needs none of the daemon's
   environment. The script unsets `TMUX`, which would make tmux refuse a nested client.

It exits 1 with `attach: hc is not on PATH; install herdr-core or fix the daemon's PATH` when the
daemon's `PATH` has no `hc`, and with `attach: set PRIORY_HERDR_SPACE to the Herdr space that shows
runs` or `attach: PRIORY_EXE is unset; run this from a daemon that sets it` when a variable is unset.
The daemon records each as a `factory.run.attach_failed` record.

The terminal only shows the run: run `priory attach TASK` in a terminal to type. So it protects the run from no
budget, spend cap or urgent wake. Before it attaches, it sets its own size to 200x51, which keeps
the agent's 200x50 window under tmux's one-line status. A Herdr window that shows the terminal
resizes it, and with it the agent's window while no other client can type.

Between runs, the terminal shows what the task waits on, and it attaches to the next run when it
starts. When the task ends, the terminal's program prints the end state, exits and leaves no shell:
`--keep` gives a shell only to a terminal whose program is lost with the hc core. A terminal opened
before this change carries only `priory.run=RUN`, so the next run of its task opens one more. The script does not check that `PRIORY_HERDR_SPACE` names a space that
exists.
