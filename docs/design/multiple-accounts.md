# More than one Claude account on a runner

A runner signs in to one Claude account. When that account's seven-day window fills, every Claude
run waits, even if the person holds a second account. Signing the whole machine in to the other
account by hand loses what belongs to the first: its claude.ai connectors and its cloud
environments. So the unit of a switch is the run, not the machine. Most runs that review, triage or
build need neither connectors nor a cloud environment.

This note designs how a runner names several accounts, which runs may use each one, how the daemon
picks one at a launch, and what the person sees. It starts with what Anthropic's terms say, since
they decide how far the design may go.

Status: slices 1 to 4 are on `main`.

## What Anthropic's terms say

Read on 2027-01-01. No page says that one person may hold two Pro or Max subscriptions and use
both in this way, and no page forbids it either. A move to a second account because the first one
is full reads close to a sentence of the Usage Policy, so **whether the daemon may pick another
account on a full window is unclear**.

The person who asked for this note decided, on 2027-01-01, that the daemon picks an account with
room. This note designs that, under three limits: the factory turns it on with a key, it is off by
default, and `priory check` prints the terms notice below whenever the key is on. Until Anthropic
confirms such a move in writing, a person who keeps the default gets no automatic move.

What the pages say:

- The [Consumer Terms](https://www.anthropic.com/legal/consumer-terms) (effective Oct 8, 2025) ban
  sharing, not holding two accounts: "You may not share your Account login information, Anthropic
  API key, or Account credentials with anyone else. You also may not make your Account available
  to anyone else."
- They also ban, "Except when you are accessing our Services via an Anthropic API Key or where we
  otherwise explicitly permit it, to access the Services through automated or non-human means,
  whether through a bot, script, or otherwise." Priory already depends on that explicit
  permission. The help page [Use the Claude Agent SDK with your Claude
  plan](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan)
  says that signed in with a plan, "the Claude Agent SDK and `claude -p` still draw from your
  subscription limits".
- The [Usage Policy](https://www.anthropic.com/legal/aup) (effective Dec 8, 2026) bans two things
  close to this design: to "Coordinate malicious activity across multiple accounts, or create
  multiple accounts, to avoid detection, circumvent product guardrails, or generate identical or
  similar inputs that otherwise violate our Usage Policy", and to "Intentionally bypass or
  interfere with capabilities, restrictions, or guardrails established within our products". The
  policy does not name usage limits. A reader could still take a move to a second account when the
  first one is full as a way around a restriction.
- Claude Code's [Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance) page
  says: "Advertised usage limits for Pro, Max, and Ultra plans assume ordinary, individual usage of
  Claude Code and the Agent SDK." It does not define "ordinary". The same page allows the
  arrangement Priory uses: "Nor does it prevent an end user from signing in to the unmodified
  Claude Code binary with their own Claude subscription". It forbids developers to "collect,
  store, or intermediate Claude.ai credentials or session tokens", so Priory never touches one.
- Claude Code's [Authentication](https://code.claude.com/docs/en/authentication#log-in-with-multiple-accounts)
  page documents more than one login on one machine: "To stay signed in to multiple accounts at
  once, such as work and personal accounts, give each account its own configuration directory."
  Its example is a work account and a personal one, not two personal subscriptions.
- [Verify your phone number](https://support.claude.com/en/articles/8287232-verify-your-phone-number)
  expects a person to hold several accounts: "We only allow a maximum of three Claude accounts to
  be verified with the same phone number."
- [Use Claude Code with your Pro, Max or Ultra
  plan](https://support.claude.com/en/articles/11145838-use-claude-code-with-your-pro-max-or-ultra-plan)
  lists what a person may do at a limit: upgrade, turn on usage credits, use API credits, or
  "Wait until your usage limits reset". A second subscription is not on the list.

Could not check: an Anthropic announcement of the seven-day limits that is said to mention account
sharing. No official copy of it was found, so this note does not quote it.

Reading: holding two subscriptions is not forbidden, and unattended runs through the unmodified
`claude` binary are allowed in principle. A pick of another account on a full window is unclear.

## What Claude Code does

Each fact names its source. Read again on 2027-01-01, and measured on Claude Code 2.1.358, on
Linux, with a config folder that never signed in.

1. One config folder per account is the documented way: "Each directory has its own settings,
   session history, and claude.ai login or API key"
   ([authentication](https://code.claude.com/docs/en/authentication#log-in-with-multiple-accounts)).
   The exception is a Claude Console sign-in without an API key, which Claude Code stores outside
   the folder. `CLAUDE_CONFIG_DIR` moves "your personal settings, session history, plugins, and
   `.claude.json` file" ([claude-directory](https://code.claude.com/docs/en/claude-directory)).
2. Each folder has its own login. On Linux the credentials are in the folder's `.credentials.json`.
   On macOS the Keychain entry is keyed to the folder, "so a session with a different
   `CLAUDE_CONFIG_DIR` reads a different entry"
   ([authentication](https://code.claude.com/docs/en/authentication#credential-management)).
   Tested: `CLAUDE_CONFIG_DIR=<empty folder> claude auth status --json` gives `"loggedIn": false`
   and `"authMethod": "none"`, while the person's own folder is signed in. So a new folder does not
   fall back on `~/.claude`'s login. On a first start, Claude Code writes a `.claude.json` with no
   `oauthAccount` into the new folder.
3. `claude auth status --json` says whether a folder is signed in, with `loggedIn`, `authMethod`,
   `subscriptionType` and `configDirectory`, and with no token. It also gives the account's email
   and organization, so Priory keeps only `loggedIn` and never prints the rest. `claude auth login`
   signs a folder in through Anthropic's own flow, and Claude Code refreshes that login itself.
4. `CLAUDE_CODE_OAUTH_TOKEN` "Takes precedence over keychain-stored credentials"
   ([env-vars](https://code.claude.com/docs/en/env-vars)), and a run under it loads no claude.ai
   connector ([mcp](https://code.claude.com/docs/en/mcp#use-mcp-servers-from-claude-ai)). With it
   set, every folder would use that one account.
5. Transcripts are in `<folder>/projects/<project>/<session>.jsonl`, and the auto memory of a
   project is in the same `projects/<project>`
   ([sessions](https://code.claude.com/docs/en/sessions#where-transcripts-are-stored)).
   `claude --resume <session-id>` searches the current project, then every other project, and
   `claude --resume <transcript-path>` "Resumes the session stored in the `.jsonl` transcript file
   at that absolute path".
6. Connectors follow the signed-in claude.ai account
   ([mcp](https://code.claude.com/docs/en/mcp#use-mcp-servers-from-claude-ai)).
7. A cloud session is the account's. Teleport needs "the same claude.ai account used in the cloud
   session"
   ([claude-code-on-the-web](https://code.claude.com/docs/en/claude-code-on-the-web#teleport-requirements)),
   and a personal cloud environment belongs to one person
   ([cloud-environments](https://code.claude.com/docs/en/cloud-environments#organization-shared-environments)).
   [diocese.md](diocese.md#sign-in-and-tokens) found that a session cannot get messages from
   another account. `claude --cloud` runs in the environment that `remote.defaultEnvironmentId`
   names, which `/remote-env` saves in user settings, and `--environment` takes only self-hosted
   `ccpool_` ids ([cloud-environments](https://code.claude.com/docs/en/cloud-environments)). JSON
   given with `--settings` outranks local, project and user settings
   ([settings](https://code.claude.com/docs/en/settings)), so it names another account's own
   environment over the linked `settings.json`.
8. The OAuth login of a remote MCP server is kept in the same credential store as the Claude login:
   its secret is "stored securely in your system keychain (macOS) or a credentials file, not in
   your config" ([mcp](https://code.claude.com/docs/en/mcp)).
9. A status line command gets `rate_limits.five_hour` and `rate_limits.seven_day` for a Pro, Max or
   Ultra subscriber ([statusline](https://code.claude.com/docs/en/statusline#available-data)).

10. Claude Code reads every part of the table in [What each folder must hold
    again](#what-each-folder-must-hold-again) through a symbolic link, and writes through one.
    `scripts/accounts/links.sh` tests it with a folder that never signed in. It gives `claude` a
    dummy API key and a local server that records each request, so it signs in to nothing. Its
    output on Claude Code 2.1.358, on Linux, on 2027-01-02:

    ```text
    control, the main folder itself: MARKER_AGENT MARKER_CLAUDE_MD MARKER_COMMAND MARKER_PLUGIN MARKER_SKILL marker-settings-model
    through links, a folder that never signed in: MARKER_AGENT MARKER_CLAUDE_MD MARKER_COMMAND MARKER_PLUGIN MARKER_SKILL marker-settings-model
    transcripts in the target of projects/: 2
    settings.json after a plugin disable through it: link, main's enabledPlugins: "probe@probe-market": false
    settings.json after a plugin enable through it: link
    CLAUDE.md after the runs: link
    skills after the runs: link
    agents after the runs: link
    commands after the runs: link
    plugins after the runs: link
    projects after the runs: link
    ```

    So `skills/`, `agents/` and `commands/` move with `CLAUDE_CONFIG_DIR`. The settings' model,
    `CLAUDE.md`, a skill, an agent, a command and a plugin's skill all reach the request through
    links. A transcript lands in the target of `projects/`. A settings change through the link
    writes the main folder's file and keeps the link. The script tests one settings write, a plugin
    change, and not every command that writes settings, so `priory accounts` reports a link that
    turned into a file.
    Claude Code loads no `CLAUDE.md` under a session's scratchpad, so run the script with `TMPDIR`
    outside one.
11. An interactive Claude Code asks questions on its first start in a new folder, and a run in
    tmux would wait on them for a person. `scripts/accounts/first-start.sh` starts `claude` in
    tmux with the flags Priory gives a run, in a folder that never signed in, with a dummy API key
    and a local server. Each start seeds the folder's `.claude.json` with one more key. Its output
    on Claude Code 2.1.358, on Linux, on 2027-01-02:

    ```text
    a new folder: Choose the text style that looks best with your terminal
    hasCompletedOnboarding: Trust this folder?
    and folder trust: Detected a custom API key in your environment
    and the dummy key approved: the prompt, ready for a task
    ```

    So `hasCompletedOnboarding: true` answers the theme question, and the folder trust that Priory
    writes with `trust_worktrees` answers the next one. The API key question comes from the dummy
    key alone: a signed-in folder runs with no key, and the daemon moves no run while one is set.
    No permission mode adds a question: `manual`, `acceptEdits`, `plan`, `auto` and `dontAsk` each
    reach the prompt. `priory accounts add` writes a `.claude.json` that holds only
    `hasCompletedOnboarding`, and copies nothing of the main folder's. The pick skips a folder
    that lacks the key, and `priory accounts` names it.

Could not check:
- Whether a real login adds a question that a dummy key cannot show, such as a notice for the
  subscription. A dummy key signs in to nothing, so the script cannot show it. To rule it out,
  the person runs `CLAUDE_CONFIG_DIR=~/.claude-second claude` once in each new folder after
  `claude auth login`, and answers what it asks.
- Whether two `claude` processes on two folders, signed in to two accounts, run at the same time
  without trouble. The docs imply it, through one login per folder, and clauth's docs say it works.
- Whether `claude --resume` on another account continues a session that started on the first
  account. No Anthropic page ties a session to an account, and none says it works. clauth's docs
  say a resume under another profile "keeps the same conversation and appends to the same
  transcript".
- Whether the windows are counted per account. The help pages speak of "your" limits, so this
  note assumes they are. Readings per account, in slice 1, will show it.
- Which folder's credential store holds an MCP server's login when `CLAUDE_CONFIG_DIR` is set. The
  pages say the credentials file, and the folder holds that file, so this note assumes one set of
  MCP logins per folder.

## Prior art: clauth

[clauth](https://github.com/uwuclxdy/clauth) (MIT, Rust) manages several Claude accounts on one
machine, with a [wiki](https://github.com/uwuclxdy/clauth/wiki). This note read its README and
wiki on 2027-01-01, and did not install or run it. It offers two ways to change accounts:

- **A switch of the machine.** clauth "keeps a per-profile snapshot" of `.credentials.json` and the
  `env` block of `settings.json`, and "A switch swaps those two in place". A session running on the
  main folder "adopts the new account at its next request, mid-task".
- **`clauth start <profile>`.** It "launches `claude` against a temporary `~/.claude` mirror, so
  several accounts run at once". Where the system allows symbolic links, the mirror "links
  `~/.claude/jobs/`, `~/.claude/projects/` and `~/.claude/sessions/`", so every transcript stays in
  one place. A session started this way keeps its account: "a global switch never moves it".

What this note takes, and what it leaves:

1. **A folder per run, linked to one copy.** Taken. Priory gives each account one folder, linked to
   the main folder's settings, skills, plugins and `projects/`, as `clauth start` links its mirror.
   One folder per account, not one per session, is enough: Priory's runs already differ by
   worktree. Shared `projects/` keeps the auto memory of a project the same on every account.
2. **MCP server logins kept the same on every account.** Left. clauth's `sync_mcp_logins` covers
   the OAuth logins of remote MCP servers, which "belong to no Claude account". The daemon "reads
   every account's credential store" and writes each login into the others. It does not cover
   the claude.ai connectors, which belong to the account and which clauth cannot copy. A Priory run
   starts with `--strict-mcp-config` and its own local servers, so it needs no such login. An agent
   that needs a remote server with its own OAuth login names it as a connector or stays on `main`.
   Syncing would mean reading and writing credential files, which Priory never does.
3. **A fallback chain with a threshold per account.** Taken in part. clauth walks an ordered
   `fallback_chain` when the active account runs out of room, with a `fallback_threshold` of the
   five-hour window per account (95% by default) and a `weekly_switch_threshold` of the seven-day
   one for the whole chain (98% by default). Priory keeps the order and a ceiling per account, but
   picks only when a run starts, so nothing moves under a running session.

What this note avoids, as the request asked:

- **Swapping the credentials of the whole machine.** Priory never rewrites a folder's login. Each
  run names its folder with `CLAUDE_CONFIG_DIR`, and the person's own sessions stay on theirs.
- **Swapping an account under a running session.** A run keeps the account it started on until it
  ends, and a resume keeps it too (see [Resumed, revived and moved
  tasks](#resumed-revived-and-moved-tasks)).

Copying or refreshing credentials, as clauth does, against one sign-in per folder:

- clauth stores each profile's "OAuth token pair" in `~/.clauth/profiles/<name>/credentials.json`,
  and `clauth __oauth-token` refreshes a token "with less than an hour left". So clauth becomes a
  second refresher of the same login. It then has to settle which copy is newer, and its
  Security page sets several rules for that. Its own Codex page warns of the same problem: "two copies of one chain kill
  each other".
- One sign-in per folder costs the person one `claude auth login` per account and runner, once.
  Claude Code refreshes that login itself, so there is one copy and one refresher. Priory reads no
  token, which keeps it within the Legal and compliance page's "may not collect, store, or
  intermediate Claude.ai credentials or session tokens".
- So Priory takes one sign-in per folder, and never copies or refreshes a credential.

## Naming the accounts

A runner file names its other accounts under `accounts`, in the order the daemon tries them, each
by a name and its config folder:

```toml
# runners/desktop.toml
platform = { os = "linux" }
accounts = [{ name = "second", dir = "~/.claude-second" }]
```

- **The main account** is the folder the daemon runs with today: `$CLAUDE_CONFIG_DIR`, else
  `~/.claude`. It needs no entry, its name is `main`, and it always comes first. A runner file with
  no `accounts` works as today.
- **A name** is a label the factory's agents can use, so every runner that has the account uses
  the same name. The folder is this machine's own, so it lives in the runner file.
- **An account's identity** is `oauthAccount.accountUuid` of the folder's `.claude.json`, as for
  [the readings today](../daemon/spend.md#where-the-reading-comes-from). Two names whose folders
  are signed in to one account are one account: the daemon counts one set of readings for both and
  shows a notice.
- **Signing in.** The person runs `CLAUDE_CONFIG_DIR=~/.claude-second claude auth login` once.
  Priory never signs a folder in or out, never copies a credential file, and never reads one.

### What each folder must hold again

A second folder starts empty, and a run there must behave like a run on the main account. Priory
keeps one copy of what the person configures and links the other folders to it:

| Part | Where it is | How the second folder gets it |
| ---- | ----------- | ----------------------------- |
| Settings, `CLAUDE.md` | `settings.json`, `CLAUDE.md` | A link to the main folder's file |
| Skills, agents, commands | `skills/`, `agents/`, `commands/` | A link to the main folder's |
| Plugins | `plugins/`, and `enabledPlugins` of the settings | A link to the main folder's `plugins/`. Its `known_marketplaces.json` names absolute paths in the main folder, so a copy would point back there anyway |
| Transcripts and auto memory | `projects/` | A link to the main folder's `projects/`, as `clauth start` does |
| Folder trust | `projects` of `.claude.json` | Priory writes it in each account's `.claude.json`, as it writes the main one's today |
| Personal MCP servers | `mcpServers` of `.claude.json` | Nothing: a Priory run starts with `--strict-mcp-config` and its own servers, so it reads none |
| The login, and MCP server logins | `.credentials.json` or the Keychain | The person's own `claude auth login`. Never linked or copied |

`.claude.json` is not linked: it holds the account's `oauthAccount` and the login state.

`priory accounts add NAME DIR` creates the folder for its owner only, links each part above that
the main folder holds, and adds the runner file's entry as an `[[accounts]]` table, so the file's
comments stay. A part the main folder lacks gets no link. It refuses a folder that another user
owns or that its group or others can open, since the login would land there. It also refuses a
folder that holds a `.credentials.json` or any part it would link, a name or folder that
`priory check` would refuse, and a runner file that gives `accounts` as an inline list. A folder
signed in with another tool takes an entry added by hand instead. After a failure, it removes what
it made. Then it prints the login command. Only a person runs it, since it writes the runner file
and makes a folder that a run may later use. `priory accounts` lists each account with its folder,
whether it is signed in, its readings, and each part above that has drifted, such as a
`settings.json` that is a file and no longer a link, and a folder that others can open. Drift is reported and never repaired by
itself, since the person may have meant it.

A linked `settings.json` runs the person's status line command in the other folder's sessions
too. That command may write the [snapshot file](../daemon/spend.md#where-the-reading-comes-from),
which counts for `main`. So while another account's folder names a `statusLine`, the snapshot
file counts for `main` only when it names the main account's folder in `config_dir`. A run's
status line sends its `CLAUDE_CONFIG_DIR`, and the daemon refuses a reading from another folder.
The probe loads no user settings, so it runs no status line.

The [sandbox](../daemon/sandboxes.md) mounts the folder of the run's account, as `own_home` does
today for the main one. It also mounts the target of each link: read-only, except `projects/`,
which stays writable as it is today. `own_home` does not follow links yet.

## Which runs may use which account

The factory turns the feature on with `[accounts] pick = "room"` in `factory.toml`. With the
default, `pick = "main"`, every run uses the main account, whatever the runner files name.

An agent then names the accounts its runs may use, with the agent key `accounts`:

- `"any"`, the default once `pick = "room"`: any account of the runner, in the runner file's order.
- A list of names, such as `["main", "second"]`: those accounts only, in the runner file's order.
- `["main"]`: the main account only.

Some runs stay on the main account whatever the keys say, because they need what belongs to it:

- **A run whose agent names a connector**, unless another account lists it. Connectors follow the
  account, and Priory cannot see whether two accounts reach the same workspace. So such a run
  takes an account other than `main` only when its runner file entry lists each connector under
  `connectors`, the person's word that each one is signed in to `main`'s workspace.
  [The check](claude-ai-connectors.md) then asks that account. A failure there skips the account
  for 10 minutes instead of blocking the task.
- **A cloud run** (`harness = "claude-cloud"`), unless another account names its own cloud
  environment. An environment is the account's, and following the session later needs the same
  account. So a cloud run takes an account other than `main` only when its runner file entry sets
  `cloud_environment`, and every later call for the session uses that account's folder: see
  [cloud.md](../daemon/cloud.md#on-another-account).
- **The probe of an account** runs on that account, by definition.

`priory check` refuses:

- a name in the `accounts` of an agent with `connectors` whose runner file entry lacks one of them
  under `connectors`, naming the near miss when one differs only in case, spaces or a word;
- a name in a `claude-cloud` agent's `accounts` whose runner file entry has no `cloud_environment`,
  an id that does not start with `env_`, and two ids for one account;
- `accounts` on a Codex agent, which uses another plan;
- a name in `accounts` that no runner file names, when the factory has runner files;
- a runner file that names `main` under `accounts`, or two names with one folder;
- `pick = "room"` when no runner file names an account.

With `pick = "room"`, `priory check` also prints, once, that Anthropic's terms do not say whether
this use of two subscriptions is allowed, with a link to this note's section on them.

## Launching a run

The daemon picks the account once, when a run starts a fresh session. It walks the accounts the run
may use, `main` first, then the runner file's order, and takes the first one that:

- **is signed in.** The daemon reads `loggedIn` of `claude auth status --json` for the folder, at
  most once a minute per account. A signed-out account is skipped, and `priory accounts` shows
  `second is signed out; run CLAUDE_CONFIG_DIR=~/.claude-second claude auth login`.
- **has a fresh reading.** An account whose reading is too old is skipped until
  [the probe](../daemon/spend.md#the-probe) reads it again, with its `CLAUDE_CONFIG_DIR`. The probe's
  limits count per account. An account is never picked on a guess.
- **has room under every usage cap.** Each [usage cap](../daemon/spend.md#usage-caps) applies to
  each account's readings on its own, with the account's own ceiling (see [One ceiling
  each](#what-the-person-sees)).

When no account qualifies, the run waits, and the reason names each account: `waits: usage cap:
seven_day holds on every account this run may use: main at 83% of 80%, second at 91% of 90%`. Main
comes first so that the second account is used only once the main one is full, as clauth's chain
does.

A run that stops on `authentication_failed` [blocks as today](../daemon/health.md), and its reason
names the account. With `CLAUDE_CODE_OAUTH_TOKEN` or `ANTHROPIC_API_KEY` in the daemon's
environment, every folder would use that one credential, so the daemon starts no run on an account
other than `main` and says why.

The run starts with `CLAUDE_CONFIG_DIR` set to its account's folder. The run record keeps the
account's name and identity. A run never changes account while it runs: its process holds its
login, and Priory never rewrites a login.

## Resumed, revived and moved tasks

A session's transcript is in `projects/`, which every account shares through its link. Still:

- **A resume** ([`priory resume`](../daemon/desk.md#resume), an answer, a wake, a
  [kept run](../daemon/sessions.md#kept-runs)) runs on the account of the session's first run,
  whatever the keys say now. If that account's cap holds, the task waits. So a session never moves
  between accounts.
- **A new session** of the task, such as the first run of a `review` step after a `build` step,
  picks again.
- **A revive** ([`priory revive`](../daemon/desk.md#revive)) starts a fresh session, so it picks
  again.
- **A move** to another runner ([runner-moves.md](runner-moves.md)) already starts a fresh session.
  The new runner picks among its own folders.

A later slice could let a resume change account, since the shared `projects/` holds the
transcript. The task would then lose:

- the prompt cache, so the first turn costs its whole context again;
- the connectors of the first account, which is why connector runs stay on `main`;
- any cloud session it started, which the other account cannot message or stop.

## What the person sees

- **`priory budget`** shows one block per account, `main` first, each with its caps' ceilings
  today, its readings, their sources, and whether it takes new runs. With `--json`, each block
  carries the account's name.
- **The plan usage meters** in the top bar ([DESIGN.md](../../DESIGN.md#plan-usage)) show one meter
  per account and window. `GET /api/usage` already returns an `accounts` list, so each account
  becomes one entry with a new `name` field.
- **Why a run waits.** The reason names each account it may use, as above. The desk folds the
  waiting tasks under one line per window. While runs start on an account other than `main`, the
  desk says so once: `new runs use second: main is at its seven_day ceiling`.
- **Which account a run used.** `priory runs`, the run's page and its trace name the account. Its
  costs stay in one table, with the account as a column.
- **One ceiling each.** A usage cap's ceiling applies to each account on its own, with the same
  number by default, since a ceiling keeps part of each plan for the person's own sessions. A
  runner file's account entry may set its own, as `{ name = "second", dir = "...", ceiling = {
  seven_day = 95 } }`, like clauth's threshold per account.

## Open choices

1. **The order of the walk.** Main first, then the runner file's order, as above. The other way is
   the account with the most room first, which spreads use but spends the second plan sooner.
   Recommendation: main first.
2. **Agents that may use any account.** `"any"` by default once `pick = "room"`, or `["main"]` by
   default so each agent opts in. Recommendation: `"any"`, since connector agents stay on `main`
   anyway, and cloud agents take only the accounts that name a cloud environment.
3. **`projects/` shared or apart.** Shared, as `clauth start` does, keeps auto memory the same on
   every account. Apart keeps each account's folder whole. Recommendation: shared, once slice 2
   shows Claude Code follows the link.
4. **A resume on another account.** Never, as above, or allowed in a later slice when the session's
   account is full. Recommendation: never for now, since a move under a task's session is the
   closest thing to the swap the request asked to avoid.

## Later slices

Each slice is one pull request, and each one is useful alone. Rolling one back is a revert.

1. **Readings per account.** The runner file's `accounts` key, and `priory accounts`, which lists
   each account, whether it is signed in, and its readings. The probe runs for each account, and
   `priory budget` and `GET /api/usage` show each. No run uses an account other than `main` yet.
   Useful alone: the person sees every plan's windows in one place. Tests: two folders in a
   temporary home, one signed out, each with its own readings.
2. **Folder setup and drift.** `priory accounts add`, its links, and the drift report. It first
   tests with a folder that never signed in which parts Claude Code reads through a link. Tests:
   the refusals, and a link that turned into a file.
3. **The keys and their check.** `[accounts] pick`, the agent key `accounts`, a ceiling per
   account, every refusal of `priory check`, and its terms notice. No launch reads them yet.
   Tests: one per refusal.
4. **Launching on an account.** The launch walks the accounts, sets `CLAUDE_CONFIG_DIR`, mounts the
   folder and its link targets in the sandbox, writes folder trust in that folder, and records the
   account on the run. Caps and the wait reasons count per account. Tests: a run starts on
   `second` while `main` is at its ceiling, waits while both are, skips a signed-out account, and a
   resume keeps its session's account.
5. **The web view.** One meter per account, the desk line, and the account on the run's page.
6. **Cloud runs on another account.** The runner file entry's `cloud_environment`, the pick of
   such an account for a `claude-cloud` run, its `--settings` and `CLAUDE_CONFIG_DIR` on every
   call for the session, and the check of the key. Tests: a cloud run starts on `second` while
   `main` is full, its messages use `second`'s folder across a restart, and it waits for `main`
   without the key.
7. **Connector runs on another account.** The runner file entry's `connectors`, the pick of such an
   account for an agent with `connectors`, the connector check in that account's folder, and the
   skip of an account whose check failed. Tests: a run starts on `second` with the check in its
   folder, a connector missing there leaves the task waiting for `main` without a new lookup, a
   connector found on `main` is asked again on `second`, and the run waits for `main` without the
   key.
