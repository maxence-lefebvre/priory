---
description: Claim the task key of the issue this session works on, so Priory starts no task of it until the session ends.
argument-hint: "[KEY] [DURATION | release]"
disable-model-invocation: true
---

The person wants Priory to leave the issue this session works on to them. The arguments are
$ARGUMENTS: an optional task key, then an optional time such as `2h`, or `release`.

1. Find the key. Use the key in the arguments when there is one. Otherwise take the issue from
   this conversation or the current branch's name, and write it as Priory names keys:
   `linear:ENG-7` for a Linear issue, `github:owner/name#42` for a GitHub issue or pull request.
   When you cannot tell which issue it is, ask the person and stop.
2. Call the `claim` tool of the priory MCP server with that key, `for` set to the time when the
   arguments give one, and `release` true when they say `release`.
3. Tell the person what the reply says: until when the key is held, or that it was released. When
   the reply names a task that already started, say it keeps running, and that cancelling it is
   their call.

The claim lapses at its time, 4 hours by default, and the plugin releases it when this session
ends. Run this command again to renew it.
