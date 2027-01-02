# `factory.toml`

`factory.toml` names the factory and holds the daemon's settings. Every factory needs one. It can
be `factory.yaml` or `factory.yml` instead, with the same keys.

Schema: [`config/factory.json`](../schemas/config/factory.json). The key tables on this page are
built from it, and the labeled cases tables from their own schemas.

The daemon and `priory serve` follow an edit of this file without a restart. A few keys wait for
one: [reload.md](../daemon/reload.md#what-a-reload-changes) lists them.

## Top-level keys

<!-- keys: top -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `accounts` | table | no | Which Claude account of its runner each run starts on; the daemon's own when unset. |
| `asks` | table | no | What happens to the answer of an ask from outside Priory; answers are only stored when unset. |
| `attention` | table | no | When the daemon tells a person what a trigger's tasks cost them. |
| `auto_answer` | table | no | How the daemon checks the asks it answers by a task's `auto_answer` level; one eligible ask in 10 goes to a person when unset. |
| `autopilot` | table | no | What `priory autopilot` may approve, and the zone of its end; no plan is approved, in the machine's zone, when unset. |
| `bands` | array of strings | no | The bands, highest first; `["blocker", "now", "today", "later"]` when unset. |
| `batch` | table | no | How `priory batch add` plans batches; `priory batch add` is refused when unset. |
| `caps` | table | no | Spend caps in dollars for every task and for each lane by its name, and usage caps in percent of the Claude plan; no cap when unset. |
| `ci_timeout` | duration | no | How long a done gate's checks may stay pending at one head before the daemon ends the gate and asks a person; `"1h"` when unset, and at least `"10m"`. Three times its value bounds their pending time across all heads. |
| `cloud` | table | no | The bounds of cloud runs; 4 cloud runs at once and 10 sessions per task when unset. |
| `command_timeout` | duration | no | How long one `git`, `gh` or `tmux` command may run before Priory kills it; `"5m"` when unset. |
| `consult` | table | no | Who may consult which investigator, and the bounds of one consult; no agent consults when unset. |
| `critic` | string | no | The scorer on `result` that grades a plan no person reads: a `red`, `yellow` or `green` outcome that leads to a model or code step, of a task without `intervention = "plan"`. It can only refuse the plan. Without it, such a plan moves on unread. |
| `daemon` | table | no | Which parts of its passes the daemon skips while they have nothing new to read; each pass runs every part when unset. |
| `decisions` | table | no | A decision model for each decision point that names one; no decision model when unset. |
| `desk` | table | no | How the desk tells a person again about what still waits on them. |
| `gate` | string | no | The project's check, such as its tests: the command `priory gate` runs with `sh -c` in a task's worktree. Without it, no step can name the `gate-passed` proof. |
| `guard` | table | no | Irreversible commands and MCP tools the tool guard denies on top of the built-in ones; the built-in guards alone when unset. |
| `handler` | string | no | The agent whose model reads a stalled run's screen; no handler runs without one. It needs `harness = "claude-code"`. |
| `intake` | table | no | How the intake treats a failing poll; it reports one after 15 minutes when unset. |
| `keep` | table | no | How many kept runs a runner holds, and for how long; 2 kept runs, each for 8 hours, when unset. |
| `kit` | table | no | The kit repository whose skills, instructions and memories every run gets, before the factory's own. |
| `links` | table | no | Autolinks, in order: each key a regex, each value an `https://` URL template whose `$1` names the regex's first group. An entry with a built-in link's regex replaces it; the built-in `#n` link alone when unset. |
| `log` | table | no | Where the event log lives; herdr-bus's file on this machine when unset. |
| `mcp` | table of tables | no | What a person states about each MCP server or connector an investigator names, by its name. |
| `memories` | table | no | The memories repository whose memories every run gets, after the kit's and before the factory's own. |
| `memory` | table | no | How long a gated command waits for memory; no limit when unset. |
| `moves` | table | no | When a task that waits for room moves to a runner that has some; no task moves when unset. A runner file's own `[moves]` replaces it for that machine. Set it only once every machine of the factory runs this release, view-only ones too: an older release refuses the unknown key and so the whole factory. |
| `name` | string | yes | The factory's name. |
| `notify` | table | no | Notifications besides Web Push; no desktop notification when unset. |
| `patterns` | table | no | When a failure pattern shows on the desk, and whether review comments judge steps; from 2 tasks, and no comment verdicts, when unset. |
| `pre_review` | string | no | The judge scorer that reads the lessons kept for an approval step before that step asks a person: a result that repeats one goes back to the agent once, with the lessons. It never approves anything. Without it, an approval ask reaches the desk unreviewed. |
| `preview` | table | no | A person's preview of a task's app; none runs when unset. |
| `private` | table | no | Terms no run may publish to the repositories it lists; no term is private when unset. |
| `queue` | table | no | How the queue orders and holds tasks. |
| `red_base_timeout` | duration | no | How long a done gate may wait for its red base branch to turn green before the daemon ends the gate and asks a person; `"4h"` when unset. |
| `repos` | table of tables | no | Recipes by repository, each key a GitHub `owner/name`: the commands the daemon runs in a task's worktree of that repository, with its cloud opt-in and cloud setup script; no recipe runs when unset. |
| `request` | table | no | The defaults of `priory add` and `POST /api/request`; `priory add` needs `--workflow` when unset. |
| `review` | table | no | What a review in the web view uses; guides written by `haiku` when unset. |
| `runs` | table | no | What the daemon runs when a run starts; no command when unset. |
| `sandboxes` | table of tables | no | Each sandbox, a jail a workflow can turn on with `sandbox` to start its agents in, by its name; no sandbox when unset. |
| `search` | table | no | How tasks are found; keyword search with no summarizer when unset. |
| `secrets` | table of tables | no | Each secret an agent or a step can get, by its name. The factory names the variable that holds it, never its value. No secret when unset. |
| `serve` | table | no | The HTTP server over the factory's state; nothing listens when unset. |
| `sessions` | table | no | How the daemon answers a dialog that holds a run's prompts back; a resume from the summary and a 1 hour hold when unset. |
| `slack` | table | no | The Slack message shortcut; none when unset. |
| `staged` | table | no | The secrets a staged task's irreversible run gets in place of its agent's own credentials; it holds its agent's credentials when unset. |
| `stalled` | duration | no | How long a run goes without a hook event or a change on its pane before it counts as stalled; `"10m"` when unset. A stalled run gets a `stall` report on the desk, with or without `handler`. |
| `sweep` | table | no | How the daemon frees room; the built-in worktree sweep alone when unset. |
| `telemetry` | table | no | Where trace records go; no export when unset. |
| `trust_worktrees` | boolean | no | Priory records Claude Code's, Codex's and direnv's folder trust for the worktrees and clones it creates for the repositories the factory names, so no run stops on a trust dialog. When the worktree has an `.envrc` that passes the check against the commit the task started from or the default branch, and `direnv` is installed, the run starts in its environment. False when unset: a person trusts each folder by hand. |
| `upgrade` | table | no | The daemon installs newer releases by itself; nothing is looked up or installed when unset. |
| `webhooks` | table | no | The signed webhooks the server takes, which need `[serve]`; no webhook is taken when unset. |
| `writing` | string | no | A writing guide, as a path relative to the factory folder. Priory appends its text to the system prompt of every agent it starts; agents get only their own prompt when unset. `priory check` refuses a missing file and warns past 4096 bytes. |
<!-- /keys -->

The sections below give the keys of [`[sweep]`](#sweep), [`[intake]`](#intake), [`[memory]`](#memory), [`[search]`](#search), [`[review]`](#review), [`[log]`](#log), [`[telemetry]`](#telemetry), [`[notify]`](#notify), [`[sessions]`](#sessions), [`[serve]`](#serve), [`[webhooks.github]`](#webhooksgithub), [`[webhooks.linear]`](#webhookslinear), [`[webhooks.sentry]`](#webhookssentry), [`[webhooks.honeycomb]`](#webhookshoneycomb), [`[webhooks.intercom]`](#webhooksintercom), [`[webhooks.cloudwatch]`](#webhookscloudwatch), [`[webhooks.figma]`](#webhooksfigma), [`[slack.shortcut]`](#slackshortcut), [`[asks]`](#asks), [`[runs]`](#runs), [`[keep]`](#keep), [`[auto_answer]`](#auto_answer), [`[autopilot]`](#autopilot), [`[links]`](#links), [`[request]`](#request), [`[batch]`](#batch), [`[caps]`](#caps), [`[cloud]`](#cloud), [`[decisions.triage]`](#decisionstriage), [`[consult]`](#consult), [`[mcp.<name>]`](#mcpname), [`[guard]`](#guard), [`[private]`](#private), [`[sandboxes.<name>]`](#sandboxesname), [`[secrets.<name>]`](#secretsname), [`[staged]`](#staged), [`[patterns]`](#patterns), [`[upgrade]`](#upgrade) and [`[repos]`](#repos).

More on each key:

- `bands`: [runs.md](../daemon/runs.md)
- `handler`: [health.md](../daemon/health.md)
- `stalled`: [health.md](../daemon/health.md#stalls-and-the-handler)
- `ci_timeout`: [waits.md](../daemon/waits.md#checks-that-stay-pending)
- `red_base_timeout`: [waits.md](../daemon/waits.md#a-red-base-branch)
- `command_timeout`: [home.md](../daemon/home.md)
- `gate`: [tools.md](../daemon/tools.md#proofs)
- `critic`: [scorer](scorers.md), [score.md](../daemon/score.md#gates)
- `pre_review`: [scorer](scorers.md), [score.md](../daemon/score.md#pre-review)
- `writing`: [writing.md](../daemon/writing.md)
- `trust_worktrees`: [sessions.md](../daemon/sessions.md#trusting-the-worktrees-and-the-clone)

A duration is a whole number followed by `s`, `m`, `h` or `d`, such as `"90s"`, `"15m"`, `"2h"` or `"7d"`.

## `[queue]`

See [runs.md](../daemon/runs.md#overlapping-files) for how the overlap hold works,
[room.md](../daemon/room.md#urgent-wakes) for how `preempt` stops a run,
[runs.md](../daemon/runs.md#aging) for how `age` moves a waiting task up,
[room.md](../daemon/room.md#jams) for how `jam_after` and `jam_agent` signal a jammed queue,
[runs.md](../daemon/runs.md#turns-between-lanes) for how `fair` orders a band, and
[runs.md](../daemon/runs.md#review-limit) for how `review_limit` holds new starts and when
`review_limit_notice` shows it on the desk. A lane's cap on
running tasks, and the hours it holds in, live in [`lanes.toml`](lanes.md#lane-keys). The pools a
picker fills an idle queue from, and the zones that set how each picked task runs, live in
[`keep-busy.toml`](keep-busy.md).

<!-- keys: Queue -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `age` | duration | no | How long a task waits in the queue for each band it moves up in start order, up to the highest band not in `preempt`; no task moves when unset. |
| `fair` | `lane` or `trigger` | no | `lane` or `trigger`: what the queue takes turns between inside a band, among the tasks no person ordered; oldest first when unset. A lane's `weight` counts only under `lane`. |
| `jam_after` | duration | no | How long the head of the queue waits for room, for any cause, before the queue is jammed: the desk shows a `jam` alarm and a push goes out; 30 minutes when unset. |
| `jam_agent` | string | no | The agent of the built-in `jam` workflow, which a jam starts once to decide what to do; no agent starts without one. |
| `overlap` | boolean | no | Whether a task waits for an earlier active task whose branch changes the same files; true when unset. A workflow's own `overlap` key turns the check off for that workflow's tasks only. |
| `overlap_ignore` | array of strings | no | Path globs of files that never count toward an overlap, such as a lockfile a rebase regenerates; none when unset. A glob that matches every file, such as `**` or `**/*`, or globs that do so together, such as `*` and `*/**`, are refused: set `overlap = false` instead. `*` matches root files only and is accepted. |
| `preempt` | array of strings | no | The bands whose task at the head of the queue, waiting for memory or disk, may stop runs of a lower band at the end of their turn; none when unset. |
| `review_limit` | integer, at least 1 | no | How many pull requests of a lane, or of a batch, may wait for a person before its new tasks wait to start; no limit when unset. A lane's own `review_limit` replaces it for that lane. A task of the first band never waits. |
| `review_limit_notice` | duration | no | How long a lane's or a batch's count stays at its review limit before the desk shows a `review` row; one day when unset. |
<!-- /keys -->

More on each key:

- `overlap`: [`overlap`](workflows.md)
- `overlap_ignore`: [path globs](memories.md#path-globs)
- `review_limit`: [`review_limit`](lanes.md#lane-keys)
- `review_limit_notice`: [runs.md](../daemon/runs.md#a-limit-held-too-long)
- `fair`: [`weight`](lanes.md#lane-keys)

## `[patterns]`

See [patterns.md](../daemon/patterns.md) for what a failure pattern is. The daemon records the key
in the state when it starts and on each reload, so the desk and `priory patterns` read it.

<!-- keys: Patterns -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `comments` | boolean | no | A person's review comment that says a task's work was wrong labels the step that wrote it `commented-wrong`, which `find`, `priory draw --since` and `priory improve evidence` read; false when unset: comments judge no step. |
| `least` | integer, at least 2 | no | The fewest tasks an open pattern holds before the desk and `priory patterns` show it; 2 when unset. One task is already its own `failed` or `blocked` row, so `priory check` refuses 0 and 1. |
<!-- /keys -->

## `[accounts]`

Which Claude account of its runner each run starts on. See
[spend.md](../daemon/spend.md#picking-an-account-with-room), and the runner file's
[`accounts`](runners.md#accounts).

<!-- keys: Accounts -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `pick` | `main` or `room` | no | `main`: every run uses the daemon's own account, whatever the runner files name. `room`: a run that starts a new session takes the first account it may use that is signed in, has a fresh reading and has room under every usage cap: `main` first, then the runner file's order. `main` when unset. Anthropic's terms do not say whether this use of several subscriptions is allowed, so `priory check` prints a notice while it is `room`. |
<!-- /keys -->

`priory check` refuses `pick = "room"` when no runner file names an account, and prints a notice
on Anthropic's terms whenever it is `room`.

## `[cloud]`

See [cloud.md](../daemon/cloud.md) for what a cloud run is.

<!-- keys: Cloud -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `gateway` | boolean | no | Whether each cloud run gets a run grant and reaches `ask`, `wait` and `result` through the diocese's gateway, and a cloud step may route any outcome. False when unset: a cloud run reports by its branch push only. The repository's `.mcp.json` declares the server, and the cloud environment holds `PRIORY_CLOUD_KEY`. |
| `gateway_url` | string | no | The gateway's public MCP endpoint, such as `https://diocese.example/mcp`, which each cloud session connects to with the cloud key, and the `url` of the repository's `priory` server: `https://`, or `http://` to a loopback host only. None when unset; `gateway = true` needs it. |
| `max` | integer, at least 1 | no | How many cloud runs a runner has at once, 4 when unset. Past it, a task waits to start one. |
| `sessions` | integer, at least 1 | no | How many cloud sessions one task may start, 10 when unset. Past it, the task blocks. |
<!-- /keys -->

See [How to run a step in the cloud](../running-a-step-in-the-cloud.md#4-reach-the-gateway) and [cloud.md](../daemon/cloud.md#through-the-gateway) for `gateway`.

## `[intake]`

See [desk.md](../daemon/desk.md#intake-banner) for the report and the banner a failing poll gives.

<!-- keys: IntakeSettings -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `alarm_after` | duration | no | How long a source's polls fail before the intake posts its `intake` report, which the desk ranks as an alarm and Web Push sends; 15 minutes when unset. Until then, the desk shows only the banner `the intake on <host> retries <source> ...`. A source that cannot start reports at once. |
| `github_login` | string | no | The GitHub login the runners' `gh` posts as. A comment or review by it is `own`, and one that also holds the agent marker starts no feedback task. When set, the intake never asks `gh` for its login; when unset, it takes the login of its own `gh`, from `gh api user`. Set it when the intake reads GitHub as a GitHub App, whose login is its bot. `priory check` refuses a value that is not a GitHub login. |
| `github_tokens` | table | no | The environment variable that holds the GitHub token of each repository owner, such as `{ acme = "GH_TOKEN_ACME" }`. Every `gh` call the intake makes for a repository of a listed owner runs with `GH_TOKEN` set from that variable, and no other token. On a `GH_HOST` other than github.com or a `*.ghe.com` host, it gets `GH_ENTERPRISE_TOKEN` too, which is the only one `gh` reads there. A variable whose value starts with `@` names a file that holds the token. The intake reads the variable or file at each call. An owner not listed uses `GH_TOKEN`, except in a repository that a review request trigger's `repos` lists, which uses that trigger's entry. An intake with no token of its own reads a public repository of an owner not listed with the first listed owner's token, for reads on github.com only. A review request search runs with its trigger's entry. `priory check` refuses a key that is not a GitHub owner, two keys that differ only in case, a value that is not a variable name, and a value that `gh` reads for every call (`GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN` or `GITHUB_ENTERPRISE_TOKEN`), and warns when the variable is unset. Every call uses `GH_TOKEN` when unset. |
| `host` | string | no | The host name of the one machine that runs `priory intake`, such as the diocese's. On any other machine, `priory intake` refuses to start and `priory check` skips the `github_tokens` warning, since that machine needs no token. When unset, the intake runs on any machine. `priory check` refuses a value that is not a host name. Set it only once every machine of the factory runs 1.3.26 or later: an older release refuses the unknown key and so the whole factory. |
| `linear_blocker_closes` | `closed` or `released` | no | When a Linear blocker stops blocking; `closed` when unset. `closed`: once its issue is completed or canceled. `released`: a canceled issue at once, a completed one only once one of its releases reaches a stage of type `completed`; a completed issue in no release stays open. `released` also polls Linear for releases that complete. Set it only once every machine of the factory runs 1.3.47 or later: an older release refuses the unknown key and so the whole factory. |
| `pre_scripts` | integer, at least 1 | no | How many `pre` scripts the intake, and apart from it the server, run at once; 4 when unset. One trigger runs one script at a time, in the order of its events. Set it only once every machine of the factory runs 1.3.56 or later: an older release refuses the unknown key and so the whole factory. |
<!-- /keys -->

More on each key:

- `github_tokens`: [github-polling.md](../intake/github-polling.md#tokens), [review-requests.md](../intake/review-requests.md#token)
- `host`: [desk.md](../daemon/desk.md#intake-banner)
- `linear_blocker_closes`: [linear.md](../intake/linear.md#blockers)
- `pre_scripts`: [pre.md](../intake/pre.md#scripts-at-once)

## `[memory]`

See [room.md](../daemon/room.md#giving-up) for what the command does at the limit.
A runner file's `memory` table sets the same key for its machine (see [runners.md](runners.md)).

<!-- keys: MemoryGate -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `give_up_after` | duration | no | How long `priory memory acquire` without `--timeout` waits for its grant before it exits 75 and says to run the command on CI, below 1 hour; it waits until `--timeout` when unset. Set it when your repositories' CI runs the gated commands. |
<!-- /keys -->

## `[sweep]`

See [sweep.md](../daemon/sweep.md) for what the sweep removes and when the sweeper starts.

<!-- keys: Sweep -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `after` | duration | no | How long the queue stays stalled after its scripts ran before the sweeper starts; 30 minutes when unset. |
| `agent` | string | no | The agent of the built-in `sweep` workflow; no sweeper starts without one. |
| `every` | duration | no | How often the built-in worktree sweep runs; every 10 minutes when unset. |
| `reclaim` | size | no | The free disk under which the sweep deletes idle tasks' build output; 20 % of the disk, at most 40 GB, when unset. Below the room's disk floor, the floor applies. |
| `repo` | string | no | The repository the sweeper works in and files its issue on, a GitHub `owner/name`; `maxence-lefebvre/priory` when unset. |
| `scripts` | array of tables | no | Scripts run when the resource they name stalls the queue, on a schedule, or both; none when unset. |
<!-- /keys -->

See [sweep.md](../daemon/sweep.md#reclaiming-build-output) for `reclaim`.

Each entry of `scripts`:

<!-- keys: Script -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `every` | duration | no | How often the script runs, counted from its last start, a stall's run included: at least `"10s"` and at most `"36500d"`. It runs only when `when` stalls the queue when unset. |
| `run` | string | yes | A shell command, run by `sh -c` in `PRIORY_HOME`. |
| `timeout` | duration | no | How long it may run before Priory kills it; 5 minutes when unset. |
| `when` | `memory`, `disk` or `cpu` | no | The resource whose shortage runs the script; it runs only on its `every` when unset. A script needs `when`, `every` or both. |
<!-- /keys -->

## `[repos]`

Each key is a GitHub `owner/name`, and its table holds that repository's recipes. Every key is
optional. See [Recipes](../daemon/runs.md#recipes) for when each runs and what a failure does.

<!-- keys: Repo -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `base_checks` | table | no | Which checks of the trunk, the branch under a pull request's base that no open pull request heads, stand for which pull request checks: each key is a trunk check, and its list the pull request checks that fail when it fails. A red base branch then holds a pull request's gate on those checks, whatever their error lines. `priory check` refuses an empty list. Checks compare by name when unset. |
| `build` | array of strings | no | The folders, relative to the worktree, that a build regenerates; `["target"]` in a worktree with a `Cargo.toml` when unset, else none. The sweep deletes them in idle worktrees when disk runs low, except a folder that holds a tracked file, a mount or a git repository. `[]` opts the repository out. `priory check` refuses an empty or absolute path, or one with `.` or `..`. |
| `cloud` | boolean | no | Whether a task of the repository may start Claude cloud sessions, which push its branch to GitHub before a person approves `open-pr`; false when unset. Without it, such a task blocks. |
| `cloud_setup` | string | no | A script in the repository that installs what its checks need in a Claude cloud session. `priory cloud setup-script` copies it, from the default branch of Priory's clone, into the cloud environment's setup script. It holds no secret: anyone who uses the environment can read it. |
| `resume` | table | no | Runs after the daemon adds back the worktree a retirement removed, before its agent starts. A failure blocks the task. Nothing runs when unset. |
| `setup` | table | no | Runs after the daemon adds a task's new worktree, before its agent starts. A failure blocks the task. Nothing runs when unset. |
| `teardown` | table | no | Runs before the sweep or a retirement removes the worktree. A failure keeps the worktree. Nothing runs when unset. |
<!-- /keys -->

More on each key:

- `base_checks`: [waits.md](../daemon/waits.md#a-red-base-branch)
- `build`: [sweep.md](../daemon/sweep.md#reclaiming-build-output)
- `cloud`: [cloud.md](../daemon/cloud.md#secrets)
- `cloud_setup`: [cloud.md](../daemon/cloud.md#instructions-and-skills)

Each recipe, `setup`, `resume` or `teardown`, is a table with exactly one of `argv` and `shell`:

<!-- keys: Recipe -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `argv` | array of strings | no | The program and its arguments. Priory execs them as they are, with no shell. A recipe needs one of `argv` and `shell`. |
| `shell` | string | no | A shell command, run with `sh -c`, in place of `argv`. |
| `timeout` | duration | no | How long it may run before Priory kills it with its process group; `command_timeout` when unset. |
<!-- /keys -->

```toml
[repos."owner/name"]
setup = { argv = ["npm", "ci"], timeout = "15m" }
resume = { argv = ["npm", "ci", "--prefer-offline"] }
teardown = { shell = "docker compose down --remove-orphans" }
```

`base_checks` maps a check of the trunk, or of another branch under a pull request's base, to the
pull request checks that fail when it fails. Use it when the trunk's workflows name their jobs
differently from the pull request's. Here a red `install` on the trunk holds a pull request whose
`ci` and `e2e` fail:

```toml
[repos."owner/name"]
base_checks = { install = ["ci", "e2e"] }
```

A mapped check hides the pull request's own failure of those checks while the trunk's check is red,
for at most `red_base_timeout` (see the known limits in
[waits.md](../daemon/waits.md#a-red-base-branch)).

Priory 1.3.162 and older refuse a factory with `base_checks` as an unknown key. Upgrade every
machine that loads the factory before you add it.

## `[kit]`

A kit repository whose skills, instructions and memories every run gets, before the factory's own.
See [skills.md](../daemon/skills.md#a-kit-repository) for when each runner fetches it.

<!-- keys: Kit -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `every` | duration | no | How often a runner fetches the ref again; every 5 minutes when unset. |
| `index` | string | no | Without `[memories]`: the index file of the memories that each `open-memories-pr` pull request writes, for an interactive session to import; none when unset. |
| `instructions` | string | no | The instructions file inside the repository; `instructions.md` when unset. |
| `memories` | string | no | The memories folder inside the repository; `memories` when unset. |
| `ref` | string | no | The branch, tag or commit to fetch; the repository's default branch when unset. |
| `repo` | string | yes | The repository, as `git fetch` takes it: a URL, or a path, which a relative one takes from the factory folder. |
| `skills` | string | no | The skills folder inside the repository; `skills` when unset. |
<!-- /keys -->

A missing folder or file gives nothing. Each path is relative and stays inside the repository. A
runner checks out only the `skills`, `instructions` and `memories` paths. An `index` inside the
memories folder must be named `MEMORY.md`, the one file that folder skips. An `index` must not be
the `instructions` file or sit under the `skills` folder, since runs read both. `priory check`
refuses `[kit]` `index` beside `[memories]`, where the pull request goes.

Without `[memories]`, an `open-memories-pr` code step writes accepted memories to the `memories`
folder, on a branch based on `ref`, and opens a pull request onto it (see
[skills.md](../daemon/skills.md#accepted-memories-move-into-the-kit)).

## `[memories]`

A memories repository whose memories every run gets, after the kit's and before the factory's own.
It keeps memories apart from the kit's skills, so their frequent commits stay out of the skills'
history. See [skills.md](../daemon/skills.md#a-memories-repository).

<!-- keys: MemoriesRepo -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `every` | duration | no | How often a runner fetches the ref again; every 5 minutes when unset. |
| `index` | string | no | The index file of the memories that each `open-memories-pr` pull request writes, for an interactive session to import; none when unset. |
| `path` | string | no | The memories folder inside the repository; `memories` when unset. |
| `ref` | string | no | The branch, tag or commit to fetch; the repository's default branch when unset. |
| `repo` | string | yes | The repository, as `git fetch` takes it: a URL, or a path, which a relative one takes from the factory folder. |
<!-- /keys -->

A missing folder gives nothing. Each path is relative and stays inside the repository. A runner
checks out only `path`. An `index` inside the memories folder must be named `MEMORY.md`. When `repo`
is the kit's, an `index` must not be the kit's `instructions` file or sit under its `skills` folder. The kit's own
`memories` folder still counts.

With `[memories]`, an `open-memories-pr` code step writes accepted memories to `path` in this
repository, on a branch based on `ref`, and opens a pull request onto it, in place of the kit.

## `[search]`

See [search.md](../daemon/search.md).

<!-- keys: Search -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `command` | string | no | A command that reads text on stdin and prints a JSON array of floats, instead of `model`. |
| `embeddings` | boolean | no | Whether search compares embeddings of TL;DRs as well as keywords; false when unset. |
| `model` | string | no | The embedding model Priory runs in process, a Hugging Face repository; `sentence-transformers/all-MiniLM-L6-v2` when unset. |
| `tldr` | string | no | The agent whose model writes a new task's TL;DR; no summarizer runs without one. It needs `harness = "claude-code"`. |
<!-- /keys -->

## `[review]`

See [guides.md](../daemon/guides.md).

<!-- keys: Review -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `guide` | string | no | The agent whose `model` and `effort` write a pull request's review guide; `haiku` with the harness's default effort when unset. It needs `harness = "claude-code"`. Its other keys are unused: the run has no tools, no MCP server and no secret. |
<!-- /keys -->

## `[log]`

Where the intake publishes its events and the daemon reads them. See
[routing.md](../daemon/routing.md) and
[ADR 0002](../adr/0002-a-factory-chooses-herdr-bus-or-postgres-for-its-event-log.md).

<!-- keys: EventLog -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `backend` | `herdr-bus` or `postgres` | no | The store; `herdr-bus` when unset. `herdr-bus` is the SQLite file `HERDR_BUS_DB` names. `postgres` is a database several machines share, and needs a `priory` built with `--features postgres`. |
| `task_details` | boolean | no | Whether a page of another runner's task reads that task's prompts, scores, compactions and costs from its runner over the log, while a person has the page open; false when unset. A runner answers only when its own factory sets it. An older release refuses a factory that sets it, so set it once every machine runs this one. |
| `task_screens` | boolean | no | Whether a page of another runner's task shows that runner's live screen, read over the log with its secrets hidden as `[serve] terminal = "watch"` hides them, while a person has the page open; false when unset. The log keeps each screen it carries. An older release refuses a factory that sets it, so set it once every machine runs this one. |
| `timeout` | duration | no | How long one Postgres call may wait on the database before the log counts as unreachable; 10 seconds when unset. |
| `url_env` | string | no | The environment variable that holds the Postgres connection string, a libpq URL such as `postgresql://user:password@host/db`; `PRIORY_LOG_URL` when unset. The file never holds the string itself. |
<!-- /keys -->

See [runners.md](../daemon/runners.md#a-runner-cut-off-from-the-log) for `timeout`.

Priory creates the tables `priory_log_messages` and `priory_log_cursors` on first connect. It uses
TLS when the server offers it and the machine's root certificates trust it; add `sslmode=require`
to the URL to refuse a plain connection.

Each daemon holds two connections to a Postgres log: one for its calls, and one that listens on the
channel `priory_log`, which every publish notifies. Count both against the server's
`max_connections`, 100 by default, with one more for each intake and `priory serve`. Every
factory on the database shares the channel, so a publish in another schema starts one extra pass.
A pooler in transaction mode drops the notices: the daemon then reads the log each second, as
[overview.md](../daemon/overview.md) says.

A client whose environment sets `PRIORY_LOG_RESTRICTED=1` skips creating the tables, since a
restricted role may not create them. Set it for a process that connects as the intake's role.

### The intake's role

`priory log intake-role ROLE` prints the SQL that gives the intake a role of its own, such as on
the diocese, where the intake runs apart from the runners.

| The role may | What it allows |
| ------------ | -------------- |
| Read | every message and cursor |
| Publish | the source events, `factory.*` messages and `priory.task.requested.cli`. Never an answer, claim, give, hold, alive message or other `priory.*` message |
| Move the cursor of | `priory.intake` only |
| Insert into | the `output`, `id`, `published` and `message` columns, never `seq` |
| Hold | at most 3 connections at once: the poll's, the one its `pre` scripts publish on in turn, and one spare for a restart |

The SQL turns on row security on both tables, adds a policy that leaves every other role's access
as it was, and adds restrictive policies for `ROLE`. The tables' owner skips row security. Running it again
on a role an older version made takes away its table-wide `INSERT`, and lets it publish the message
types added since, such as `factory.intake.debounced`. Rerun it after each upgrade: a role made by
an older version refuses a newer type, and the intake stops with an error that names this command.
Rerun it before an upgrade that adds `github.pull_request.conflicted` and
`github.pull_request.conflict_ended`. A role that refuses those two does not stop the intake: it
goes on without them, prints a line that names this command once per type, and no gate wakes its
worker on a conflict (see [pull-requests.md](../intake/pull-requests.md#merge-conflicts)).
The same holds for `github.pull_request.draft_state`: without it, a runbook reads a draft as ready
(see [pull-requests.md](../intake/pull-requests.md#drafts)).
The processes that connect as the tables' owner, such as a hub's, need no change.

On Postgres, `timeout` bounds the connect, sets the server's `statement_timeout` and
`idle_in_transaction_session_timeout`, and sets `tcp_user_timeout` on the socket. A session whose
link hangs mid-publish ends after `timeout`, and frees the publish lock for the other runners. TCP keepalives probe a quiet connection after 10 seconds, every
10 seconds, 3 times. A call that gets no answer within `timeout`, such as over an ssh tunnel that
hangs, is given up on.

## `[upgrade]`

The releases the daemon installs by itself, and when. See [upgrades.md](../daemon/upgrades.md) for
how, and [How to upgrade Priory automatically](../upgrading-automatically.md) to turn it on.

<!-- keys: Upgrade -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `channel` | `patch` or `minor` | yes | `patch` takes releases of the running major and minor version; `minor` takes releases of the running major version. Neither takes a pre-release or an older version. |
| `every` | duration | no | How often the daemon looks for a release; every hour when unset, and at least 10 minutes. |
| `not_during` | table | no | When the daemon never upgrades, such as working hours; it may at any time when unset. |
| `units` | array of strings | no | The systemd user units of the daemon and the intake, in that order; `["priory-daemon.service", "priory-intake.service"]` when unset. |
<!-- /keys -->

### `[upgrade.not_during]`

<!-- keys: Quiet -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `days` | array of `mon`, `tue`, `wed`, `thu`, `fri`, `sat` or `sun` values | no | The weekdays it starts on, from `mon` to `sun`; every day when unset. |
| `from` | `HH:MM` | yes | When it starts, `HH:MM`. |
| `timezone` | string | no | The IANA zone of the hours, such as `Europe/Paris`; the machine's own when unset. |
| `until` | `HH:MM` | yes | When it ends, `HH:MM`; the next day when it is not after `from`. |
<!-- /keys -->

## `[telemetry]`

See [trace.md](../daemon/trace.md), [metrics.md](../daemon/metrics.md) and, for backends, [How to send traces to an OpenTelemetry backend](../sending-traces-to-opentelemetry.md) and [How to send metrics to an OpenTelemetry backend](../sending-metrics.md).

<!-- keys: Telemetry -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `headers_env` | string | no | The environment variable that holds the headers each request carries, such as an API key, as `key1=value1,key2=value2` with URL-encoded values; no headers when unset. Never the headers themselves. The daemon refuses to start when it is unset, empty or malformed. `priory check` refuses a value that is not a variable name. No run, hook, `.envrc` or command the daemon starts gets the variable, even under its standard name. An agent gets it only through a secret it names whose `env` and `as` both name the variable. Screens hide its value. |
| `metrics` | array of `process`, `log`, `runs`, `intake`, `work` or `room` values | no | The metric groups each process sends to the endpoint's `/v1/metrics`: `process`, `log`, `runs`, `intake`, `work` and `room`. None when unset: no metric is sent. `PRIORY_METRICS` replaces it for one process. |
| `metrics_cap` | integer, at least 1 | no | The data points a process sends per minute at most, over a rolling minute, at least 1; 1000 when unset. |
| `metrics_every` | duration | no | How often a process samples its groups and sends one request, at least 10s; 60s when unset. |
| `otlp` | string | yes | The OTLP/HTTP base URL, such as `http://127.0.0.1:4318`; spans go to its `/v1/traces`. |
<!-- /keys -->

See [secrets.md](../daemon/secrets.md#the-factorys-own-secrets) for `headers_env` and [the metrics reference](metrics.md) and [metrics.md](../daemon/metrics.md) for `metrics`.

## `[notify]`

See [serve.md](../daemon/serve.md#desktop-notifications).

<!-- keys: Notify -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `desktop` | boolean | no | Whether the daemon runs `notify-send` with the title of each new next item on the desk that is an ask or an alarm; false when unset. |
<!-- /keys -->

## `[desk]`

See [serve.md](../daemon/serve.md#repeats).

<!-- keys: Desk -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `repeat` | duration | no | How long an unacknowledged alarm waits before it notifies again, each time, and an unacknowledged ask before its one repeat; 30 minutes when unset, and at least 1 minute. |
<!-- /keys -->

## `[daemon]`

See [overview.md](../daemon/overview.md#quiet-parts-of-a-pass).

<!-- keys: Daemon -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `skip_quiet` | boolean | no | Whether a pass skips each part, such as the repeats of the desk's items, while no table it read changed since it last ran and its next due time has not come. Every 30 seconds a pass runs every part, and logs each one that found work the passes before it skipped. False when unset. |
<!-- /keys -->

## `[sessions]`

See [outbox.md](../daemon/outbox.md#dialogs-the-daemon-answers).

<!-- keys: Sessions -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `dialog_timeout` | duration | no | How long a dialog may hold a run's prompts back before the daemon ends the run and blocks its task; `"1h"` when unset. |
| `resume` | `summary` or `full` | no | How Claude Code resumes a session it offers to resume from a summary: from the summary, or the full session as it was; `summary` when unset. |
<!-- /keys -->

## `[attention]`

See [trace.md](../daemon/trace.md#attention-notices).

<!-- keys: Attention -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `notice` | number, 0.0 to 1.0 | no | The share of the week's person-minutes past which the tasks of one trigger that should have been no-ops post one `attention` report, once per trigger and week, such as `0.1`; no report when unset. |
| `notice_minutes` | number, at least 0.0 | no | The person-minutes the week must total before a notice posts, so a quiet start of the week does not use it up; 60 when unset. |
<!-- /keys -->

## `[serve]`

See [serve.md](../daemon/serve.md) for what the server does, and [serve.md](serve.md) for its
endpoints. With no `[serve]` table, nothing listens.

<!-- keys: Serve -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `extension_origins` | array of strings | no | The browser extensions whose pages may write, each an exact origin: `chrome-extension://` and the extension's 32-letter id, such as the GitHub extension's. They still send the token. `priory check` refuses any other value. None when unset. |
| `listen` | string | no | The IP address and port to listen on, a loopback address unless `public` is set; `127.0.0.1:7340` when unset. A host name is refused. |
| `public` | boolean | no | Whether `listen` may be an address beyond this machine; false when unset. |
| `redact_env` | array of strings | no | More environment variables whose values the screen hides, besides the token and the factory's other secrets; none when unset. Evidence is also searched for their values. |
| `terminal` | `watch`, `off` or `type` | no | What a token holder may do with a run's terminal; `watch` when unset. `watch` serves its screen, with known secrets hidden, at `/api/runs/{id}/screen`; `type` also lets a token holder take its keyboard and type into it, past the tool guard; `off` serves none. |
| `token_env` | string | no | The environment variable that holds the token clients send, never the token itself; `PRIORY_TOKEN` when unset. |
| `url` | string | no | The address a person opens the server at, `http://` or `https://` and a host, such as `https://runner.example.ts.net:7340`. The Evidence section of a pull request body links each item to the task page under it; without it, the section holds captions alone. `priory check` refuses another shape with `` `[serve] url` "<url>" is not an address: write it as https://host:port ``. |
| `web` | boolean | no | Whether to serve the web view's files as well as `/api`; true when unset. `false` serves only `/api`. |
<!-- /keys -->

More on each key:

- `extension_origins`: [GitHub extension](../adapters/github.md)
- `terminal`: [`/api/runs/{id}/screen`](serve.md#run-screen), [keyboard](serve-writes.md#keyboard)
- `redact_env`: [evidence.md](../daemon/evidence.md#never-secrets)

The screen is redacted on a best effort basis: whoever holds the token may read what an agent's
screen shows. See [serve.md](../daemon/serve.md#a-runs-screen) for what it hides.

`public = true` exposes the factory's state to the network the address reaches. Whether a machine
may do that is the factory owner's choice, per machine. The server speaks plain HTTP, with no TLS.

## `[preview]`

See [previews.md](../daemon/previews.md) for what a preview does, and
[How to preview a task's app](../previewing-a-task.md) to set one up. With no `[preview]` table,
`priory preview` refuses and nothing listens.

<!-- keys: Preview -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `command` | string | yes | The factory's command that starts the app, relative to the factory folder. It must be an executable file inside the folder. It runs in the task's worktree and serves the app on loopback, on the port `PORT` names. |
| `listen` | string | yes | The IP address and port the preview listens on: a loopback address, or a tailnet one in 100.64.0.0/10 or fd7a:115c:a1e0::/48, never `[serve] listen`. A host name and port 0 are refused. |
| `secrets` | array of strings | no | The secrets of `factory.toml` that the command gets, by name, each under its `as` variable. None when unset. |
<!-- /keys -->

`priory check` refuses a `listen` that is neither loopback nor tailnet, one with port 0, and one
that shares its port with `[serve] listen`, since the app would then share the web view's origin, and a
`secrets` name that `factory.toml` does not declare.
It refuses a `command` as it refuses a step's `record` command.

## `[webhooks.github]`

See [webhooks.md](../intake/webhooks.md) for what a delivery publishes, and [serve-writes.md](serve-writes.md#post-hooksgithub)
for the endpoint. With this table, the server takes GitHub deliveries at `POST /hooks/github`.

<!-- keys: GithubWebhook -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `secret_env` | string | no | The environment variable that holds the webhook's secret, never the secret itself; `PRIORY_GITHUB_WEBHOOK_SECRET` when unset. |
<!-- /keys -->

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.linear]`

See [webhooks.md](../intake/webhooks.md#linear) for what a delivery publishes, and
[serve-writes.md](serve-writes.md#post-hookslinear) for the endpoint. With this table, the server takes Linear
deliveries at `POST /hooks/linear`.

<!-- keys: LinearWebhook -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `secret_env` | string | no | The environment variable that holds the webhook's signing secret, never the secret itself; `PRIORY_LINEAR_WEBHOOK_SECRET` when unset. |
<!-- /keys -->

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.sentry]`

See [sentry.md](../intake/sentry.md) for what a delivery publishes, and
[serve-writes.md](serve-writes.md#post-hookssentry) for the endpoint. With this table, the server takes Sentry
deliveries at `POST /hooks/sentry`. A [`sentry` trigger](triggers.md#sentry) needs it.

<!-- keys: SentryWebhook -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `secret_env` | string | no | The environment variable that holds the Sentry integration's Client Secret, never the secret itself; `SENTRY_CLIENT_SECRET` when unset. |
<!-- /keys -->

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.cloudwatch]`

See [cloudwatch.md](../intake/cloudwatch.md) for what a delivery publishes and how to set up
EventBridge, and [serve-writes.md](serve-writes.md#post-hookscloudwatch) for the endpoint. With this table, the
server takes CloudWatch alarm state changes from an EventBridge API destination at
`POST /hooks/cloudwatch`. A [`cloudwatch` trigger](triggers.md#cloudwatch) needs it.

<!-- keys: CloudwatchWebhook -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `secret_env` | string | no | The environment variable that holds the value of the EventBridge connection's API key, `X-Priory-Webhook-Token`, never the value itself; `CLOUDWATCH_WEBHOOK_SECRET` when unset. |
<!-- /keys -->

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.honeycomb]`

See [honeycomb.md](../intake/honeycomb.md) for the payload template and what a delivery publishes,
and [serve-writes.md](serve-writes.md#post-hookshoneycomb) for the endpoint. With this table, the server takes
Honeycomb deliveries at `POST /hooks/honeycomb`. A [`honeycomb` trigger](triggers.md#honeycomb)
needs it.

<!-- keys: HoneycombWebhook -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `secret_env` | string | no | The environment variable that holds the Honeycomb webhook recipient's Shared Secret, never the secret itself; `HONEYCOMB_WEBHOOK_SECRET` when unset. |
<!-- /keys -->

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.figma]`

See [figma.md](../intake/figma.md) for what the passcode proves, how to create the webhook and what
a delivery publishes, and [serve-writes.md](serve-writes.md#post-hooksfigma) for the endpoint. With this table,
the server takes Figma deliveries at `POST /hooks/figma`. A [`figma` trigger](triggers.md#figma)
needs it.

<!-- keys: FigmaWebhook -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `secret_env` | string | no | The environment variable that holds the passcode the Figma webhook was created with, never the passcode itself; `FIGMA_WEBHOOK_PASSCODE` when unset. |
<!-- /keys -->

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.intercom]`

See [intercom.md](../intake/intercom.md) for what a notification publishes, and
[serve-writes.md](serve-writes.md#post-hooksintercom) for the endpoint. With this table, the server takes Intercom
notifications at `POST /hooks/intercom` and answers `HEAD` there. An
[`intercom` trigger](triggers.md#intercom) needs it.

<!-- keys: IntercomWebhook -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `secret_env` | string | no | The environment variable that holds the Intercom app's client secret, never the secret itself; `INTERCOM_CLIENT_SECRET` when unset. |
| `workspace` | string | yes | The workspace id, such as `a86dr8yl`, whose notifications Priory takes: a notification's `app_id`. Intercom sends an app's notifications from every workspace that installed it; notifications from other workspaces get `202` and publish nothing. |
<!-- /keys -->

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[slack.shortcut]`

See [slack.md](../intake/slack.md#message-shortcut) for what the shortcut does and how to set up
its Slack app. With this table, `priory intake` holds a Socket Mode connection to Slack.

<!-- keys: SlackShortcut -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `token_env` | string | no | The environment variable that holds the app-level token (`xapp-`), never the token itself; `SLACK_APP_TOKEN` when unset. |
| `users` | array of strings | yes | The Slack user ids, such as `U0123ABCD`, allowed to queue a task; the shortcut refuses everyone else. Slack's profile menu shows yours under "Copy member ID". |
<!-- /keys -->

`priory intake` refuses to start while that variable or `SLACK_BOT_TOKEN` is unset or empty.

## `[asks]`

See [asks.md](../daemon/asks.md) for when the daemon runs the `deliver` command and how it retries,
and [tools.md](tools.md#commands-an-answer-runs) for the commands an answer runs.

<!-- keys: Asks -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `deliver` | string | no | The command that delivers an outside ask's answer or dismissal to the session that asked, relative to the factory folder. It gets the ask's id, revision, session, `answered` or `dismissed`, and the answer as its arguments, and who decided in `PRIORY_ANSWERED_BY`: `person`, `session:<name>` or `agent:<name>`. Without it, the answer is only stored. `priory check` refuses one that is not an executable file. |
| `targets` | table | no | The folders, besides the task's worktree, where an answer can run an agent's ask command, by name, relative to the factory folder or absolute, such as `{ ops = "../ops" }`; only `worktree` when unset. |
<!-- /keys -->

## `[auto_answer]`

See [waits.md](../daemon/waits.md#the-audit-sample) for what the daemon does with the sample.

<!-- keys: AutoAnswer -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `audit` | integer, at least 1 | no | One ask in this many that the daemon would answer by a task's `auto_answer` level goes to a person instead, with its confidence hidden until they answer, so the share they answer otherwise measures the level: 10 when unset. |
<!-- /keys -->

## `[autopilot]`

See [waits.md](../daemon/waits.md#autopilot) for what `priory autopilot` answers while it is on.

<!-- keys: Autopilot -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `approve_plans` | array of strings | no | The workflows whose green plans autopilot approves for a task with `intervention = "plan"`; no plan when unset. `priory check` refuses a workflow where every green plan leads to a person, to a batch, or to an irreversible step before a person decides again, and any workflow in a factory with no `critic`. |
| `timezone` | string | no | The IANA zone `--until HH:MM` and the default end, 08:00, are read in, such as `Europe/Paris`; the machine's own when unset. |
<!-- /keys -->

## `[runs]`

See [sessions.md](../daemon/sessions.md#opening-a-run-when-it-starts) for when the daemon runs the
`attach` command.

<!-- keys: Runs -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `attach` | string | no | The command that opens a run where a person can watch it, relative to the factory folder. The daemon runs it once per new run of a step with `attach = true`, with the task id and run id as its arguments. No run opens by itself when unset. `priory check` refuses one that is not an executable file. |
<!-- /keys -->

## `[keep]`

A kept run is a run of a step with `keep = true` that ended asleep while its agent process stays.
See [sessions.md](../daemon/sessions.md#kept-runs).

<!-- keys: KeepRuns -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `idle` | duration | no | How long a kept run may stay idle before its process stops, such as `8h`; 8 hours when unset. |
| `max` | integer, at least 0 | no | The most kept runs a runner holds at once; past it, the longest idle process stops. 2 when unset. |
<!-- /keys -->

## `[moves]`

With several runner files, a queued task that never started and waits for room on its runner moves
to a runner with room. Without the table, no task moves. A runner file's `[moves]` replaces this
one on that machine. See [runners.md](../daemon/runners.md#moving-a-task-to-a-runner-with-room).

<!-- keys: Moves -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `offer` | boolean | no | Whether this runner offers its tasks at all; true when unset. Set it to false in a runner file to keep that machine's tasks where they are, while it still takes others' offers. |
| `offer_after` | duration | no | How long a task that never started waits for room without a break before its runner offers it to a runner with room; `"10m"` when unset. |
| `prefer_clones` | boolean | no | Whether a runner that has a clone of the task's repository gets the offer before one that has none; true when unset. |
<!-- /keys -->

## `[links]`

Autolinks turn keys in text into links when the web view shows it. Each key is a regex, in the
[regex crate's syntax](https://docs.rs/regex/latest/regex/#syntax). Each value is a URL template:
`$1` is what the regex's first group matched, `$0` the whole match, and `{repo}` the task's
repository, `owner/name`. They go in the path or query, never in the host. Priory percent-encodes each group's text before it goes in the URL. The
text Priory stores never changes.

```toml
[links]
'\b([A-Z]{2,5}-\d+)\b' = "https://linear.app/acme/issue/$1"
'\B#(\d+)\b' = "https://github.com/acme/app/issues/$1"
```

| Rule | Detail |
| ---- | ------ |
| Built-in link | `'\B#(\d+)\b' = "https://github.com/{repo}/issues/$1"`: `#42` links to issue or pull request 42 in the task's repository. Text with no repository, such as an outside ask's, gets no link from it |
| Bare URL | Built in, with no entry: an `https://` URL in text links to itself. It ends at a space, `<`, `>`, `"`, a backtick or `]`, and leaves out a trailing `.`, `,`, `;`, `:`, `!`, `?`, `'`, `…` or unbalanced `)`. Where a URL and a regex match at the same place, the URL wins, so no regex links a part of it. An `http://` URL stays text |
| Replacing a built-in link | An entry with the built-in link's exact regex replaces it |
| Order | The factory's entries in file order, then each built-in link no entry replaced. Where two regexes match, the match that starts first wins, then the rule listed first |
| Linear | No source names a Linear workspace, so Linear keys get no built-in link. Add the first line of the example above, with your workspace's name in place of `acme`. It links keys such as `ENG-123` |
| Reload | The daemon and `priory serve` follow an edit of `[links]` within a few seconds, with no restart (see [reload.md](../daemon/reload.md)) |
| Where links show | The web view's ask (its question and its text), its task page (its title, reason, brief and plan), its desk rows, reports included, the next thing's reason, its task rows, and the keys and text of its Reports panel's rows. `priory links --json` and `GET /api/links` list the rules. CLI text output stays plain |

The web view runs each regex as a JavaScript regex with the `u` flag. A regex that JavaScript
refuses, such as one with an inline flag like `(?i)`, links nothing there; `priory check` does not
catch that. `\d`, `\w` and `\b` match only ASCII in JavaScript and any script in Rust, so write
`[0-9]` or `[A-Za-z]` when it matters. The regex runs in the reader's browser, so keep it simple:
a regex with nested repeats, such as `(a+)+`, can stall the page on long text.

## `[request]`

What `priory add` and `POST /api/request` use when a request names no workflow or band. See
[cli.md](../intake/cli.md#priory-add).

<!-- keys: RequestDefaults -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `band` | string | no | The band of a request that names none; none when unset, as `priory request` without `--band`. |
| `workflow` | string | yes | The workflow a request starts when it names none, by file name. It is always requestable. |
<!-- /keys -->

See [requestable](workflows.md#top-level-keys) for `workflow`.

## `[batch]`

What `priory batch add` starts: the planning workflow, and the workflow of each entry's task. See
[batches.md](../daemon/batches.md).

<!-- keys: BatchDefaults -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `entries` | string | no | The workflow of each entry's task; the `[request]` workflow when unset. |
| `rollout` | integer, at least 1 | no | How many pull requests a batch may open in a day before its new entries wait to start; no window when unset. |
| `workflow` | string | yes | The workflow of a batch's planning task, by file name. It needs a human step right after a model step: the go. |
<!-- /keys -->

See [runs.md](../daemon/runs.md#rollout-window) for `rollout`.

`priory check` reports:

| Problem | Message |
| ------- | ------- |
| An unknown planning workflow | `` `[batch] workflow` `<name>` does not exist `` |
| No human step after a model step | `` `[batch] workflow` `<name>` needs a human step after a model step: the go that starts the batch `` |
| An unknown entries' workflow | `` `[batch] entries` `<name>` does not exist `` |

## `[guard]`

The tool guard denies an irreversible call that no person approved (see
[guard.md](../daemon/guard.md), which lists the built-in guards). `[guard]` adds guards. A workflow or an
irreversible step lets its agent make a guarded call with `guard.allow` (see
[workflows.md](workflows.md#top-level-keys)).

<!-- keys: Guards -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `caps` | table of tables | no | Write caps by guard name, built-in or from this table. Each counts every call of the guard that the guard lets through, whichever workflow's or step's `guard.allow` grants it. No cap when unset. |
| `commands` | array of tables | no | Shell commands, each a guard of its own name; none when unset. |
| `tools` | array of strings | no | MCP tools, each a guard named as written: a full name, such as `mcp__stripe__create_refund`, or a prefix ending in `*`. `guard.allow` names the pattern, such as `mcp__stripe__*`. None when unset. |
<!-- /keys -->

See [guard.md](../daemon/guard.md#write-caps) for `caps`.

Each entry of `commands`:

<!-- keys: CommandGuard -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `flags` | array of strings | no | When set, the command matches only with one of these options, such as `--prod`. None when unset: any options match. |
| `name` | string | yes | The guard's name, which no other guard has and a workflow's `guard.allow` names. |
| `run` | array of strings | yes | The program, then the first words after its options, such as `["fly", "deploy"]`. |
<!-- /keys -->

Each entry of `caps`, keyed by the guard's name, needs one key or both:

<!-- keys: GuardCap -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `max_per_day` | integer, at least 1 | no | The most calls of the guard since local midnight on the runner, across every task the same trigger requested, in any workflow and step. No cap when unset. |
| `max_per_task` | integer, at least 1 | no | The most calls of the guard in one task, across all its steps, runs and generations. No cap when unset. |
<!-- /keys -->

```toml
[guard]
commands = [{ name = "fly-deploy", run = ["fly", "deploy"] }]
tools = ["mcp__stripe__*"]

[guard.caps]
gh-pr-comment = { max_per_task = 3, max_per_day = 10 }
"mcp__stripe__*" = { max_per_task = 1 }
```

## `[private]`

Terms, such as ticket ids or other repositories' names, that no run may publish to the listed
repositories. See [guard.md](../daemon/guard.md#private-terms) for which calls are screened and how.

<!-- keys: Private -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `repos` | array of strings | no | The GitHub repositories to keep the terms out of, each `owner/name`, in any case; nothing is screened when unset. |
| `terms` | array of tables | no | The terms, in labelled groups; nothing is screened when unset. |
<!-- /keys -->

Each entry of `terms` needs `text` or `regex`, or both:

<!-- keys: Term -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `label` | string | yes | The name a refusal gives in place of the term. Used once, and holds no term itself. |
| `regex` | array of strings | no | Regexes, in the regex crate's syntax, such as `'\bACME-\d+'`, matched one line at a time; none when unset. |
| `text` | array of strings | no | Literal strings, matched in any case. An end that is a letter, a digit or `_` matches only at a word's edge, so `acme` does not match `acme_x`: use `regex` for that. None when unset. |
<!-- /keys -->

See [regex crate's syntax](https://docs.rs/regex/latest/regex/#syntax) for `regex`.

```toml
[private]
repos = ["acme/widgets"]
terms = [
  { label = "ticket-id", regex = ['\bACME-\d+'] },
  { label = "internal-repo", text = ["acme-internal"] },
]
```

`priory check` warns about a term that matches an entry of `repos`, since a text that names the
repository is then refused. An error in the table repeats none of its values.

The factory's folder holds the terms as plain text, so keep it in a private repository. A run that
started before the factory had `[private]` is not screened until it restarts.

## `[caps]`

Spend caps in dollars, priced from `prices.toml`. See [spend.md](../daemon/spend.md).

<!-- keys: Caps -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `day` | number | no | Dollars the factory may spend in a local day; no cap when unset. Past it, a running task is held with an ask, and new runs wait. |
| `lanes` | table of tables | no | Each lane's `task`, `day` and `week` caps, by its `<team>/<theme>` name, such as `{ "core/intake" = { day = 10.0 } }`; no lane cap when unset. A lane's `day` or `week` cap only holds new runs. |
| `task` | number | no | Dollars one task may spend; no cap when unset. Past it, the task is held with an ask to raise the cap or stop. |
| `usage` | table | no | Ceilings on the Claude plan's usage, in percent, by window, which hold new runs; no usage cap when unset. |
| `week` | number | no | Dollars the factory may spend in a week from Monday 00:00 local time, as `day`; no cap when unset. |
<!-- /keys -->

The section below gives the keys of [`[caps.usage.<window>]`](#capsusagewindow).

Each dollar cap is a number above zero. A run can overshoot a cap by one turn. A factory with a
dollar cap needs `prices.toml` beside `factory.toml`, which prices each model the transcripts name (see
[trace.md](../daemon/trace.md#costs)):

<!-- example: factory/prices.toml -->
```toml
# Dollars per million tokens of each kind, by the model name the transcript gives. A write the
# cache keeps for 1 hour costs `cache_write_1h`, or `cache_write` without it.
["claude-sonnet-5-5"]
input = 2.0
output = 10.0
cache_read = 0.1
cache_write = 2.5
cache_write_1h = 4.0

["claude-haiku-5-5"]
input = 0.1
output = 0.5
cache_read = 0.01
cache_write = 0.125
cache_write_1h = 0.2
```

Each model's table needs `input`, `output`, `cache_read` and `cache_write`, the price of a write
the cache keeps for 5 minutes. `cache_write_1h`, the price of a write it keeps for 1 hour, is
optional: without it, those writes cost `cache_write`, as they did before Priory told the two
apart. Anthropic lists its prices at https://platform.claude.com/docs/en/about-claude/pricing.

### `[caps.usage.<window>]`

A ceiling on the Claude plan's usage, in percent of one window: `five_hour` or `seven_day`. New
Claude runs wait while the reading is at today's ceiling or above, or stale. See
[Usage caps](../daemon/spend.md#usage-caps).

<!-- keys: UsageCap -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `ceiling` | number, 1 to 100 or table | yes | The percent of the window at which new runs wait, 1 to 100: one number, or a table of one per weekday keyed `mon` to `sun`, such as `{ tue = 20, fri = 80 }`. A day the table leaves out takes the nearest earlier day's percent. `priory budget set` overrides it for one budget day. |
| `day_starts` | `HH:MM` | no | When a budget day starts, `HH:MM` in the runner's time zone; `00:00` when unset. It picks the weekday of a `ceiling` table and ends a `priory budget set`. |
| `max_age` | duration | no | How old a reading may be before it is stale; 10m when unset, 1m at least. |
| `source` | table | no | A JSON file to read instead of the Claude Code snapshot file, `~/.cache/over9k/usage/claude.json`, which it reads when unset. A field holds a number or a string of one. A time above 100000000000 is read as milliseconds. A field that holds anything else is an error that names the file and the field. When the source has no reading, the cap reports the source's error. |
| `stale` | `wait` or `start` | no | What a missing, unreadable, malformed or stale reading does: `wait` holds new runs, `start` holds nothing. `wait` when unset. With `start`, a stale reading at the ceiling or above still holds until its window's reset passes. |
| `when` | table | no | When the cap holds; always when unset. It takes the `days`, `hours` and `timezone` of a runner filter's `when`, in the runner's own time zone without `timezone`, such as `{ days = ["mon", "tue", "wed", "thu", "fri"], hours = "08:00-18:00" }`. Outside it, the cap holds nothing. |
<!-- /keys -->

See [spend.md](../daemon/spend.md#when-new-runs-wait) for `stale` and [`when`](runners.md) for `when`.

A `source` table names the file and its fields. A field is written as a path of keys, such as
`.seven_day.used_percentage`.

<!-- keys: Source -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `at` | string | yes | The field of the reading's time in Unix seconds, such as `.at`. |
| `file` | string | yes | The file, absolute or under `~/`. |
| `resets` | string | no | The field of the window's reset time in Unix seconds, if the file has one. |
| `used` | string | yes | The field of the used percent, such as `.seven_day.used_percentage`. |
<!-- /keys -->

```toml
[caps.usage.seven_day]
ceiling = 40
max_age = "10m"
when = { days = ["mon", "tue", "wed", "thu", "fri"], hours = "08:00-18:00" }
```

A weekly budget that grows each day of a week that resets on Tuesday at 06:00, and lets work start
when no fresh reading exists:

```toml
[caps.usage.seven_day]
ceiling = { tue = 20, wed = 40, thu = 60, fri = 80, mon = 97 }
day_starts = "06:00"
stale = "start"
max_age = "30m"
```

A usage cap needs no `prices.toml`.

## `[consult]`

Who may consult which investigator, and the bounds of one consult. See
[tools.md](../daemon/tools.md#consulting-an-investigator) and
[investigators](agents.md#investigators).

<!-- keys: Consult -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `allow` | table | no | Each asking agent's investigators, by the asking agent's name, such as `{ implementer = ["sentry"] }`; nobody consults when unset. An agent with no line gets no `consult` tool. |
| `cap` | number | no | What one consult may cost, in dollars; 0.50 when unset. The daemon prices the investigator's tokens each second and ends its run once they cost this much. |
| `deadline` | duration | no | How long from the `consult` call to its report, the wait for room included; 15m when unset. Past it, the daemon ends the investigator's task, queued or running. |
| `per_task` | integer, at least 1 | no | How many consults one task may make; 5 when unset. |
<!-- /keys -->

```toml
[consult]
deadline = "15m"
cap = 0.50
per_task = 5

[consult.allow]
implementer = ["sentry", "honeycomb"]
triage = ["sentry"]
```

## `[mcp.<name>]`

A person's statement about one MCP server of their own harness config, by the name agents give it
in `mcpServers`, or about one claude.ai connector, by Claude Code's server name for it, such as
`[mcp."claude.ai Linear"]` for `connectors = ["Linear"]`. An investigator may name a server or a
connector only with a `read_only` sentence.

<!-- keys: McpServer -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `read_only` | string | no | Where the service enforces that the server only reads, such as "The token has the org:read and event:read scopes only." Priory cannot check it; `priory check --explain` prints it for review. |
<!-- /keys -->

## `[sandboxes.<name>]`

A jail a workflow turns on with [`sandbox`](workflows.md#top-level-keys). Each run of the workflow
starts its agent in it, and sees only its worktree, its clone's git folder, its harness's own home,
what Priory gives it and the paths below, each at the same path as outside. See
[sandboxes.md](../daemon/sandboxes.md).

<!-- keys: Sandbox -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `env` | array of strings | no | The daemon's variables the run keeps, by name, beside `PATH`, `LANG`, `TERM`, `HOME`, `XDG_RUNTIME_DIR` and Priory's own. |
| `kind` | `bwrap` | yes | `bwrap`: a bubblewrap jail. It needs Linux and the `bwrap` program. |
| `network` | array of strings | no | The hosts the run reaches, each a name such as `api.anthropic.com`, or `*.` and a name for every name under it, with `:port` when not 443. Set, even empty, the jail has no network of its own and reaches these hosts only, through Priory's proxy. Unset, the run shares the host's network. |
| `read` | array of strings | no | Paths bound read-only, each absolute or under `~/`. A missing path is skipped. None when unset. |
| `write` | array of strings | no | Paths bound read-write, each absolute or under `~/`. A missing path is skipped. None when unset. |
<!-- /keys -->

```toml
[sandboxes.jail]
kind = "bwrap"
read = ["~/.cargo", "~/.rustup", "~/.gitconfig"]
write = ["~/.cache/sccache"]
env = ["RUSTC_WRAPPER", "SCCACHE_DIR"]
network = ["api.anthropic.com", "github.com", "api.github.com", "index.crates.io", "static.crates.io"]
```

## `[secrets.<name>]`

A secret an agent or a step can get. The factory names the variable of the daemon's environment
that holds it, never its value. An agent names it in [`secrets`](agents.md#frontmatter-keys), a step
in [`secrets`](workflows.md#step-keys). See [secrets.md](../daemon/secrets.md).

<!-- keys: Secret -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `as` | string | yes | The variable the run gets the value under, such as `GH_TOKEN`. It cannot be one of the daemon's own secret variables, such as `PRIORY_TOKEN`. |
| `env` | string | yes | The variable of the daemon's environment that holds the value, never the value itself. Every run starts without it. |
| `repos` | array of strings | no | The repositories, each `owner/name` in any case, whose tasks' runs get it. Unset, every repository's. `priory check` warns about an entry that no `[repos]` key, trigger or sweep names. |
<!-- /keys -->

```toml
[secrets.github-review]
env = "PRIORY_GH_REVIEW"
as = "GH_TOKEN"
repos = ["owner/name"]
```

## `[staged]`

What the irreversible run of a [staged task](../daemon/tools.md#staged-tasks) holds. With the
table, that run gets these secrets in place of its agent's own, and starts from a short list of
variables with no `gh` login and no SSH agent. A secret whose `repos` do not serve the task's
repository is left out, so that run can get no token at all. Without a jail, the run can still read
other credentials. See [secrets.md](../daemon/secrets.md#a-staged-run).

<!-- keys: Staged -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `secrets` | array of strings | yes | The declared secrets every staged irreversible run gets, and only these. `priory check` refuses a name the factory does not declare, and two names under one `as`. |
<!-- /keys -->

See [secrets](#secretsname) for `secrets`.

```toml
[secrets.github-read]
env = "PRIORY_GH_READ"
as = "GH_TOKEN"

[staged]
secrets = ["github-read"]
```

## `[decisions.triage]`

A decision model that sorts a person's feedback on a task's pull request or issue before the
feedback wakes the task. Its answers count only after `priory calibrate triage` measured it on a
person's labeled cases. See [decisions.md](../daemon/decisions.md).

<!-- keys: Decision -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `agreement` | number, 0.5 to 1.0 | no | The least share of labeled cases it must decide as the person did, from 0.5 to 1; 0.9 when unset. |
| `daily_calls` | integer, at least 1 | no | The most calls the daemon makes for this point in a local day, apart from the other points'; 200 when unset. |
| `evaluation` | string | yes | The file of a person's labeled cases, relative to the factory's folder, named `*.eval.toml`. `priory calibrate` measures the model on it, and its answers count only after that. |
| `key_env` | string | yes | The environment variable that holds the model's key, never the key itself. The command sees it, `PATH` and `HOME`, and no other variable. |
| `run` | string | yes | The command, run with `sh -c` in the factory's folder. It reads the question as JSON on stdin and prints the answer as JSON. |
| `threshold` | number, 0.5 to 1.0 | no | The least probability of an answer that Priory acts on, from 0.5 to 1; 0.9 when unset. |
| `timeout` | duration | no | How long one call may run; 5s when unset, 30s at most. |
<!-- /keys -->

Here `evaluation` names the file of [labeled triage cases](#labeled-triage-cases), and `agreement`
counts the cases the model sorts as the person did.

### Labeled triage cases

The `evaluation` file holds `[[cases]]`, at least 10, with at least 3 of each class:

<!-- keys: triage-cases:TriageCase -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `body` | string | yes | What the person wrote. |
| `kind` | string | no | The event type, such as `github.pull_request_review_comment`; `github.pull_request.comment` when unset. |
| `label` | `trivial`, `nothing-to-do` or `persons-call` | yes | The class the person gave it. |
| `name` | string | yes | A name, unique in the file. |
| `why` | string | no | Why the person gave that class, for a reader. |
<!-- /keys -->

## `[decisions.intake]`

A decision model that drops a trigger's task request as noise, or sets its band, before the request
starts a task. Only a trigger with [`decision = "intake"`](triggers.md#keys-every-trigger-takes) asks
it. Its answers count only after `priory calibrate intake` measured it on a person's labeled
requests. See [decisions.md](../daemon/decisions.md#intake).

<!-- keys: Decision -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `agreement` | number, 0.5 to 1.0 | no | The least share of labeled cases it must decide as the person did, from 0.5 to 1; 0.9 when unset. |
| `daily_calls` | integer, at least 1 | no | The most calls the daemon makes for this point in a local day, apart from the other points'; 200 when unset. |
| `evaluation` | string | yes | The file of a person's labeled cases, relative to the factory's folder, named `*.eval.toml`. `priory calibrate` measures the model on it, and its answers count only after that. |
| `key_env` | string | yes | The environment variable that holds the model's key, never the key itself. The command sees it, `PATH` and `HOME`, and no other variable. |
| `run` | string | yes | The command, run with `sh -c` in the factory's folder. It reads the question as JSON on stdin and prints the answer as JSON. |
| `threshold` | number, 0.5 to 1.0 | no | The least probability of an answer that Priory acts on, from 0.5 to 1; 0.9 when unset. |
| `timeout` | duration | no | How long one call may run; 5s when unset, 30s at most. |
<!-- /keys -->

Here `evaluation` names the file of [labeled requests](#labeled-intake-cases), `agreement` counts
the requests the model decides as the person did, `threshold` applies to a `noise` or `band`
answer, and `daily_calls` counts intake calls apart from triage's.

### Labeled intake cases

The `evaluation` file holds `[[cases]]`, at least 10, with at least 3 noise and 3 not noise:

<!-- keys: intake-cases:IntakeCase -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `band` | string | no | The band a person gave a request that is not noise: one of the factory's bands. A case that is not noise needs it. |
| `kind` | string | yes | The source event's type, such as `sentry.issue.created`. |
| `name` | string | yes | A name, unique in the file. |
| `noise` | boolean | yes | Whether the request should start no task. |
| `text` | string | no | The request's text. |
| `title` | string | yes | The request's title. |
| `why` | string | no | Why the person labeled it so, for a reader. |
<!-- /keys -->

## `[decisions.asks]`

A decision model that must say a person would pick an agent's recommendation before the daemon
answers an ask by its task's [`auto_answer`](triggers.md#auto_answer) level. Its answers count only
after `priory calibrate asks` measured it on a person's labeled asks. See
[decisions.md](../daemon/decisions.md#asks).

<!-- keys: Decision -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `agreement` | number, 0.5 to 1.0 | no | The least share of labeled cases it must decide as the person did, from 0.5 to 1; 0.9 when unset. |
| `daily_calls` | integer, at least 1 | no | The most calls the daemon makes for this point in a local day, apart from the other points'; 200 when unset. |
| `evaluation` | string | yes | The file of a person's labeled cases, relative to the factory's folder, named `*.eval.toml`. `priory calibrate` measures the model on it, and its answers count only after that. |
| `key_env` | string | yes | The environment variable that holds the model's key, never the key itself. The command sees it, `PATH` and `HOME`, and no other variable. |
| `run` | string | yes | The command, run with `sh -c` in the factory's folder. It reads the question as JSON on stdin and prints the answer as JSON. |
| `threshold` | number, 0.5 to 1.0 | no | The least probability of an answer that Priory acts on, from 0.5 to 1; 0.9 when unset. |
| `timeout` | duration | no | How long one call may run; 5s when unset, 30s at most. |
<!-- /keys -->

Here `evaluation` names the file of [labeled asks](#labeled-asks-cases), `agreement` counts the asks
the model answers as the person picked, `threshold` applies to a `yes`, and `daily_calls` counts
asks calls apart from the other points'.

### Labeled asks cases

The `evaluation` file holds `[[cases]]`, at least 10, with at least 3 picked and 3 not picked:

<!-- keys: asks-cases:AsksCase -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `name` | string | yes | A name, unique in the file. |
| `options` | array of strings | yes | The ask's options. |
| `picked` | boolean | yes | Whether the person picked the recommendation. |
| `question` | string | yes | The ask's question. |
| `recommendation` | string | yes | The option the agent recommended: one of `options`. |
| `tradeoff` | string | no | The ask's trade-off. |
| `why` | string | no | Why the person picked as they did, for a reader. |
<!-- /keys -->

## Example

<!-- example: factory/factory.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/factory.json
name = "example"
bands = ["blocker", "now", "today", "later"]   # the default bands, highest first
handler = "reviewer"                           # reads a stalled run's screen; claude-code only
stalled = "10m"                                # no hook event and no pane change for this long
ci_timeout = "1h"                              # pending checks of a done gate ask a person
red_base_timeout = "4h"                        # a gate waiting on a red base asks a person
command_timeout = "5m"                         # the limit on one git, gh or tmux command
gate = "cargo test"                            # what `priory gate` runs in a worktree

[sweep]
every = "10m"                                  # the built-in worktree sweep
after = "30m"                                  # how long the queue stays stalled before the sweeper
agent = "implementer"                          # the sweeper agent
repo = "owner/name"                            # where the sweeper files its issue
scripts = [
  { run = "rm -rf \"$PRIORY_HOME/cache\"", when = "disk", timeout = "5m" },
  { run = "docker system prune -f", every = "4h" },    # also on a schedule, from its last run
]

[search]
tldr = "reviewer"                              # writes each new task's TL;DR; claude-code only
embeddings = true
model = "sentence-transformers/all-MiniLM-L6-v2"

[telemetry]
otlp = "http://127.0.0.1:4318"                 # spans go to its /v1/traces
headers_env = "OTEL_EXPORTER_OTLP_HEADERS"     # the variable holding the headers, such as a key

[serve]
listen = "127.0.0.1:7340"                      # loopback only, unless public = true
token_env = "PRIORY_TOKEN"                     # the variable holding the token
web = true                                     # false serves only /api

[webhooks.github]
secret_env = "PRIORY_GITHUB_WEBHOOK_SECRET"    # the variable holding the webhook's secret

[webhooks.linear]
secret_env = "PRIORY_LINEAR_WEBHOOK_SECRET"    # the variable holding Linear's signing secret

[webhooks.sentry]
secret_env = "SENTRY_CLIENT_SECRET"            # the variable holding the Sentry integration's Client Secret

[webhooks.cloudwatch]
secret_env = "CLOUDWATCH_WEBHOOK_SECRET"       # the variable holding the EventBridge connection's API key value

[webhooks.honeycomb]
secret_env = "HONEYCOMB_WEBHOOK_SECRET"        # the variable holding the Honeycomb recipient's Shared Secret

[webhooks.figma]
secret_env = "FIGMA_WEBHOOK_PASSCODE"          # the variable holding the Figma webhook's passcode

[webhooks.intercom]
secret_env = "INTERCOM_CLIENT_SECRET"          # the variable holding the Intercom app's client secret
workspace = "a86dr8yl"                         # the one workspace whose notifications it takes

[asks]
deliver = "bin/deliver"                        # delivers outside answers, from the factory folder
targets = { ops = "../ops" }                   # where an answer can run an ask's command

[runs]
attach = "bin/attach"                          # opens each run of an attach = true step

[request]
workflow = "implement"                         # what priory add starts without --workflow
band = "today"                                 # its band without --band

[caps]
task = 5.0                                     # dollars one task may spend
week = 200.0                                   # dollars the factory may spend from Monday

[caps.lanes."core/intake"]
day = 10.0                                     # dollars the lane may spend in a day
```

## Errors from `priory check`

| Message | Cause |
| ------- | ----- |
| `<folder>: missing: no such folder` | The folder named on the command line does not exist, as after a typo or from the wrong working folder |
| `missing: a factory needs factory.toml or factory.yaml` | The folder has neither file |
| `` `writing` names <file>, which does not exist `` | `writing` points at a file that is not in the factory folder (a file that cannot be read says `cannot be read` and why) |
| `` `gate` is empty `` | `gate` is blank, and `sh -c ""` exits 0, so it would pass every proof |
| `` `[attention] notice` is <x>: give a share above 0 and at most 1, such as 0.1 `` | A `notice` out of range |
| `` `[attention] notice_minutes` is <x>: give person-minutes of 0 or more, such as 60 `` | A negative `notice_minutes` |
| `` the critic `<name>` is no scorer in scorers/ `` | `critic` names a scorer the factory lacks |
| `` the critic `<name>` reads on = "<on>": a critic reads a plan, which names no commit, so use one on result `` | `critic` names a scorer on `diff` or `ask` |
| `` the pre-review `<name>` is no scorer in scorers/ `` | `pre_review` names a scorer the factory lacks |
| `` the pre-review `<name>` is of kind <kind>: a pre-review is a judge, which reads the lessons `` | `pre_review` names a scorer that is not a `judge` |
| `` `approve_plans` names workflow `<name>`, which does not exist `` | `[autopilot] approve_plans` names no file under `workflows/` |
| `` `approve_plans` names workflow `<name>`, and the factory has no `critic` to read its plans first `` | `[autopilot] approve_plans` is set and `critic` is not |
| `` `approve_plans` names workflow `<name>`, where autopilot may approve no plan: <why> `` | No step of that workflow grades a plan that autopilot may approve |
| `` `[guard]` command `<name>` has the name of another guard `` | A `[guard]` command takes a built-in guard's name or another command's |
| `` `[guard]` command `<name>` needs a program in `run` `` | A `[guard]` command with an empty `run` |
| `` `[guard.caps]` names `<name>`, which is no built-in guard nor one of `[guard]` in factory.toml `` | A cap on a guard that does not exist |
| `` `[guard.caps]` names `<name>`, which only a person runs, so nothing may grant it `` | A cap on `priory-person` or `priory-outside`. `unreadable` and `connector-sign-in` get a like error |
| `` `[guard.caps]` names `<name>`, which no workflow's or step's `guard.allow` names, so nothing grants it `` | A cap on a guard that no workflow or step allows |
| `` `[guard.caps]` names `<name>`, and caps nothing: set `max_per_task` or `max_per_day` `` | A cap entry with neither key |
| `` `[private] repos` `<repo>` needs to be `owner/name` `` | A `[private] repos` entry that is not a GitHub `owner/name` |
| `` `[private]` term <n> needs a label `` | A blank `label` |
| `` `[private]` label `<label>` is used twice `` | Two entries of `terms` with one label |
| `` secret `<name>` has `env` `<value>`, which is not a variable name `` | `env` or `as` is not a letter or `_` followed by letters, digits or `_` |
| `` secret `<name>` has `as` `<VAR>`, which holds a secret of the daemon `` | `as` names the server's token, a webhook secret or another variable the daemon reads |
| `` secret `<name>` has `repos` entry `<repo>`, which is not `owner/name` `` | A `repos` entry that is not a GitHub `owner/name` |
| `` `[private]` term `<label>` needs `text` or `regex` `` | An entry with neither, or with empty ones |
| `` `[private]` term `<label>` has a regex that does not compile: <reason> `` | A `regex` the regex crate refuses |
| `` `[private]` term `<label>` matches empty text `` | An empty `text`, or a `regex` such as `a*`, which would match every line |
| `` `[private]` label <n> holds a private term, and refusals print labels `` | A label that one of the terms matches |
| `` `[private]` takes `repos`, an array of strings, and `terms`, ... `` | A key or a value of `[private]` that the tables above do not list. The error repeats neither |
| `` unknown field `<key>`, expected one of ... `` | A key the tables above do not list, or a top-level key such as `gate` written below a table such as `[serve]`, which makes it that table's key |
| `"<text>" is not a duration such as 90s, 15m or 2h` | A duration that is not a whole number and `s`, `m`, `h` or `d` |
| `` `ci_timeout` is under 10 minutes: a head with no checks finishes its gate only 5 minutes after the pull request's last update `` | `ci_timeout` under `"10m"` |
| `` `[cloud] gateway = true` needs `gateway_url`, the gateway's https MCP endpoint, which each cloud session connects to with its token; http is only for a loopback host `` | `gateway = true` with no `gateway_url`, or with an `http://` URL to a host that is not loopback |
| `` `[repos."<repo>"]` `cloud_setup` is `<path>`: a cloud setup script is relative and stays inside the repository `` | `cloud_setup` is empty, absolute, or holds `.` or `..` |
| `` `[repos."<repo>"] build` path `<path>` needs to be a folder inside the worktree, with no `..` `` | A `build` entry that is empty, absolute, or holds `.` or `..` |
| `` `factory` is also defined in factory.toml `` | Both `factory.toml` and `factory.yaml` exist |
| `` `bands` needs at least one band, each named once `` | `bands` is empty or names a band twice |
| `` sandbox `<name>` has `read` path `<path>`, which is not absolute or under `~/` `` | A `read` or `write` path such as `cache` or `$HOME/x` |
| `` sandbox `<name>` has `write` path `~`, which is the home itself, which would undo the jail `` | A `read` or `write` path that is `~` or `~/` |
| `` sandbox `<name>` has `write` path `/`, which is the whole file system, which would undo the jail `` | A `read` or `write` path that is `/` |
| `` sandbox `<name>` keeps `<variable>` in `env`, which holds a secret of the factory `` | `env` names a variable the factory reads a secret from, such as `PRIORY_TOKEN` or a webhook's `secret_env` |
| `` sandbox `<name>` keeps `<variable>` in `env`, which is not a variable name `` | An `env` entry with a character other than letters, digits and `_`, or a leading digit |
| ``unknown variant `<kind>`, expected `bwrap` `` | A sandbox `kind` other than `bwrap` |
| `` `preempt` names band `<band>`, which is not one of <bands> `` | `[queue] preempt` names a band the factory lacks |
| `` `preempt` names band `<band>`, the last band, which has no band below it `` | `[queue] preempt` names the last band, which has no lower band to stop |
| `` in `overlap_ignore`, the path glob `<glob>` <why> `` | `[queue] overlap_ignore` holds a glob that starts with `/`, holds `[`, `]` or `\`, nests braces, or has an empty, `.`, `..` or misplaced `**` part |
| `` in `overlap_ignore`, the path glob `<glob>` matches every file, which would turn the overlap hold off: set `overlap = false` instead `` | `[queue] overlap_ignore` holds a glob such as `**`, `**/*` or `**/**` that matches a file in every folder |
| `` in `overlap_ignore`, the path globs together match every file, which would turn the overlap hold off: set `overlap = false` instead `` | `[queue] overlap_ignore` holds globs such as `*` and `*/**` that, between them, match a file in every folder |
| ``invalid value: integer `0`, expected a nonzero u32`` | `[queue] review_limit` is 0 |
| `` unknown variant `<value>`, expected `lane` or `trigger` `` | `[queue] fair` is neither `lane` nor `trigger` |
| `` `[kit]` `<key>` is empty `` | `[kit] repo` or `ref` is blank |
| `` `[kit]` `<key>` is `<value>`: it cannot start with `-` `` | `repo` or `ref` starts with `-`, which git would read as an option |
| `` `[kit]` `<key>` is `<path>`: a kit path is relative and stays inside the repository `` | `skills`, `instructions` or `memories` is empty, absolute, or holds `.` or `..` |
| `` `[memories]` `<key>` is empty `` | `[memories] repo` or `ref` is blank |
| `` `[memories]` `<key>` is `<value>`: it cannot start with `-` `` | `repo` or `ref` starts with `-`, which git would read as an option |
| `` `[memories]` `path` is `<path>`: a memories path is relative and stays inside the repository `` | `path` is empty, absolute, or holds `.` or `..` |
| `` `[<table>]` `index` is `<path>`: an index path is relative and stays inside the repository `` | `index` of `[kit]` or `[memories]` is empty, absolute, or holds `.` or `..` |
| `` `[<table>]` `index` is `<path>`, in the memories folder: name it `MEMORY.md`, the one file that folder skips `` | `index` sits in the memories folder under another name, which the loader would read as a memory |
| `` `[kit]` `index` is unused beside `[memories]`, where the pull request goes: set `[memories]` `index` `` | `[kit] index` is set and so is `[memories]` |
| `` `[<table>]` `index` is `<path>`, the kit's instructions file, which runs read: name another file `` | `index` of `[kit]`, or of `[memories]` in the kit's repository, is the kit's `instructions` file |
| `` `[<table>]` `index` is `<path>`, in the kit's skills folder, which runs read: name a file outside it `` | `index` of `[kit]`, or of `[memories]` in the kit's repository, sits under the kit's `skills` folder |
| `` the sweeper agent `<name>` does not exist `` | `[sweep] agent` names no folder under `agents/` |
| `` `[asks] deliver`: <path> is not a file in the factory folder `` | `deliver` names no file under the factory folder |
| `` `[asks] deliver`: <path> is not executable: chmod +x it `` | The `deliver` file has no execute bit |
| `` `[runs] attach`: <path> is not a file in the factory folder `` | `attach` names no file under the factory folder |
| `` `[runs] attach`: <path> is not executable: chmod +x it `` | The `attach` file has no execute bit |
| `` [log] backend = "postgres" needs a priory built with `--features postgres` `` | `[log] backend = "postgres"` in a build without the Postgres adapter |
| `` `[log] url_env` names the environment variable that holds the connection string, such as PRIORY_LOG_URL, never the string itself `` | `url_env` is not a variable name, such as a pasted URL |
| `` `headers_env` names the environment variable that holds the headers, such as OTEL_EXPORTER_OTLP_HEADERS, never the headers themselves `` | `[telemetry] headers_env` is not a variable name, such as pasted headers |
| `` `metrics` names `<group>`, which is not a metrics group: the groups are <groups> `` | `[telemetry] metrics` names a group Priory does not send |
| `` `metrics_every` is <n>s: it needs to be 10s or more `` | `[telemetry] metrics_every` is under 10 seconds |
| `` `metrics_cap` is 0: it needs to be 1 or more `` | `[telemetry] metrics_cap` is 0 |
| `` the handler agent `<name>` does not exist `` | `handler` names no agent |
| `` the handler agent `<name>` needs harness = "claude-code" `` | `handler` names a Codex agent |
| `` the summarizer agent `<name>` does not exist `` | `[search] tldr` names no agent |
| `` the summarizer agent `<name>` needs harness = "claude-code" `` | `[search] tldr` names a Codex agent |
| `` the guide agent `<name>` does not exist `` | `[review] guide` names no agent |
| `` the guide agent `<name>` needs harness = "claude-code" `` | `[review] guide` names a Codex agent |
| `[search] names both a model and a command: keep one` | `[search]` sets `model` and `command` |
| `` `[repos]` key `<key>` needs to be `owner/name` `` | A `[repos]` key that is not a GitHub `owner/name` |
| `` `[repos."<repo>"] <recipe>` needs one of `argv` or `shell` `` | A recipe with neither key, or with both (`, not both`) |
| `` `[repos."<repo>"] <recipe>` needs a program in `argv` `` | An empty `argv`, or an empty program |
| `` `[repos."<repo>"] <recipe>` needs a command in `shell` `` | A blank `shell` |
| `` `[repos."<repo>"] <recipe>` runs `<command>`, which the guard `<guard>` holds irreversible: a recipe runs with no person's approval `` | A recipe that runs a command the [tool guard](../daemon/guard.md) denies, such as `gh pr merge` |
| `` `[sweep] repo` needs to be `owner/name` `` | `[sweep] repo` is not a GitHub `owner/name`, such as a path or a name of `..` |
| `` `[intake] github_tokens` names `<owner>`: a GitHub owner, such as `acme` `` | A `github_tokens` key that is not a GitHub owner |
| `` `[intake] github_tokens.<owner>` is `<variable>`: an environment variable name, such as `GH_TOKEN_ACME` `` | A `github_tokens` value that is not a variable name |
| `` `[intake] github_tokens.<owner>` is `<variable>`, which `gh` reads for every call: name a variable of its own, such as `GH_TOKEN_ACME` `` | A `github_tokens` value of `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN` or `GITHUB_ENTERPRISE_TOKEN`: calls of other owners would run with that owner's token |
| `` `[intake] github_tokens` names `<owner>` and `<owner>`, which differ only in case: GitHub owners match without case, so keep one `` | Two `github_tokens` keys that differ only in case, such as `Acme` and `acme` |
| `` `[intake] host` is `<host>`: a host name, such as `diocese` `` | A `host` that is not a host name |
| `` `[intake] github_login` is `<login>`: a GitHub login, such as `octocat` `` | A `github_login` that is not a GitHub login |
| `` the sweep script `<run>` needs `when`, `every` or both `` | A `[sweep] scripts` entry with neither `when` nor `every` |
| `` the sweep script `<run>` has `every` <n>s: it needs to be 10s or more `` | A `[sweep] scripts` entry whose `every` is under 10 seconds |
| `` the sweep script `<run>` has `every` <n>s: it needs to be 36500d or less `` | A `[sweep] scripts` entry whose `every` is over 36500 days |
| `` `[serve] listen` <address> is beyond this machine: set `public = true` to serve it `` | `listen` is not a loopback address and `public` is not set |
| `` `[serve] extension_origins` <origin> is not a Chromium extension's origin, `chrome-extension://` and its 32-letter id `` | An entry of `extension_origins` that is not `chrome-extension://` and 32 letters |
| `` `[webhooks]` needs a `[serve]` table to listen on `` | `[webhooks]` is set without `[serve]` |
| `` `[preview] listen` <address> is neither a loopback nor a tailnet address `` | `listen` is outside 127.0.0.0/8, ::1, 100.64.0.0/10 and fd7a:115c:a1e0::/48 |
| `` `[preview] listen` <address> names no port: a person opens it at a fixed one `` | `listen` has port 0 |
| `` `[preview] listen` <address> shares its port with `[serve] listen`: the app would share the web view's origin `` | `listen` has the port of `[serve] listen` |
| `` `[preview] command`: <path> is not a file in the factory folder `` | As for a step's `record` command, which [workflows.md](workflows.md#errors-from-priory-check) lists |
| `` `[preview]` names secret `<secret>`, which `factory.toml` does not declare `` | `[preview] secrets` names no `[secrets.<name>]` |
| `` `[preview]` gets `<variable>` from both secret `<a>` and secret `<b>` `` | Two names of `[preview] secrets` share an `as` |
| `` `[slack.shortcut] users` is empty, so nobody could use the shortcut `` | `users = []` |
| `` `[slack.shortcut] users` `<id>` is not a Slack user id such as U0123ABCD `` | A `users` entry that is not `U` or `W` then capital letters and digits, such as a display name |
| `` `[links]` `<regex>` is not a regex: <reason> `` | A `[links]` key the regex crate refuses |
| `` `[links]` `<regex>` names group $<n>, but the regex has <m> groups `` | A template names a group past the regex's last one |
| `` `[links]` `<regex>` links to `<url>`: a link starts with `https://` `` | A template that is not an `https://` URL |
| `` `[links]` `<regex>` links to `<url>`: a link's host is fixed, with no group or `{repo}` in it `` | A template whose host is empty or holds anything but letters, digits, `.`, `-` and a `:port`, such as `$1` or `{repo}`, so the linked text could pick the site |
| `` `[request] workflow` `<name>` does not exist `` | `[request] workflow` names no file under `workflows/` |
| `` `[request] band` `<band>` is not one of <bands> `` | `[request] band` names a band the factory lacks |
| `<n> is not a spend cap: give dollars above zero` | A `[caps]` value of zero or less, or not finite |
| `` `[caps.lanes]` `<lane>` is not a lane such as `team/theme` `` | A `[caps.lanes]` key that is not `<team>/<theme>` |
| ``unknown variant `<window>`, expected `five_hour` or `seven_day` `` | A `[caps.usage]` window that is neither |
| `<n> is not a usage ceiling: give a percent from 1 to 100` | A usage cap's `ceiling` below 1 or above 100 |
| `` `max_age` is below 1m: give a reading at least a minute `` | A usage cap's `max_age` under one minute |
| `` `[decisions.triage] key_env` names the environment variable that holds the model's key, such as TYPESAFE_API_KEY, never the key itself `` | `key_env` is not a variable name, such as a pasted key |
| `` `[decisions.triage] <key>` is <n>: give a share from 0.5 to 1, such as 0.9 `` | `agreement` or `threshold` is under 0.5 or over 1 |
| `` `[decisions.triage] timeout` is <n>s: give at most 30s `` | `timeout` is over 30 seconds |
| `` `[decisions.triage] daily_calls` is 0: give at least 1 `` | `daily_calls = 0` |
| `` `[decisions.triage] evaluation` <file>: <why> `` | The labeled cases cannot be read, hold two cases with one name, or hold fewer than 10 cases or fewer than 3 of a class |
| `` `[decisions.asks] evaluation` <file>: <why> `` | As triage's, or a case recommends an option it does not list. The other `[decisions.triage]` rows apply to `asks` and `intake` too |
| `` `[caps]` needs prices.toml, which turns the steps' tokens into dollars `` | A dollar cap in `[caps]` in a factory without `prices.toml` |
| `<rate> is not a price: give dollars per million tokens, zero or more` | A price in `prices.toml` that is negative or not a finite number |
| `` `[consult.allow]` names `<name>`, which is no agent `` | An asking agent with no folder under `agents/` |
| `` `[consult.allow]` names investigator `<name>` as an asker: an investigator cannot consult, so a consult is one hop `` | An investigator as a key of `[consult.allow]` |
| `` `[consult.allow]` lets `<asker>` consult `<name>`, which is no agent `` | A target with no folder under `agents/` |
| `` `[consult.allow]` lets `<asker>` consult `<name>`, which is no investigator: set `investigator = true` on it `` | A target that is no investigator |
| `` `[upgrade]` needs the herdr-bus log: Priory cannot tell whether a release changes a Postgres log's tables, so upgrade these machines by hand `` | `[upgrade]` beside `[log] backend = "postgres"` |
| `` `[upgrade] units` names one unit twice: give the daemon's, then the intake's `` | The same unit twice in `units` |
| `` `[upgrade] every` is under 10 minutes: GitHub limits anonymous requests `` | `every` under `"10m"` |
| `invalid socket address syntax` | `listen` is not an IP address and port, such as `127.0.0.1:7340` |

Each line starts with the file and line, such as `factory.toml:3:1:`. A file that does not parse
reports only its parse error, so fix those first.

`priory check` also warns on an agent that sets both `freshAfterIdle` and `idleCompactAt`:
[agents.md](agents.md#errors-from-priory-check) lists the message.

In a factory with a spend cap and `prices.toml`, `priory check` also warns, and passes, for the
agent of a model step whose spend no cap counts:
`` warning: agents/<name>/agent.md:<line>: the spend caps count nothing for agent `<name>`: <why> ``,
where `<why>` is `` prices.toml has no price for its model `<model>` ``. A Claude Code agent's
alias such as `sonnet` never warns: the transcript names the full model, which `priory check`
cannot know. A Codex agent's `model` always needs its price, since Codex names the model it was
given.

In a factory with a usage cap and no Claude Code or Claude cloud agent, `priory check` warns, and
passes: `` warning: factory.toml:<line>: `[caps.usage]` holds no run: the factory has no Claude Code
agent, whose plan it reads ``.

When a variable that `[intake] github_tokens` names is unset or empty, `priory check` warns, and
passes: `` warning: factory.toml:<line>: `[intake] github_tokens.<owner>` names `<variable>`, which
is unset or empty here: the intake fails the polls of `<owner>`'s repositories without it ``. It
skips this warning on a machine that `[intake] host` does not name.
