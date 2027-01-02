# The tool guard

The approval rule covers steps: an irreversible step runs only after a person approved it, unless it
is `autonomous` (see [workflows.md](../reference/workflows.md#irreversible-steps-and-their-gates)).
An agent inside a model step can still do something irreversible itself, such as `gh pr merge`,
`git push origin main` or a Slack post. Claude's permission deny rules do not stop it reliably: a
rule on `gh pr merge` misses `gh -R owner/repo pr merge` and `bash -c 'gh pr merge 12'`. The tool
guard closes that gap with a `PreToolUse` hook, which Claude runs before every matching call, in
every permission mode, before any allow rule. A repository's own `.claude/settings.json`, which a
trusted folder loads, runs beside the guard, so name only repositories whose settings you trust.

## What the guard denies

A call is guarded when a guard matches it. A guarded call runs only when one of these holds:

- the task's current step is an irreversible model step that lists the guard in its own
  `guard.allow`, and either a person approved the step in the task's current generation and the
  task's branch is still at the commit the approval was given for, or the step is `autonomous`. A
  [written answer](waits.md#asks-and-answers) voids the approval;
- the task's workflow lists the guard in `guard.allow`.

So the guard reuses the step's approval. A workflow that needs an agent to merge gives it an
irreversible `merge` model step with `guard = { allow = ["gh-pr-merge"] }` that a human step
`approves`. The daemon refuses to start that step without the approval, and the guard lets the
merge through inside it and nowhere else. A step grants only the guards it names. A run with no
task step, such as the stall handler, is denied every guarded call.

Some guards are never granted, and `priory check` refuses them where it would:

- `gh-pr-merge` and `gh-pr-approve` need a person's approval: no `autonomous` step and no workflow
  may allow them. So no call the guard reads merges or approves a pull request without a human step.
- `priory-person` covers Priory's verbs that only a person runs, such as `priory answer`, which
  would let an agent approve its own step. Those verbs also refuse to run in a shell that has
  `PRIORY_SESSION`, which every run's pane sets.
- `priory-outside` covers `priory consult`, which a run makes with its `consult` tool instead, so a
  run cannot get around its `[consult.allow]` list or `per_task` by unsetting `PRIORY_SESSION`. A
  person's own session runs it, behind its [outside hook](tools.md#the-outside-hook).
- `connector-sign-in` and `unreadable`, below.

`priory` itself also tells a run's shell from a person's before `consult`, `add`, `request` and a
write on another runner's report or ask. It looks at its own `PRIORY_SESSION`, at every process
above it, and at the [agents slice](room.md#agents-slice). In a debug build only, `PRIORY_TEST_ABOVE`
names a process whose parents and cgroup it ignores. The test harness names the test process, so
the suite passes when an agent runs it from its pane. A release build ignores the variable, so a
run cannot use it with an installed `priory`. A run that builds its own debug `priory` could as
well build one without the check, so the variable gives it nothing new. The daemon's check of a
line's sender, in [tools.md](tools.md#who-calls-a-persons-tool), never reads it.

A call that runs several guarded commands, such as `gh pr merge 12 && git push --force`, needs a yes
for each one. A call that also moves the branch's commit, such as `git commit -am fix && gh pr
merge 12`, cannot rely on an approval bound to the commit before it: the guard denies it and tells
the agent to run the guarded command in a call of its own. Otherwise the hook denies the call, and
tells the agent to call the `ask` tool if a person must do
or approve it. The daemon appends a [`factory.tool.denied`](../trace-schema.md#factorytooldenied)
record with its task, step, guard and command.

## Write caps

An irreversible model step's `max_per_run` and `max_per_day` keys cap the guarded calls of the guards
that its own `guard.allow` names (see [workflows.md](../reference/workflows.md#step-keys)). The guard
records each such call as `factory.tool.allowed` on the trace, and counts those records before it
lets the next one through:

- `max_per_run`: the task's calls at this step, across every run and generation of the step;
- `max_per_day`: the calls at this step, since local midnight on the daemon's machine, of every
  task of the workflow that the same trigger requested.

The call past either cap is denied, and the agent reads which cap it reached and that it should
list what it held back in its result. A denied call does not count. The caps also count a call
that the workflow's `guard.allow` lets through, when the step's own `guard.allow` names the same
guard. The step's caps never count a call of a guard that only the workflow names.

[`[guard.caps]`](../reference/factory.md#guard) in `factory.toml` caps one guard for a whole
task, such as three `gh-pr-comment` calls. The guard counts and records every call of a capped
guard that it lets through, whichever `guard.allow` grants it: a step's, or the workflow's at any
step, reversible ones too.

- `max_per_task`: the task's calls of the guard, across all its steps, runs and generations;
- `max_per_day`: the calls of the guard since local midnight, of every task that the same trigger
  requested, in any workflow and step.

A step's cap and a guard's cap both apply, so the lower one denies first, and the denial names the
cap it reached: the step's, or the guard's in `[guard.caps]`. A step's cap counts only the guards
its own `guard.allow` names.

Each runner keeps its own state database, so `max_per_day`, the step's and the guard's, counts the
calls on one runner. A trigger whose tasks run on two runners can make up to twice the cap in a
day.

In a [staged task](#staged-tasks), both kinds of cap also count the calls the task itself staged,
so the trial is denied the call a real run would be denied, and its preview lists only the calls
under the cap. A staged call never counts toward another task's cap.

`examples/errors/` caps its filing step at 3 issue tracker writes per run and 10 per day.

## Built-in guards

| Guard | Matches |
| ----- | ------- |
| `gh-pr-merge` | `gh pr merge`; a `gh api` write to `repos/<owner>/<repo>/pulls/<n>/merge` or `repos/<owner>/<repo>/merges`, the same under `repositories/<id>/`, or to `graphql` with `mergePullRequest`, `enablePullRequestAutoMerge`, `enqueuePullRequest`, `mergeBranch`, or a body it cannot [read](#request-bodies) or whose mutation it does not know; and MCP tools named `merge_pull_request`, `enable_pr_auto_merge`, `MergePullRequest` or `EnablePullRequestAutoMerge` |
| `gh-pr-approve` | `gh pr review` with `--approve`, or `-a` alone or in a cluster such as `-ab`; a `gh api` write to a pull request's `reviews` with `event=APPROVE`, or a body whose `event` is `APPROVE` or that it cannot [read](#request-bodies); a `gh api` write to `graphql` with a `PullRequestReview` mutation and `APPROVE`, or a body with `submitPullRequestReview`; and MCP tools named `pull_request_review_write`, `create_pull_request_review`, `create_and_submit_pull_request_review`, `submit_pending_pull_request_review` or `SubmitPullRequestReview`, whatever review they write, since the guard cannot read their arguments |
| `gh-pr-comment` | `gh pr comment` |
| `gh-issue-comment` | `gh issue comment` |
| `gh-api-write` | `gh api` with a method other than GET, or with a field or `--input`, which make it a POST, other than the merges and approvals above, such as a pending review read from a file with no `event` |
| `git-push-default` | `git push` whose destination is `main`, `master` or `origin/HEAD`'s branch; a push with no refspec whose `@{push}` or current branch is one of those; `--all`, `--branches` and wildcard refspecs; a push with a `-c` or `--config-env` setting of `push.*`, `branch.*`, `remote.pushDefault` or `remote.<name>.push`; a `gh api` write to `git/refs/heads/<that branch>`; and MCP tools named `push_files`, `create_or_update_file` or `delete_file` |
| `git-push-force` | `git push` with `--force`, `--force-with-lease`, `-f`, `--mirror`, `--delete`, `-d`, `--prune`, a `+refspec` or a `:branch` deletion; a push while `remote.<name>.mirror` is set, on the command line or in git's config; and a `gh api` `DELETE` of `git/refs/heads/<branch>` or a write to it with `force=true` |
| `slack-write` | `curl` or `wget` to `hooks.slack.com` or `slack.com/api/chat.*`, and `slack chat send` |
| `linear-write` | `curl` or `wget` to `api.linear.app` with a body that holds `mutation` or comes from a file, and `linear issue create`, `update`, `delete` or `comment` |
| `mcp-write` | MCP tools named `add_issue_comment`, `send_message`, `slack_send_message`, `schedule_message`, `slack_schedule_message`, `save_comment`, `create_comment`, `save_issue`, `create_issue` or `update_issue`, and PascalCase MCP tools whose first word is `Create`, `Update`, `Bulk`, `Delete`, `Restore`, `Merge`, `Retire`, `Upsert`, `Share`, `Run`, `Post`, `Edit`, `Resolve`, `Submit` or `Enable`, such as `PostComment` or `BulkUpdateIssue`, on any server but `priory`. A tool a connector adds later with one of these verbs is guarded too; one with another verb, and reads such as `GetIssue` or `SearchEntities`, are not |
| `connector-sign-in` | MCP tools named `authenticate` or `complete_authentication`, on any server but `priory`. See [Connector sign-in](#connector-sign-in) |
| `priory-person` | `priory answer`, `dismiss`, `deliver`, `resume`, `revive`, `cancel`, `release`, `hold`, `move`, `say`, `unsay`, `overturn`, `pause`, `unpause`, `autopilot`, `snooze`, `seen`, `subscribe`, `unsubscribe`, `give`, `eval`, `bench`, `label`, `upgrade`, `report pick`, `memories accept`, `memories drop`, `batch edit`, `runbook new`, `runbook close`, `patterns close`, `patterns dismiss`, `patterns capture`, `journal import`, `journal prune`, `journal export`, `journal --trigger`, `log compact`, `score --calibrate`, `check --tokens` and `mcp --outside`. `priory add`, `request`, `gate`, `batch add`, `score TASK` and the `memories` listing stay open to agents |
| `priory-outside` | `priory consult`. A person's own session may run it |
| `unreadable` | A script nested more than 16 levels deep, through `bash -c`, `$(...)`, `eval`, `find -exec` and the like, or an `env -S` string that expands a variable, such as `${VERB}`, or that `env` refuses. The guard cannot read it, so it denies it |

A factory adds its own guards with
[`[guard]`](../reference/factory.md#guard). A factory guard that matches the same call as
`gh-pr-merge` or `gh-pr-approve`, such as one on `gh pr`, does not rename it: the call keeps its
built-in guard.

A push to the task's own branch passes. For a branch that still tracks the trunk, the guard reads
the push's destination from `@{push}`. `git push --dry-run`, `git push -n` and a help request pass
too. A help request is `--help`, or `-h` for `gh` and `git`, after a word that is no option and
before `--`: in `gh pr merge 12 --body --help` the `--help` is the body, so the merge is guarded.

### Request bodies

The hook reads the JSON body of `gh api --input <file>` to tell a pending review from an approval.
It reads the body of two calls only: a POST to `repos/<owner>/<repo>/pulls/<n>/reviews` or
`repositories/<id>/pulls/<n>/reviews`, and a POST to `graphql`. The body can only lower the guard
to `gh-api-write`, for a review with no `event` of `APPROVE`, or for a GraphQL body that only adds
a review that does not approve. Any other body leaves the guard an unread body gets.

It reads the file only when the command is one plain `gh api` call: its first word is `gh`, with
no wrapper, assignment, redirection, variable, pipe or other command. An unquoted `;`, `&`, `|`,
`(`, `)`, `<`, `>`, `#`, `*`, `?`, `[` or line break, or a `$` or backtick outside single quotes,
also makes it not plain, even after the last argument, as in `2>&1`. The call must have no `-f`
or `-F` field. The tool must send its command as one string, and the call must not set
`dangerouslyDisableSandbox`. The file must be a regular file of at most 100 KiB inside the
worktree or the temp directory, after it resolves symlinks. A body from stdin (`--input -`), an
`--input` with no value, or any other file stays unread, so the write keeps the `gh-pr-approve`
or `gh-pr-merge` guard. A body that is not a JSON object is unread too.

A review body approves when any top-level `event` is `APPROVE`, a repeated key included. A
GraphQL body needs exactly one string `query` that holds one `mutation` operation. The guard reads
its root fields, aliases included, and lowers the guard only when every root field is
`addPullRequestReview` and no string in the body is `APPROVE`. A denial names the command, never
the file's text.

When the body lowered the guard and the daemon allowed the call, the hook answers with
`permissionDecision: "allow"` and an `updatedInput` whose command is
`builtin printf '%s' '<body>' | command 'gh' ... '--input' '-'`. `gh` then sends the bytes the
hook checked, from stdin, whatever happens to the file after the read. `builtin` and `command`
skip a shell function or alias named `printf` or `gh`. The body travels as one argument of the
command, and Linux refuses one argument of 128 KiB or more with `E2BIG`. So the hook reads no body
over 100 KiB, and makes no command over 128 KiB once the body's quotes are escaped. No other call
gets an `allow`, so Claude Code's permission prompt and auto mode's classifier still see it.

An `allow` from the hook does not bypass the settings' `deny` and `ask` rules. Claude Code's
[hooks reference](https://code.claude.com/docs/en/hooks#pretooluse-decision-control) says "Deny
and ask rules are still evaluated regardless of what the hook returns", and its
[permissions page](https://code.claude.com/docs/en/permissions#precedence-among-rules-hooks-and-mods)
says "a matching deny rule blocks the call, and a matching ask rule still prompts even when the
hook returned `"allow"`". Claude Code checks those rules against the rewritten command.

## Staged tasks

At the irreversible model step of a [staged task](tools.md#staged-tasks), the guard decides as
above, then denies each call it would have let through. It records the call as
[`factory.tool.staged`](../trace-schema.md#factorytoolstaged), not `factory.tool.allowed`, so the
step's write caps do not count it. A call that a real run would be denied is denied and recorded as
`factory.tool.denied`, as usual. The agent reads that the call was recorded, that it should not try
it another way, and that it should list the call in its result.

That run's pane sets `PRIORY_STAGED`. The hook then also sends each call that may write outside the
machine, which no guard matches, to the daemon under the guard `staged-publish`, and the daemon
records and denies it the same way. Staging denies by default: [Staged
tasks](tools.md#staged-tasks) lists the reads it lets through.

## News before a pull request

The hook also delivers news that may end the task's work, such as its issue moved to Duplicate,
during the turn (see [News during a turn](routing.md#news-during-a-turn)). This is no approval rule:
it holds a call once, and the call passes when the agent makes it again.

When `news/<session>/news` exists in Priory home, the hook asks the daemon for the unread news. It
refuses the call once, with the news as its reason, when the call:

- runs `gh pr create`, or a `git push` that is no dry run;
- is an MCP tool named `create_pull_request`, or the `priory` server's `result`, `ask`, `wait`,
  `consult` or `hand_over`;
- matches a guard, and the guard let it through.

After such a refusal, the daemon marks the news it showed read. Any other call runs, with news that
no call showed yet added to its context. A subagent's call never shows or reads the news: one that
news holds is refused each time, and the refusal tells the subagent to report to the main agent.

The hook waits for the daemon on a call that news holds for as long as its deadline allows, about
21 seconds, and up to one second on any other. When the daemon does not answer in time, the call runs and the news stays unread: unlike
an approval, news must not stop a run while the daemon restarts.

When `news/<session>/says` exists, the hook also asks for a person's says sent during the turn,
and adds them to the call. It refuses a call a guard matched once with them, and holds no other
call (see [A person's say during a turn](routing.md#a-persons-say-during-a-turn)).

## Private terms

A factory with [`[private]`](../reference/factory.md#private) keeps its private terms out of the
repositories it lists. The hook screens each call that publishes to one:

- `git push`: the author, committer, message, file paths and added lines of every commit the
  remote lacks, so a line that a later commit removes still counts;
- `gh pr create`, `edit` and `merge`: the arguments, the body and, for `create`, the branch's
  commits;
- `gh api` writes to a repository or to `graphql` with a `mutation`, and the MCP tools that create,
  update or merge a pull request or write files.

A hit denies the call with each rule's label and location, such as `rule ticket-id: commit 1a2b3c4
src/x.rs:40`, and tells the agent to rewrite it. The denial never holds the term, and nothing
grants the call. The trace records it as `factory.tool.denied` with the guard `private-terms`. An
`open-pr` step screens the same way before it pushes, and fails on a hit. So does the start of a
[cloud run](cloud.md), which blocks its task. A push, `gh pr create` and `open-pr` leave out what
the remote already holds.

The destination is the push's remote, `-R`, the endpoint, the MCP tool's arguments, or the folder's
remotes. One Priory cannot read, or that an environment variable or `git -c` in the call may change,
counts as listed. When the hook cannot tell the folder, and no `-R` names the repository, it denies
the call.

On a listed repository, the hook also denies what it cannot read, such as a body or argument that
holds a command's output, though `$(cat FILE)` and a literal heredoc are read.

The hook asks the daemon for the terms at each such call, so they are never in the run's
environment. A run that sets out to learn them from the socket can: the screen stops terms a run
copies by accident.

These are not screened: `curl`, `gh issue` commands, `gh pr comment` and `gh pr review`, MCP tools
that write issues or comments, a repository's description and releases, branch names, tag messages,
and a script file that publishes.

## Connector sign-in

An MCP server that needs a sign-in offers an `authenticate` tool in place of its own. A run that
calls it clears the stored token, so one unattended run signs out every later run. The guard
denies `authenticate` and `complete_authentication` in every run, and only an agent with
`connectorSignIn = true` in its frontmatter passes (see [agents.md](../reference/agents.md)).

The denial tells the agent to carry on with its other sources and to name the connector in its
result. The connector is the server in the tool's name: `linear` for `mcp__linear__authenticate`.
Each denial also adds a to-do, `Sign in to <connector>`, to the desk, unless one is open already
(see [desk.md](desk.md#sign-in-to-dos)).

## Servers a connector run does not name

A run whose agent names claude.ai `connectors`, or a server Claude Code provides itself such as
`claude-artifacts`, starts without `--strict-mcp-config`. So it loads every server and connector
of the person's (see [agents.md](../reference/agents.md#connectors)). Its pane gets
`PRIORY_MCP_SERVERS`, the servers its agent names, such as
`priory,sentry,claude-artifacts,claude_ai_Linear`. The guard denies a call of any other MCP tool, without asking the
daemon, and before the sign-in guard, so a connector the agent does not name never adds a sign-in
to-do.

## File mentions

Claude Code reads a file that a prompt names with `@`, such as `@~/.ssh/config` or
`@/etc/hostname`, and puts its content in the request before the model sees the prompt. No tool
call happens, so no `PreToolUse` hook and no permission rule sees the read. A prompt can hold text
that others wrote: a comment, an issue, a pull request, a say or a pane's screen. So Priory sets
`CLAUDE_CODE_DISABLE_ATTACHMENTS=1`, which turns these mentions off:

- in the `env` of every run's Claude Code settings, so a run gets the mention as plain text, and
  its agent can read the file with the `Read` tool, which the guard sees;
- on every headless `claude` the daemon starts: the stall handler, the summarizer, a judge, a
  `priory eval` turn, a cloud wake, the rate limit probe and `claude mcp get`.

Up to release 1.3.137, a mention in a handler's or summarizer's prompt sent the file to the model's
provider, and the model could repeat it in its answer. A mention typed into a run outside a jail
did the same, past the guard. Tests showed both with Claude Code 2.1.358. A
[jailed run](sandboxes.md#what-a-jailed-run-sees) can only name files inside its jail. Codex 0.172.0
sends a mention as plain text, in `codex exec` and in its terminal app, so Codex runs need nothing.

## How a command is read

The guard parses the command rather than matching its text. It splits it into simple commands at
operators, newlines and parentheses, and reads the commands inside `$(...)`, backticks and
`<(...)`. It reads a heredoc body as text, so a pull request body that mentions `git push origin
main` is not a command, unless a shell reads the body, as in `bash <<'EOF'` or `echo '...' | sh`.
It drops redirections, leading assignments and wrappers such as `env`, `sudo`, `nsenter`,
`timeout` and `xargs`, and reads `env -C`, `sudo -D` and `nsenter --wd` as a `cd`, and reads the script of `bash -c`, `eval`, `env -S` and `find -exec`. It names the program
by its file name, drops options and their values, such as `gh -R`, then compares the first words
left with each guard. So `echo 'gh pr merge 12'` and `gh pr list --search merge` are not calls.

The guard is not a sandbox. It does not see a program named by a variable, such as
`x=gh; $x pr merge 12`, a script file the agent writes and then runs, another HTTP client such as
`python`, a line written straight to the daemon's socket, or a message published straight to the
log. Nor does it see `priory report reply` run with `PRIORY_SESSION` unset, which the daemon stores
as a person's reply. It stops an agent that reaches for an irreversible tool directly or through a
wrapper.

## The hook and its deadline

Every Claude run's settings register `priory hook PreToolUse`, with a 30-second hook timeout, for
`Bash` and `mcp__.*` calls, and for the file tools so the hook can add the skills and memories whose
`paths` match the file (see [skills.md](skills.md#skills-and-memories-by-path)). A Codex run
registers it for every tool (see [codex.md](codex.md)).

The hook matches the call itself, with the built-in guards and the factory's, which the run's pane
holds in `PRIORY_GUARD`. A call no guard matches passes at once, without the daemon, so reads keep
working while the daemon restarts. For a guarded call, the hook asks the daemon over the socket
(see [home.md](home.md)) about each guard the call hits, and waits up to 20 seconds for each answer.
It denies the call when the daemon says no, does not listen or does not answer in time, and when it
cannot read its input. The whole hook has 23 seconds; past that, or if it panics, it denies. Every
one of those paths prints a deny and exits 0, because Claude lets a call through when a
`PreToolUse` hook fails or times out.
