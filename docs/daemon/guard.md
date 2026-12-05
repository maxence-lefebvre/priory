# The tool guard

The approval rule covers steps: an irreversible step runs only after a person approved it, unless it
is `autonomous` (see [workflows.md](../reference/workflows.md#irreversible-steps-and-their-gates)).
An agent inside a model step can still do something irreversible itself, such as `gh pr merge`,
`git push origin main` or a Slack post. Claude's permission deny rules do not stop it reliably: a
rule on `gh pr merge` misses `gh -R owner/repo pr merge` and `bash -c 'gh pr merge 12'`. The tool
guard closes that gap with a `PreToolUse` hook, which Claude runs before every matching call, in
every permission mode, before any allow rule. A repository's own `.claude/settings.json`, which a
trusted folder loads, runs beside the guard, whether a person trusted the folder or
`trust_worktrees` did. Name only repositories whose settings you trust.

## What the guard denies

A call is guarded when a guard matches it. A guarded call runs only when one of these holds:

- the task's current step is an irreversible model step that lists the guard in its own
  `guard.allow`, and either a person approved the step in the task's current generation and the
  task's branch is still at the commit the approval was given for, or the step is `autonomous`. A
  [written answer](waits.md#asks-and-answers) voids the approval;
- the task's workflow lists the guard in `guard.allow`.

An approved or `autonomous` step grants only the guards it names. A step that names none may make
no guarded call beyond its workflow's list.

`gh-pr-merge` and `gh-pr-approve` need a person's approval: an `autonomous` step's grant never
covers them, and `priory check` refuses them in an `autonomous` step's `guard.allow` and in a
workflow's. So no call the guard reads merges or approves a pull request without a human step
that approves the step making it.

`priory-person` covers Priory's own verbs that only a person runs, such as `priory answer`, which
would let an agent approve its own step. Nothing grants it: `priory check` refuses it in any
`guard.allow`, so the guard denies it in every run. Those verbs also refuse to run in a shell that
has `PRIORY_SESSION`, which every run's pane sets.

`priory-outside` covers `priory consult`, which a person runs from the desk or from their own
Claude Code session, and which a run makes with its `consult` tool instead. Nothing grants it
either, so a run cannot get around its `[consult.allow]` list or `per_task` by unsetting
`PRIORY_SESSION`. The person's own session's hook lets it through.

A person's own session is not a run. Its MCP server, `priory mcp --outside`, serves `answer` and
`dismiss` tools that decide only an ask a lead could answer, and Priory records the session, never
a person, as the decider (see [tools.md](tools.md#answers-from-the-session)). The server refuses to
start where `PRIORY_SESSION` is set, so a run cannot reach those tools, and the session's
[outside hook](tools.md#the-outside-hook) still denies `priory answer` and every other person verb
the model types.

A call that runs several guarded commands, such as `gh pr merge 12 && git push --force`, needs a yes
for each one. A call that also moves the branch's commit, such as `git commit -am fix && gh pr
merge 12`, cannot rely on an approval bound to the commit before it: the guard denies it and tells
the agent to run the guarded command in a call of its own.

Otherwise the hook denies the call. The agent reads why, and that it should call the `ask` tool if a
person must do or approve it. The daemon appends a `factory.tool.denied` record to the trace (see
[the trace schema](../trace-schema.md#factorytooldenied)), so `priory trace` shows each denial
with its task, step, guard and command.

So the guard reuses the step's approval. A workflow that needs an agent to merge gives it a step for
that, such as an irreversible `merge` model step with `guard = { allow = ["gh-pr-merge"] }` that a
human step `approves`. The daemon already refuses to start that step without the approval. The
guard then lets the merge through inside it, and nowhere else.

A run with no task step, such as the stall handler, is denied every guarded call.

## Write caps

An irreversible model step's `max_per_run` and `max_per_day` keys cap the guarded calls that its own
`guard.allow` lets through (see [workflows.md](../reference/workflows.md#step-keys)). The guard
records each such call as `factory.tool.allowed` on the trace, and counts those records before it
lets the next one through:

- `max_per_run`: the task's calls at this step, across every run and generation of the step;
- `max_per_day`: the calls at this step, since local midnight on the daemon's machine, of every
  task of the workflow that the same trigger requested.

The call past either cap is denied, and the agent reads which cap it reached and that it should
list what it held back in its result. A denied call does not count. A call that the workflow's own
`guard.allow` lets through is neither counted nor capped.

`examples/errors/` caps its filing step at 3 issue tracker writes per run and 10 per day.

## Built-in guards

| Guard | Matches |
| ----- | ------- |
| `gh-pr-merge` | `gh pr merge`; a `gh api` write to `repos/<owner>/<repo>/pulls/<n>/merge` or `repos/<owner>/<repo>/merges`, or to `graphql` with `mergePullRequest`, `enablePullRequestAutoMerge` or a body read from a file; and MCP tools named `merge_pull_request` or `enable_pr_auto_merge` |
| `gh-pr-approve` | `gh pr review` with `--approve`, or `-a` alone or in a cluster such as `-ab`; a `gh api` write to a pull request's `reviews` with `event=APPROVE` or a body read from a file; a `gh api` write to `graphql` with a `PullRequestReview` mutation and `APPROVE`; and MCP tools named `pull_request_review_write`, `create_pull_request_review`, `create_and_submit_pull_request_review` or `submit_pending_pull_request_review`, whatever review they write, since the guard cannot read their arguments |
| `gh-pr-comment` | `gh pr comment` |
| `gh-issue-comment` | `gh issue comment` |
| `gh-api-write` | `gh api` with a method other than GET, or with a field or `--input`, which make it a POST, other than the merges and approvals above |
| `git-push-default` | `git push` whose destination is `main`, `master` or `origin/HEAD`'s branch; a push with no refspec whose `@{push}` or current branch is one of those; `--all`, `--branches` and wildcard refspecs; a push with a `-c` or `--config-env` setting of `push.*`, `branch.*`, `remote.pushDefault` or `remote.<name>.push`; a `gh api` write to `git/refs/heads/<that branch>`; and MCP tools named `push_files`, `create_or_update_file` or `delete_file` |
| `git-push-force` | `git push` with `--force`, `--force-with-lease`, `-f`, `--mirror`, `--delete`, `-d`, `--prune`, a `+refspec` or a `:branch` deletion; a push while `remote.<name>.mirror` is set, on the command line or in git's config; and a `gh api` `DELETE` of `git/refs/heads/<branch>` or a write to it with `force=true` |
| `slack-write` | `curl` or `wget` to `hooks.slack.com` or `slack.com/api/chat.*`, and `slack chat send` |
| `linear-write` | `curl` or `wget` to `api.linear.app` with a body that holds `mutation` or comes from a file, and `linear issue create`, `update`, `delete` or `comment` |
| `mcp-write` | MCP tools named `add_issue_comment`, `send_message`, `slack_send_message`, `schedule_message`, `slack_schedule_message`, `save_comment`, `create_comment`, `save_issue`, `create_issue` or `update_issue`, on any server but `priory` |
| `connector-sign-in` | MCP tools named `authenticate` or `complete_authentication`, on any server but `priory`. See [Connector sign-in](#connector-sign-in) |
| `priory-person` | `priory answer`, `dismiss`, `deliver`, `resume`, `revive`, `cancel`, `release`, `hold`, `move`, `say`, `overturn`, `pause`, `unpause`, `autopilot`, `snooze`, `seen`, `subscribe`, `unsubscribe`, `give`, `eval`, `bench`, `label`, `report pick`, `memories accept`, `memories drop`, `batch edit`, `score --calibrate` and `mcp --outside`. `priory add`, `request`, `gate`, `batch add`, `score TASK` and the `memories` listing stay open to agents |
| `priory-outside` | `priory consult`. A person's own session may run it |
| `unreadable` | A script nested more than 16 levels deep, through `bash -c`, `$(...)`, `eval`, `find -exec` and the like. The guard cannot read it, so the daemon denies it: "too deeply nested for the guard to read". It also covers an `env -S` string that expands a variable, such as `${VERB}`, or that `env` refuses, such as one with an unknown escape. Nothing grants it |

An MCP tool's server is the part of its name before the last `__`, so a server named `my__srv`
cannot hide a tool's name.

A push to the task's own branch passes. A task's branch created since tracking was dropped tracks
nothing, so a bare `git push` with `push.default = upstream` does not reach the trunk. For an older
branch that still tracks it, the guard reads the push's destination from `@{push}`. `git push --dry-run`, `git push -n` and a help
request pass too. A help request is `--help`, or `-h` for `gh` and `git`, after a word that is no
option and before `--`: in `gh pr merge 12 --body --help` the `--help` is the body, so the merge is
guarded. A factory adds its own guards with `[guard]` in
`factory.toml` (see [factory.md](../reference/factory.md#guard)). A factory guard that matches the
same call as `gh-pr-merge` or `gh-pr-approve`, such as one on `gh pr` or `mcp__github__*`, does not
rename it: the call keeps its built-in guard.

## News before a pull request

The hook also delivers news that may end the task's work, such as its Linear issue moved to
Duplicate, during the turn (see [News during a turn](routing.md#news-during-a-turn)). This is no
approval rule: it holds a call once, and the call passes when the agent makes it again.

When `news/<session>/news` exists in Priory home, the hook asks the daemon for the unread news.
The hook refuses the call once, with the news as its reason, when the call:

- runs `gh pr create`, or `git push` that is no dry run, as the guard reads a command: the last of
  `--dry-run` and `--no-dry-run` decides;
- is an MCP tool named `create_pull_request`, or the `priory` server's `result`, `ask`, `wait`,
  `consult` or `hand_over`;
- matches a guard, and the guard let it through.

After such a refusal, the hook tells the daemon which news it showed, and the daemon marks that
news read. A refusal whose acknowledgement is lost leaves the news unread, so the next such call is
held again.

Any other call runs, with news that no call showed yet added to its context. That leaves the news
unread. Without the marker the hook asks nothing.

A subagent's call never shows or reads the news. When it is one that news holds, it is refused each
time, and the refusal tells the subagent to report to the main agent. Its other calls run with
nothing added. The `result`, `ask`, `wait` and `consult` tools cannot tell a subagent's call from
the main agent's, for a harness whose hook does not reach them.

The hook waits up to 5 seconds for the daemon on a call that news holds, as it does for a guard, and
up to one second on any other call. Both fit in what the guard left of the hook's 8 seconds, so
news never makes the hook deny a call for lack of time. When the daemon does not answer in time, the call runs and the
news stays unread for the next call: unlike an approval, news must not stop a run while the daemon
restarts.

## Private terms

A factory with [`[private]`](../reference/factory.md#private) keeps its private terms out of the
repositories it lists. The hook screens each call that publishes to one:

- `git push`: the author, the committer, the message, the file paths and the added lines of every commit the remote lacks, so a
  line that a later commit removes still counts. A merge shows only what it resolved;
- `gh pr create`, `gh pr edit` and `gh pr merge`: the arguments, the body file and text elsewhere in the call, such
  as a heredoc or a file `cat` prints, and, for `create`, the branch's commits;
- `gh api` writes to a repository's pull requests, issues, contents, merges and git data, or
  to `graphql`;
- MCP tools named `create_pull_request`, `update_pull_request`, `push_files`,
  `create_or_update_file`, `merge_pull_request` or `delete_file`, whose path is not read.

A hit denies the call with each rule's label and location, such as
`rule ticket-id: commit 1a2b3c4 src/x.rs:40`, and tells the agent to rewrite it. The denial never
holds the term. Nothing grants the call. It is on the trace as `factory.tool.denied` with the guard
`private-terms` and the call's name without its arguments. An `open-pr` step screens the same way
before it pushes any branch, and fails on a hit. So does a start of a
[cloud run](cloud.md), which blocks its task on a hit.

A `gh api graphql` call whose `query` is literal text without the word `mutation` writes nothing, so it
is not screened. `gh pr create` and `open-pr` leave out what the stated base already holds on the
remote.

The destination is the push's remote, `-R`, the endpoint, the MCP tool's arguments, or the folder's
remotes. One Priory cannot read counts as listed, as does one that a `GH_REPO`, `GH_HOST`, `GIT_DIR`,
`GIT_WORK_TREE` or `GIT_CONFIG*` assignment in the call, or `git -c` with a `remote`, `branch`, `url` or
`include` key, may change. In the endpoint, `cd` and `git -C`, a variable that the call sets once, to
literal text, earlier in the call, is read. That holds even when the assignment may not run.

A `cd` that opens the call moves the folder. A `cd` later in the call, or in a subshell, a pipe or `bash -c`, may not last, so the hook checks the folder
before it too, and drops a folder that is not a repository when another is one, unless the call may
create one, as `git clone` or `cp` does. A script that creates a repository is not seen. When the hook
cannot tell the folder, and no `-R` names the repository, it denies the call.

On a listed repository, the hook also denies what it cannot read:

- a push or a `gh pr create` after a command in the same call that moves what it sends. In a call with
  a loop or a function, the order does not count;
- a push to a URL that no remote has, and a revision that does not resolve or
  that holds a variable or a command's output;
- a title, a body or a `gh api` argument that holds a command's output, or a variable the call does
  not set to literal text. `$(cat FILE)` and a literal heredoc are read;
- a body from stdin, a missing body file, and one that the same call writes other than with a literal
  `echo`, `printf` or heredoc.

A push leaves out what the pushed remote, and every remote whose URLs are all listed, already holds.

The hook asks the daemon for the terms at each such call, so they are never in the run's
environment, which holds only `PRIORY_PRIVATE=1`. The daemon answers any process that reaches its
socket, and a jailed run reaches it, so a run that sets out to learn the terms can. The screen stops
terms that a run copies by accident, not a run that works around it. The hook denies the call when
the daemon does not answer.

These are not screened: `curl`, `gh issue` commands, `gh pr comment` and `gh pr review`, MCP tools
that write issues or comments, a repository's description and releases, branch names and tag
messages. A script file that publishes is not seen.

## Connector sign-in

An MCP server that needs a sign-in offers an `authenticate` tool in place of its own. A run that
calls it clears the stored token, so one unattended run signs out every later run. The guard
denies `authenticate` and `complete_authentication` in every run, and only an agent with
`connectorSignIn = true` in its frontmatter passes (see [agents.md](../reference/agents.md)).
Nothing else grants `connector-sign-in`: `priory check` refuses it in any `guard.allow`.

The denial tells the agent to carry on with its other sources and to name the connector in its
result. The connector is the server in the tool's name: `linear` for `mcp__linear__authenticate`.
Each denial also does two things:

- It appends a `factory.tool.denied` record with the task, step and tool, as any denial does.
- It adds a to-do, `Sign in to <connector>`, to the desk, unless one is open already. Two runs
  denied for one connector leave one item. See [desk.md](desk.md#sign-in-to-dos).

## Servers a connector run does not name

A run whose agent names claude.ai `connectors` starts without `--strict-mcp-config`, so it loads
every server and connector of the person's (see [agents.md](../reference/agents.md#connectors)).
Its pane gets `PRIORY_MCP_SERVERS`, the servers its agent names as their tools name them, such as
`priory,sentry,claude_ai_Linear`. The guard denies a call of any other MCP tool, without asking the
daemon, and tells the agent to carry on with its other sources. It denies it before the sign-in
guard, so a connector the agent does not name never adds a sign-in to-do. A run without connectors
has no such variable, and `--strict-mcp-config` keeps other servers out.

## How a command is read

The guard parses the command rather than matching its text:

1. It splits the command into simple commands at `;`, `&&`, `||`, `|`, `&`, newlines and
   parentheses, and reads the commands inside `$(...)`, backticks and `<(...)`, quoted or not.
2. It reads a heredoc body as text, so a pull request body that mentions `git push origin main`
   is not a command. It still reads the `$(...)` and backticks of a body whose delimiter is not
   quoted, and reads the body as a script when a shell on that line reads its stdin, as in
   `bash <<'EOF'` or `cat <<'EOF' | sh`. A heredoc inside `$(...)` is read the same way, so an
   apostrophe in its body hides nothing after it. It reads a here-string, and the text `echo` or
   `printf` pipes, as a script when a shell reads it, as in `bash <<< '...'` or
   `echo '...' | sh`.
3. It drops redirections, with their descriptor numbers, such as `2>/dev/null`.
4. It drops leading `NAME=value` assignments and shell keywords, then unwraps `env`, `sudo`, `doas`,
   `nice`, `nohup`, `setsid`, `timeout`, `time`, `stdbuf`, `xargs`, `command` and `exec`, with
   their options. It reads the script that `sh -c`, `bash -c`, `zsh -c` or `eval` runs, and splits
   an `env -S` string as GNU `env` does, its `\_` separators and quotes included,
   `$'...'` quotes with their `\xHH` and octal escapes decoded to a byte as Bash does, the commands
   of `find -exec` as well as `find` itself, the
   body of `function f { ...; }`, and a brace list such as `{gh,pr,merge,12}`.
5. It names the program by its file name, so `/usr/bin/gh` is `gh`.
6. It drops options and the values of the options that take one, such as `gh -R` and `git -C`, then
   compares the first words left with each guard.

A quoted mention, such as `echo 'gh pr merge 12'`, and a search term, such as
`gh pr list --search merge`, are not calls.

The guard is not a sandbox. It does not see a program named by a variable, such as
`x=gh; $x pr merge 12`, a script file the agent writes and then runs, another HTTP client such as
`python`, or a line written straight to the daemon's socket, as with `nc`. Nor does it see a message
published straight to the log, as with herdr-bus's CLI or `psql`, such as a `priory.ask.answered`
that answers another runner's ask. Nor does it see `priory report reply` run with `PRIORY_SESSION`
unset, which the daemon stores as a person's reply. It stops an agent that reaches for an irreversible tool
directly or through a wrapper.

## The hook and its deadline

Every Claude run's settings register `priory hook PreToolUse` for `Bash` and `mcp__.*` calls, with a
30-second hook timeout. They register it for the file tools `Read`, `Edit`, `Write`, `MultiEdit`
and `NotebookEdit` too, which no guard matches, so the hook can add the skills and memories whose
`paths` match the file (see [skills.md](skills.md#skills-and-memories-by-path)). A Codex run registers it for every tool (see [codex.md](codex.md)).

The hook matches the call itself, with the built-in guards and the factory's, which the run's pane
holds in `PRIORY_GUARD`. A call no guard matches passes at once, without the daemon, so reads keep
working while the daemon restarts.
A call to a connector with an open sign-in to-do that the guards allow also reports the use to the daemon, and waits at most one second for the answer (see [desk.md](desk.md#sign-in-to-dos)).

For a guarded call, the hook asks the daemon over the socket (see [home.md](home.md)) about each
guard the call hits, and waits up to 5 seconds for each answer. It denies the call when the daemon
says no, when no daemon listens, when the daemon does not answer in time, and when it cannot read
its input. The whole hook, git and the connection included, has 8 seconds; past that, or if it
panics, it denies. Every one of those paths prints a deny and exits 0, because Claude lets a call
through when a `PreToolUse` hook fails or times out.
