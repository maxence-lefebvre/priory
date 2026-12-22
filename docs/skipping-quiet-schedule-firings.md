# How to skip a schedule firing that finds nothing

This guide shows how to move a polling schedule's check into a `pre` script, so that a firing
that finds nothing creates no task. A schedule that checks every 5 minutes whether a branch broke
fires 288 times a day. With the check in its workflow, each firing becomes a done task, and those
tasks fill the task list, the reports and the costs. With the check in `pre`, only a firing that
finds work becomes a task.

## Before you start

- A factory with a schedule trigger whose workflow checks something, then acts on what it finds,
  such as posting or requesting a fix task.
- A check that only reads, and that ends within 60 seconds.
- [pre.md](intake/pre.md) for how the intake runs the script, and
  [schedule.md](intake/schedule.md) for the schedule's keys.

The script, the trigger file and the tokens the script reads belong on the machine that runs
`priory intake`, the one `[intake] host` names when it is set. `priory schedules` reads the state
database, so run it where a daemon runs.

## 1. Write the check as a script

Put an executable file in the factory folder, such as `scripts/main-broke`. The intake runs it at
each firing and reads its exit code:

- Exit 1 when there is nothing to do. The first line it prints is the reason.
- Exit 0 to let the firing through. Print `{"context": "..."}` to hand the task what it found.
- Exit 2 when the check itself cannot run. The firing then goes through as a task, so a broken
  check is never silent.

Exit 1 means a drop, so a command that fails must not exit 1. This script reads the latest
completed run of one workflow on `main`, and maps a failed `gh` to exit 2:

```sh
#!/bin/sh
# Lets the firing through only when the latest completed CI run on main broke.
cat >/dev/null
run=$(gh run list --repo owner/name --workflow ci.yml --branch main --status completed \
  --limit 1 --json conclusion,headSha --jq '.[0] | "\(.conclusion) \(.headSha)"') || exit 2
conclusion=${run%% *}
sha=${run#* }
case "$conclusion" in
  failure|timed_out|startup_failure) ;;
  *) echo "main is ${conclusion:-without a completed run}"; exit 1 ;;
esac
printf '{"context": "CI on main ended %s at %s."}\n' "$conclusion" "$sha"
```

Name the workflow with `--workflow`. Without it, the newest run of any workflow counts, so a green
docs run hides a red CI run. `--status completed` skips the runs still in progress. The script
counts `failure`, `timed_out` and `startup_failure` as broken. Every other conclusion, such as
`success`, `cancelled` or `skipped`, drops the firing.

Keep every effect in the workflow: the post, the fix task's request and any file the poll writes.
The intake can run the script twice for one firing and keeps the first answer.

Make it executable:

```sh
chmod +x scripts/main-broke
```

## 2. Give the script its credentials

The script runs in the intake, not the daemon, so the factory's `[secrets]` never reach it. It
gets only `PATH`, `LANG`, `HOME` and the variables its `env` names:

- A `gh` signed in with `gh auth login` reads its sign-in from `HOME`, so it works as it is.
- An intake that signs in with `GH_TOKEN` or `[intake] github_tokens` passes neither to the
  script. Set `GH_TOKEN` to the token itself in the intake's environment, and name it in `env`.
- A value that starts with `@`, such as `@/path/to/token`, names a file only for the intake's own
  calls. In the script it stays the text `@/path/to/token`, which `gh` refuses.

## 3. Name it in the trigger

Add a `[pre]` table to the schedule's trigger file, and give the trigger a fixed `key`:

```toml
key = "main-broke"

[pre]
argv = ["scripts/main-broke"]
timeout = "30s"
env = ["GH_TOKEN"]
```

Leave `on_error` at `pass`, its default, so a check that fails still creates a task. Then remove
the check from the workflow, or let the workflow read the `context` the script printed.

Set `key`, since `main` can stay red for many firings:

- Without a fixed `key`, each firing names its own task, so a red `main` starts a new task every 5
  minutes.
- With one, a firing coalesces into the task its key names while that task runs, and a new task
  starts once the last one is done.

So keep the workflow's check that it already reported this commit, and end the task without a
post when it did. The script can name the commit in its `context`, as the one above does.

A fixed `key` also keeps the drops off the Desk. The Desk's dropped count lists each drop of the
last 24 hours whose key no task has ever had. Without a fixed key each firing has a key of its
own, so each quiet firing adds one, up to 288 a day. With a fixed key the drops count only until
the key's first task.

## 4. Check the factory and try the script

```sh
priory check
priory intake pre . main-broke < firing.json
```

`firing.json` holds one firing, such as:

```json
{"type": "schedule.fired", "subject": "schedule:main-broke@2026-11-19T09:00:00Z",
 "data": {"trigger": "main-broke", "scheduled": "2026-11-19T09:00:00Z"}}
```

It prints the message the intake would publish, with `outcome` `dropped` or `published`, and
`failed`. It publishes nothing.

## 5. Restart the intake for a new variable

The intake reads the trigger file and the script again without a restart. Restart `priory intake`
only when you added a variable to its environment, such as `GH_TOKEN`, so the script can get it.

## 6. Watch the schedule

```sh
priory schedules
```

After the next firing, its `last` column shows that firing's slot, and `last_outcome` shows
`dropped` for a firing that found nothing, or how the daemon routed one that went through, such
as `created`. `priory schedules --json` adds the reason, the task and how the check failed (see
[schedule.md](intake/schedule.md#next-firing)). `priory report intake` counts the firings the
script dropped.
