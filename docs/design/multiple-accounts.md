# More than one Claude account on a runner

A runner signs in to one Claude account. When that account's seven-day window fills, every Claude
run waits, even if the person holds a second account. Signing the whole machine in to the other
account by hand loses what belongs to the first: its claude.ai connectors and its cloud
environments. So the unit of a switch is the run, not the machine. Most runs that review, triage or
build need neither connectors nor a cloud environment.

This note designs how a runner names several accounts, which runs may use each one, and what the
person sees. It comes first with what Anthropic's terms say, since that decides how far the design
may go.

Status: designed. No slice is on `main`.

## What Anthropic's terms say

Read on 2027-01-01. No page says that one person may hold two Pro or Max subscriptions and use
both in this way, and no page forbids it either. Moving to a second account because the first one
is full reads close to a sentence of the Usage Policy. So this note plans **no automatic move
between accounts on a full window**. The person picks each run's account, and the daemon never
picks another because one is full.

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

Reading: holding two subscriptions is not forbidden, unattended runs through the unmodified
`claude` binary are allowed in principle, and an automatic move between accounts on a full window
is unclear. Until Anthropic confirms such a move in writing, the daemon does not do it. A run's
account is a choice of the person, set in the factory's files or by a command.

## What Claude Code does

Each fact names its source. Measured on Claude Code 2.1.358, on Linux, with a config folder that
never signed in.

