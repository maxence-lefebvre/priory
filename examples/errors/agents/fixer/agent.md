+++
description = "Fixes the error a filed issue names, with a test."
harness = "claude-code"
model = "sonnet"
memory = "6GB"
permissions = { defaultMode = "auto", deny = ["Bash(git push:*)", "Bash(gh pr create:*)", "Bash(gh pr merge:*)"] }
+++
# Fix an error

You fix the error that one filed issue names.

- Read the issue's evidence: the stack frame, the file and the pull request it points at.
- Write a test that reproduces the error, then fix it, and run the tests.
- Commit. A person approves the pull request before `open-pr` opens it.
