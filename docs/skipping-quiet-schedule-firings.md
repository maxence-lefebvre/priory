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

## 1. Write the check as a script

Put an executable file in the factory folder, such as `scripts/main-broke`. The intake runs it at
each firing and reads its exit code:

- Exit 1 when there is nothing to do. The first line it prints is the reason.
- Exit 0 to let the firing through. Print `{"context": "..."}` to hand the task what it found.
- Exit 2 when the check itself cannot run. The firing then goes through as a task, so a broken
  check is never silent.

Exit 1 means a drop, so a command that fails must not exit 1. This script maps a failed `gh` to
exit 2:

```sh
#!/bin/sh
# Lets the firing through only when the latest CI run on main failed.
cat >/dev/null
conclusion=$(gh run list --repo owner/name --branch main --limit 1 \
  --json conclusion --jq '.[0].conclusion') || exit 2
if [ "$conclusion" != "failure" ]; then
  echo "main is ${conclusion:-running}"
  exit 1
fi
printf '%s\n' '{"context": "The latest CI run on main failed."}'
```

Keep every effect in the workflow: the post, the fix task's request and any file the poll writes.
The intake can run the script twice for one firing and keeps the first answer.

Make it executable:

```sh
chmod +x scripts/main-broke
```

## 2. Give the script its credentials

The script runs in the intake, not the daemon, so the factory's `[secrets]` never reach it. It
gets only `PATH`, `LANG`, `HOME` and the variables its `env` names:

- `gh` reads its sign-in from `HOME`, so a signed-in `gh` works as it is.
- For a token, export it to the intake's process, such as in its service file, and name it in
  `env`.

## 3. Name it in the trigger

Add a `[pre]` table to the schedule's trigger file:

```toml
[pre]
argv = ["scripts/main-broke"]
timeout = "30s"
env = ["CI_READ_TOKEN"]
```

Leave `on_error` at `pass`, its default, so a check that fails still creates a task. Then remove
the check from the workflow, or let the workflow read the `context` the script printed.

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

## 5. Restart the intake

Restart `priory intake`. It reads the trigger file at start.

## 6. Watch the schedule

```sh
priory schedules
```

After the next firing, its `last` column shows that firing's slot, and `last_outcome` shows
`dropped` for a firing that found nothing, or how the daemon routed one that went through, such
as `created`. `priory schedules --json` adds the reason, the task and how the check failed (see
[schedule.md](intake/schedule.md#next-firing)). `priory report intake` counts the firings the
script dropped.