1. `CLAUDE_CONFIG_DIR` moves "your personal settings, session history, plugins, and `.claude.json`
   file" ([claude-directory](https://code.claude.com/docs/en/claude-directory)). The
   [env-vars](https://code.claude.com/docs/en/env-vars) page says "All settings, session history,
   and plugins are stored under this path."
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
   signs a folder in through Anthropic's own flow.
4. `CLAUDE_CODE_OAUTH_TOKEN` "Takes precedence over keychain-stored credentials"
   ([env-vars](https://code.claude.com/docs/en/env-vars)), and a run under it loads no claude.ai
   connector ([mcp](https://code.claude.com/docs/en/mcp#use-mcp-servers-from-claude-ai)). With it
   set, every folder would use that one account.
5. Transcripts are in `<folder>/projects/<project>/<session>.jsonl`
   ([sessions](https://code.claude.com/docs/en/sessions#where-transcripts-are-stored)).
   `claude --resume <id>` searches the current project, then every other project, and also takes a
   path to a `.jsonl` file.
6. Connectors follow the signed-in claude.ai account
   ([mcp](https://code.claude.com/docs/en/mcp#use-mcp-servers-from-claude-ai)).
7. A cloud session is the account's. Teleport needs "the same claude.ai account used in the cloud
   session"
   ([claude-code-on-the-web](https://code.claude.com/docs/en/claude-code-on-the-web#teleport-requirements)),
   and a personal cloud environment belongs to one person
   ([cloud-environments](https://code.claude.com/docs/en/cloud-environments#organization-shared-environments)).
   [diocese.md](diocese.md#sign-in-and-tokens) found that a session cannot get messages from
   another account.
8. A status line command gets `rate_limits.five_hour` and `rate_limits.seven_day` for a Pro, Max or
   Ultra subscriber ([statusline](https://code.claude.com/docs/en/statusline#available-data)).

Could not check:

- Whether `skills/`, `agents/` and `commands/` move with `CLAUDE_CONFIG_DIR`. The pages list
  settings, transcripts, plugins and `.claude.json` only. Slice 2 tests it.
- Whether Claude Code follows a symbolic link for `settings.json`, `CLAUDE.md`, `skills/` or
  `plugins/` in a config folder. Slice 2 tests it before it links anything.
- Whether two `claude` processes on two folders, signed in to two accounts, run at the same time
  without trouble. The docs imply it, through one login per folder, but do not say it.
- Whether `claude --resume` on another account continues a session that started on the first
  account. No page ties a session to an account, and none says it works.
- Whether the windows are counted per account. The help pages speak of "your" limits, so this
  note assumes they are. Readings per account, in slice 1, will show it.

## Naming the accounts

A runner file names its other accounts under `accounts`, each by a name and its config folder:

```toml
# runners/desktop.toml
platform = { os = "linux" }
accounts = { second = "~/.claude-second" }
```

- **The main account** is the folder the daemon runs with today: `$CLAUDE_CONFIG_DIR`, else
  `~/.claude`. It needs no entry, and its name is `main`. A runner file with no `accounts` works
  as today.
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
| Skills, agents, commands | `skills/`, `agents/`, `commands/` | A link to the main folder's, if Claude Code reads them there (not checked) |
| Plugins | `plugins/`, and `enabledPlugins` of the settings | A link to the main folder's `plugins/`. Its `known_marketplaces.json` names absolute paths in the main folder, so a copy would point back there anyway |
| Transcripts and auto memory | `projects/` | Its own, by default. See [Open choices](#open-choices) |
| Folder trust | `projects` of `.claude.json` | Priory writes it in each account's `.claude.json`, as it writes the main one's today |
| Personal MCP servers | `mcpServers` of `.claude.json` | Nothing: a Priory run starts with `--strict-mcp-config` and its own servers, so it reads none |
| The login | `.credentials.json` or the Keychain | The person's own `claude auth login`. Never linked or copied |

`.claude.json` is not linked: it holds the account's `oauthAccount` and the login state.

`priory accounts add NAME DIR` creates the folder, makes the links and adds the runner file's
entry. It refuses a folder that holds a `.credentials.json` or any file it would replace. Then it
prints the login command. `priory accounts` lists each account with its folder, whether it is
signed in, its readings, and each part above that has drifted, such as a `settings.json` that is a
file and no longer a link. Drift is reported and never repaired by itself, since the person may
have meant it.

The [sandbox](../daemon/sandboxes.md) mounts the folder of the run's account, as `own_home` does
today for the main one. It also mounts the target of each link read-only, which `own_home` does not
do yet.

## Which runs may use which account

An agent names the account its runs use, with the agent key `account`:

- `"main"`, the default: the main account only.
- A name, such as `"second"`: that account only. A runner that lacks the name does not claim the
  task's steps of that agent, as a [filter](../reference/runners.md#filters) would refuse them.
- `"chosen"`: the account the person last chose on this runner with `priory accounts use NAME`,
  and the main account until they choose. The choice lasts until the next `priory accounts use`.

A factory can set the default for every agent with `[accounts] default = "chosen"`, and an agent's
own key wins.

Some runs stay on the main account whatever the keys say, because they need what belongs to it:

- **A run whose agent names a connector.** Connectors follow the account, and the main account is
  the one whose connectors [the check](claude-ai-connectors.md) found.
- **A cloud run** (`harness = "claude-cloud"`). Its cloud environment is the account's, and
  following the session later needs the same account.
- **The probe of an account** runs on that account, by definition.

`priory check` refuses:

- `account` other than `"main"` on an agent with `connectors`, or on a `claude-cloud` agent;
- `account` on a Codex agent, which uses another plan;
- a named `account` that no runner file names, when the factory has runner files;
- a runner file that names `main` under `accounts`, or two names with one folder;
- `[accounts] default` when no runner file names an account.

The proposal in the request was that any run other than these may use any account the factory
allows. That would let the daemon pick a second account when the main one is full, which the terms
leave unclear, so this note narrows it to the person's choice.

## Launching a run

At a launch, the daemon resolves the run's account once: the agent's `account`, or the person's
choice for `"chosen"`, or `main` for the runs above. It then treats that account alone:

- **Its caps.** Each [usage cap](../daemon/spend.md#usage-caps) applies to each account's readings
  on its own. A cap that holds on the run's account holds the run, even when another account has
  room. The wait reason names the account: `waits: usage cap: seven_day on second at 83% of its
  ceiling of 80%`.
- **A reading too old.** The daemon probes that account, with the run's `CLAUDE_CONFIG_DIR`, under
  [the probe's](../daemon/spend.md#the-probe) limits, which count per account.
- **An account signed out.** The daemon reads `loggedIn` of `claude auth status --json` for the
  folder, at most once a minute per account. A signed-out account holds its runs with `waits:
  account second is signed out; run CLAUDE_CONFIG_DIR=~/.claude-second claude auth login`. A run
  that stops on `authentication_failed` [blocks as today](../daemon/health.md), and its reason names
  the account.
- **A token in the daemon's environment.** With `CLAUDE_CODE_OAUTH_TOKEN` or `ANTHROPIC_API_KEY`
  set, every folder would use that one credential. The daemon then starts no run on an account
  other than `main`, and says why.

The run starts with `CLAUDE_CONFIG_DIR` set to its account's folder. The run record keeps the
account's name and identity. A run never changes account while it runs, since its process holds
its login.

## Resumed, revived and moved tasks

A session's transcript is in its account's folder, so:

- **A resume** ([`priory resume`](../daemon/desk.md#resume), an answer, a wake, a
  [kept run](../daemon/sessions.md#kept-runs)) runs on the account of the session's first run,
  whatever the agent's key or the person's choice says now. If that account's cap holds, the task
  waits.
- **A new session** of the task, such as the first run of a `review` step after a `build` step,
  resolves the account again. So a `priory accounts use second` takes effect at each task's next
  fresh session.
- **A revive** ([`priory revive`](../daemon/desk.md#revive)) starts a fresh session, so it resolves
  the account again.
- **A move** to another runner ([runner-moves.md](runner-moves.md)) already starts a fresh session.
  The new runner resolves the name on its own folders.

This note never resumes a session on another account. If a later slice did, with the transcript
copied or linked across, the task would lose:

- the prompt cache, so the first turn costs its whole context again;
- the connectors of the first account, which is why connector runs stay on `main`;
- any cloud session it started, which the other account cannot message or stop;
- the auto memory and the transcripts of the first folder, unless `projects/` is shared.

## What the person sees

- **`priory budget`** shows one block per account, `main` first, each with its caps' ceilings
  today, its readings, their sources, and whether they hold new runs. With `--json`, each block
  carries the account's name.
- **The plan usage meters** in the top bar ([DESIGN.md](../../DESIGN.md#plan-usage)) show one meter
  per account and window. `GET /api/usage` already returns an `accounts` list, so each account
  becomes one entry with a new `name` field.
- **Why a run waits.** The reason names the account, as above. The desk folds the waiting tasks
  under the cap's line of that account. When the chosen account's cap holds and another account
  has room, the desk line says so and names the command, such as `second has room: priory
  accounts use second`. It never switches by itself.
- **Which account a run used.** `priory runs`, the run's page and its trace name the account. Its
  costs stay in one table, with the account as a column.
- **One ceiling each.** A usage cap's ceiling applies to each account on its own, with the same
  number by default. A ceiling keeps part of an account's plan for the person's own sessions, and
  each account has its own. An override per account is a later key, not part of this design.

## Open choices

1. **The account of a run.** This note lets the person choose, by agent key or command. The other
   way is the request's proposal: any run without connectors or a cloud environment may use any
   account, and the daemon picks one with room. Recommendation: the person's choice, until
   Anthropic confirms the other in writing.
2. **The desk's suggestion.** Say that another account has room, or say nothing. Recommendation:
   say it, since the person still runs the command.
3. **`projects/` shared or apart.** Linking it keeps auto memory and transcripts in one place, but
   two accounts then write one folder. Recommendation: apart, with the auto memory linked only if
   slice 2 shows it is a folder of its own under `projects/`.
4. **One ceiling each or one for all.** Recommendation: one each, with the same number by default.

## Later slices

Each slice is one pull request, and each one is useful alone. Rolling one back is a revert.

1. **Readings per account.** The runner file's `accounts` key, and `priory accounts`, which lists
   each account, whether it is signed in, and its readings. The probe runs for each account, and
   `priory budget` and `GET /api/usage` show each. No run uses an account other than `main` yet.
   Useful alone: the person sees both windows in one place. Tests: two folders in a temporary home,
   one signed out, each with its own readings.
2. **Folder setup and drift.** `priory accounts add`, its links, and the drift report. It first
   tests with a folder that never signed in which parts Claude Code reads through a link. Tests:
   the refusals, and a link that turned into a file.
3. **The `account` key and its check.** The agent key, `[accounts] default`, and every refusal of
   `priory check`. No launch reads it yet. Tests: one per refusal.
4. **Launching on an account.** The launch resolves the account, sets `CLAUDE_CONFIG_DIR`, mounts
   the folder and its link targets in the sandbox, writes folder trust in that folder, and records
   the account on the run. Caps and the wait reasons count per account. Tests: a run on `second`
   waits while `main` has room, and a resume keeps the session's account.
5. **`priory accounts use` and the desk line.** The person's choice for `"chosen"` agents, kept in
   Priory home as `priory budget set` keeps its ceiling, and the desk line that names it.
6. **The web view.** One meter per account, and the account on the run's page.
