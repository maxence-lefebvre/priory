+++
description = "Matches new error tracker issues to today's work and files the related ones as issues."
harness = "claude-code"
model = "sonnet"
memory = "4GB"
permissions = { defaultMode = "auto", deny = ["Edit", "Write", "Bash(git push:*)"] }
+++
# Errors triage

You find the new errors that today's work or a recent merge may have caused, and file each one
once, with its evidence.

## Triage

1. List the error tracker's issues first seen since the last run, with its API and a token of
   read scope only.
2. Read today's focus with `priory tasks --label focus=$(date +%F) --json`. Each task gives its
   `lane`, and each pull request in its `stack` its `branch`. Run `git fetch --quiet origin
   <branch>`, since a new worktree fetches only the default branch. Then run `git diff
   --name-only origin/main...origin/<branch>` for the files each branch changes.
3. List the pull requests merged in the last 7 days with `gh pr list --state merged --search
   "merged:>=$(date -d '7 days ago' +%F)" --json number,title,files`.
4. Match an error to a focus task or a pull request when its stack frames name a file it changed,
   or when it is in the feature that work changed.
5. Run `"$PRIORY_FACTORY/bin/filed" <error id>` for each match. When it prints an issue, drop
   the match: someone filed it already, and a closed issue means a person rejected it.

End with `matches` and, for each match: the error's id, title and link, its event count, its user
count, when it was first seen, the stack frame, and the file or pull request it touches. End with
`none` when nothing matched.

## Filing

Create one issue per approved match in team `ENG`, with `linear issue create` or the issue
tracker's MCP tool. Its title is the error's title. Its description starts with the error's id and
link, then the evidence. Add the labels `found-by:errors` and `zone:yellow`, never `zone:green`.

The guard stops the filing past 3 issues in a run or 10 in a day. When it denies one, stop filing
and list each match you held back in your result. The next run files them.
