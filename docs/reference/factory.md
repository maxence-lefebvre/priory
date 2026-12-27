# `factory.toml`

`factory.toml` names the factory and holds the daemon's settings. Every factory needs one. It can
be `factory.yaml` or `factory.yml` instead, with the same keys.

Schema: [`config/factory.json`](../schemas/config/factory.json).

The daemon and `priory serve` follow an edit of this file without a restart. A few keys wait for
one: [reload.md](../daemon/reload.md#what-a-reload-changes) lists them.

## Top-level keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `name` | string | yes | | The factory's name | `"example"` |
| `bands` | array of strings | no | `["blocker", "now", "today", "later"]` | The bands, highest first. See [runs.md](../daemon/runs.md) | `["urgent", "normal"]` |
| `handler` | string | no | none: no handler runs | The agent whose model reads a stalled run's screen. It needs `harness = "claude-code"`. See [health.md](../daemon/health.md) | `"reviewer"` |
| `stalled` | duration | no | `"10m"` | How long a run goes without a hook event or a pane change before it counts as stalled. A stalled run gets a `stall` report on the desk, with or without `handler`. See [health.md](../daemon/health.md#stalls-and-the-handler) | `"15m"` |
| `ci_timeout` | duration | no | `"1h"` | How long a done gate's checks may stay pending at one head before the daemon ends the gate and asks a person. Three times its value bounds their pending time across all heads. At least `"10m"`. See [waits.md](../daemon/waits.md#checks-that-stay-pending) | `"2h"` |
| `red_base_timeout` | duration | no | `"4h"` | How long a done gate may wait for its red base branch to turn green before the daemon ends the gate and asks a person. See [waits.md](../daemon/waits.md#a-red-base-branch) | `"8h"` |
| `command_timeout` | duration | no | `"5m"` | How long one `git`, `gh` or `tmux` command may run before Priory kills it. See [home.md](../daemon/home.md) | `"20m"` |
| `gate` | string | no | none: no step can name the `gate-passed` proof | The project's check, such as its tests. `priory gate` runs it with `sh -c` in a task's worktree. See Proofs in [tools.md](../daemon/tools.md#proofs) | `"cargo test"` |
| `critic` | string | no | none: a plan no person reads moves on unread | A [scorer](scorers.md) on `result` that grades a plan no person reads: a `red`, `yellow` or `green` outcome that leads to a model or code step, of a task without `intervention = "plan"`. It can only refuse the plan. See Gates in [score.md](../daemon/score.md#gates) | `"plan-is-sound"` |
| `pre_review` | string | no | none: an approval ask reaches the desk unreviewed | A judge [scorer](scorers.md) that reads the lessons kept for an approval step before that step asks a person. A result that repeats one goes back to the agent once, with the lessons. It never approves anything. See Pre-review in [score.md](../daemon/score.md#pre-review) | `"repeats-a-lesson"` |
| `writing` | path | no | none: agents get only their own prompt | A file, relative to the factory folder, whose text Priory appends to the system prompt of every agent it starts. `priory check` refuses a missing file and warns past 4096 bytes. See [writing.md](../daemon/writing.md) | `"WRITING.md"` |
| `sweep` | table | no | the built-in worktree sweep alone | How the daemon frees room. See [`[sweep]`](#sweep) | |
| `intake` | table | no | a failing poll reports after 15 minutes | How the intake treats a failing poll. See [`[intake]`](#intake) | |
| `memory` | table | no | no limit | How long a gated command waits. See [`[memory]`](#memory) | |
| `search` | table | no | keyword search, no summarizer | How tasks are found. See [`[search]`](#search) | |
| `review` | table | no | guides written by `haiku` | What a review in the web view uses. See [`[review]`](#review) | |
| `log` | table | no | herdr-bus's file on this machine | Where the event log lives. See [`[log]`](#log) | |
| `telemetry` | table | no | no export | Where trace records go. See [`[telemetry]`](#telemetry) | |
| `notify` | table | no | no desktop notification | Notifications besides Web Push. See [`[notify]`](#notify) | |
| `serve` | table | no | nothing listens | The HTTP server over the factory's state. See [`[serve]`](#serve) | |
| `webhooks` | table | no | no webhook is taken | The signed webhooks the server takes. Needs `[serve]`. See [`[webhooks.github]`](#webhooksgithub), [`[webhooks.linear]`](#webhookslinear), [`[webhooks.sentry]`](#webhookssentry), [`[webhooks.honeycomb]`](#webhookshoneycomb), [`[webhooks.intercom]`](#webhooksintercom), [`[webhooks.cloudwatch]`](#webhookscloudwatch) and [`[webhooks.figma]`](#webhooksfigma) | |
| `slack` | table | no | no Slack shortcut | The Slack message shortcut. See [`[slack.shortcut]`](#slackshortcut) | |
| `asks` | table | no | answers are only stored | What happens to the answer of an ask from outside Priory. See [`[asks]`](#asks) | |
| `runs` | table | no | no command at a run's start | What the daemon runs when a run starts. See [`[runs]`](#runs) | |
| `keep` | table | no | 2 kept runs, each for 8 hours | How many kept runs a runner holds, and for how long. See [`[keep]`](#keep) | |
| `auto_answer` | table | no | one eligible ask in 10 goes to a person | How the daemon checks the asks it answers by a task's `auto_answer` level. See [`[auto_answer]`](#auto_answer) | |
| `autopilot` | table | no | no plan approved, the machine's zone | What `priory autopilot` may approve, and the zone of its end. See [`[autopilot]`](#autopilot) | |
| `links` | table of strings | no | the built-in `#n` link | Autolinks, each a regex and a URL template. See [`[links]`](#links) | |
| `request` | table | no | `priory add` needs `--workflow` | The defaults of `priory add` and `POST /api/request`. See [`[request]`](#request) | |
| `batch` | table | no | `priory batch add` is refused | How `priory batch add` plans batches. See [`[batch]`](#batch) | |
| `caps` | table | no | no cap | Spend caps in dollars for every task and each lane, and usage caps in percent of the Claude plan. See [`[caps]`](#caps) | |
| `cloud` | table | no | 4 cloud runs at once, 10 sessions per task | The bounds of cloud runs. See [`[cloud]`](#cloud) | |
| `decisions` | table | no | no decision model | A decision model for each decision point. See [`[decisions.triage]`](#decisionstriage) | |
| `consult` | table | no | no agent consults | Who may consult which investigator, and the bounds of one consult. See [`[consult]`](#consult) | |
| `mcp` | table of tables | no | | A person's statement about each MCP server or connector an investigator names. See [`[mcp.<name>]`](#mcpname) | |
| `guard` | table | no | the built-in guards alone | Irreversible commands and MCP tools the tool guard denies on top of the built-in ones. See [`[guard]`](#guard) | |
| `private` | table | no | no term is private | Terms no run may publish to the repositories it lists. See [`[private]`](#private) | |
| `sandboxes` | table of tables | no | no sandbox | The jails a workflow can start its agents in, by name. See [`[sandboxes.<name>]`](#sandboxesname) | |
| `secrets` | table of tables | no | no secret | The secrets an agent or a step can get, by name. See [`[secrets.<name>]`](#secretsname) | |
| `staged` | table | no | staged runs hold their agent's credentials | The secrets a staged task's irreversible run gets in place of its agent's own. See [`[staged]`](#staged) | |
| `trust_worktrees` | bool | no | `false`: a person trusts each folder by hand | The daemon records Claude Code's, Codex's and direnv's folder trust for each run's worktree and clone, for the repositories the factory names. When the worktree has an `.envrc` that passes the check against the commit the task started from or the default branch, and `direnv` is installed, the run starts in its environment. See [sessions.md](../daemon/sessions.md#trusting-the-worktrees-and-the-clone) | `true` |
| `patterns` | table | no | a pattern shows on the desk from 2 tasks | When a failure pattern shows on the desk. See [`[patterns]`](#patterns) | |
| `upgrade` | table | no | nothing is looked up or installed | Which releases the daemon installs by itself. See [`[upgrade]`](#upgrade) | |
| `repos` | table of tables | no | no recipe runs | The setup, resume and teardown recipes, the cloud opt-in and the cloud setup script of each repository. See [`[repos]`](#repos) | |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `overlap` | boolean | no | `true` | Whether a task waits for an earlier active task whose branch changes the same files. A workflow's own [`overlap`](workflows.md) key turns the check off for that workflow's tasks only | `false` |
| `overlap_ignore` | list of path globs | no | `[]` | Files that never count toward an overlap, such as a lockfile a rebase regenerates. A glob that matches every file, such as `**` or `**/*`, or globs that do so together, such as `*` and `*/**`, are refused: set `overlap = false` instead. `*` matches root files only and is accepted. See [path globs](memories.md#path-globs) | `["pnpm-lock.yaml", "**/Cargo.lock"]` |
| `preempt` | list of bands | no | `[]` | The bands whose task at the head of the queue, waiting for memory or disk, may stop runs of a lower band at the end of their turn | `["blocker"]` |
| `age` | duration | no | none: no task moves | How long a task waits in the queue for each band it moves up in start order, up to the highest band not in `preempt` | `"24h"` |
| `review_limit` | integer, at least 1 | no | no limit | How many pull requests of a lane, or of a batch, may wait for a person before its new tasks wait to start. A lane's own [`review_limit`](lanes.md#lane-keys) replaces it for that lane. A task of the first band never waits | `5` |
| `review_limit_notice` | duration | no | `"1d"` | How long a lane's or a batch's count stays at its review limit before the desk shows a `review` row. See [runs.md](../daemon/runs.md#a-limit-held-too-long) | `"12h"` |
| `jam_after` | duration | no | `"30m"` | How long the head of the queue waits for room, for any cause, before the desk shows a `jam` alarm and a push goes out | `"45m"` |
| `jam_agent` | agent name | no | none: no agent starts | The agent of the built-in `jam` workflow, which a jam starts once to decide what to do | `"unjammer"` |
| `fair` | `lane` or `trigger` | no | oldest first | What the queue takes turns between inside a band, among the tasks no person ordered. A lane's [`weight`](lanes.md#lane-keys) counts only under `lane` | `"lane"` |

## `[patterns]`

See [patterns.md](../daemon/patterns.md) for what a failure pattern is. The daemon records the key
in the state when it starts and on each reload, so the desk and `priory patterns` read it.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `least` | integer, at least 2 | no | `2` | The fewest tasks an open pattern holds before the desk and `priory patterns` show it. One task is already its own `failed` or `blocked` row, so `priory check` refuses 0 and 1 | `3` |

## `[cloud]`

See [cloud.md](../daemon/cloud.md) for what a cloud run is.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `max` | integer, at least 1 | no | `4` | How many cloud runs a runner has at once. Past it, a task waits to start one | `2` |
| `sessions` | integer, at least 1 | no | `10` | How many cloud sessions one task may start. Past it, the task blocks | `3` |
| `gateway` | boolean | no | `false` | Whether each cloud run gets a run grant and calls `ask`, `wait` and `result` through the diocese's gateway, and a cloud step may route any outcome. When false, a cloud run reports by its branch push only. The repository's `.mcp.json` declares the server, and the cloud environment holds `PRIORY_CLOUD_KEY`: see [How to run a step in the cloud](../running-a-step-in-the-cloud.md#4-reach-the-gateway) and [cloud.md](../daemon/cloud.md#through-the-gateway) | `true` |
| `gateway_url` | string | with `gateway = true` | none | The gateway's MCP endpoint, which each cloud session connects to with the cloud key, and the `url` of the repository's `priory` server. `https://`, or `http://` to a loopback host only | `"https://diocese.example/mcp"` |

## `[intake]`

See [desk.md](../daemon/desk.md#intake-banner) for the report and the banner a failing poll gives.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `alarm_after` | duration | no | `"15m"` | How long a source's polls fail before the intake posts its `intake` report, which the desk ranks as an alarm and Web Push sends. Until then, the desk shows only the banner `the intake on <host> retries <source> ...`. A source that cannot start reports at once | `"5m"` |
| `github_tokens` | table of strings | no | every call uses `GH_TOKEN` | The environment variable that holds the GitHub token of each repository owner. Every `gh` call the intake makes for a repository of a listed owner runs with `GH_TOKEN` set from that variable, and no other token. On a `GH_HOST` other than github.com or a `*.ghe.com` host, it gets `GH_ENTERPRISE_TOKEN` too, which is the only one `gh` reads there. A variable whose value starts with `@` names a file that holds the token. The intake reads the variable or file at each call. An owner not listed uses `GH_TOKEN`, except in a repository that a review request trigger's `repos` lists, which uses that trigger's entry. An intake with no token of its own reads a public repository of an owner not listed with the first listed owner's token, for reads on github.com only ([why](../intake/github-polling.md#tokens)). A review request search runs with its trigger's entry ([review-requests.md](../intake/review-requests.md#token)). `priory check` refuses a key that is not a GitHub owner, two keys that differ only in case, a value that is not a variable name, and a value that `gh` reads for every call (`GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN` or `GITHUB_ENTERPRISE_TOKEN`), and warns when the variable is unset. See [github-polling.md](../intake/github-polling.md#tokens) | `{ acme = "GH_TOKEN_ACME" }` |
| `host` | string | no | the intake runs on any machine | The host name of the one machine that runs `priory intake`, such as the diocese. On any other machine, `priory intake` refuses to start and `priory check` skips the `github_tokens` warning, since that machine needs no token. `priory check` refuses a value that is not a host name. Set it only once every machine of the factory runs 1.3.26 or later: an older release refuses the unknown key and so the whole factory. See [desk.md](../daemon/desk.md#intake-banner) | `"diocese"` |
| `linear_blocker_closes` | `closed` or `released` | no | `closed` | When a Linear blocker stops blocking. `closed`: once its issue is completed or canceled. `released`: a canceled issue at once, a completed one only once one of its releases reaches a stage of type `completed`; a completed issue in no release stays open. `released` also polls Linear for releases that complete. Set it only once every machine of the factory runs 1.3.47 or later: an older release refuses the unknown key and so the whole factory. See [linear.md](../intake/linear.md#blockers) | `"released"` |
| `github_login` | string | no | the login of the intake's own `gh`, from `gh api user` | The GitHub login the runners' `gh` posts as. A comment or review by it is `own`, and one that also holds the agent marker starts no feedback task. When set, the intake never asks `gh` for its login. Set it when the intake reads GitHub as a GitHub App, whose login is its bot. `priory check` refuses a value that is not a GitHub login | `"octocat"` |
| `pre_scripts` | integer, at least 1 | no | `4` | How many `pre` scripts the intake runs at once, and apart from it the server. One trigger runs one script at a time, in the order of its events. Set it only once every machine of the factory runs 1.3.56 or later: an older release refuses the unknown key and so the whole factory. See [pre.md](../intake/pre.md#scripts-at-once) | `2` |

## `[memory]`

See [room.md](../daemon/room.md#giving-up) for what the command does at the limit.
A runner file's `memory` table sets the same key for its machine (see [runners.md](runners.md)).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `give_up_after` | duration, below `"1h"` | no | none: it waits until `--timeout` | How long `priory memory acquire` without `--timeout` waits for its grant before it exits 75 and says to run the command on CI. Set it when your repositories' CI runs the gated commands | `"10m"` |

## `[sweep]`

See [sweep.md](../daemon/sweep.md) for what the sweep removes and when the sweeper starts.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `every` | duration | no | `"10m"` | How often the built-in worktree sweep runs | `"30m"` |
| `scripts` | array of tables | no | `[]` | Scripts run when the resource they name stalls the queue, on a schedule, or both | see below |
| `after` | duration | no | `"30m"` | How long the queue stays stalled after its scripts ran before the sweeper starts | `"1h"` |
| `agent` | string | no | none: no sweeper starts | The agent of the built-in `sweep` workflow | `"implementer"` |
| `repo` | string | no | `"maxence-lefebvre/priory"` | The repository the sweeper works in and files its issue on, `owner/name` | `"owner/name"` |
| `reclaim` | size | no | 20 % of the disk, at most 40 GB | The free disk under which the sweep deletes idle tasks' build output. Below the room's disk floor, the floor applies. See [sweep.md](../daemon/sweep.md#reclaiming-build-output) | `"60GB"` |

Each entry of `scripts`:

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `run` | string | yes | | A shell command, run by `sh -c` in `PRIORY_HOME` | `"cargo clean"` |
| `when` | `memory`, `disk` or `cpu` | no, but `when` or `every` | none: it runs only on its `every` | The resource whose shortage runs it | `"disk"` |
| `every` | duration | no, but `when` or `every` | none: it runs only when `when` stalls the queue | How often it runs, counted from its last start, a stall's run included. At least `"10s"` and at most `"36500d"` | `"4h"` |
| `timeout` | duration | no | `"5m"` | How long it may run before Priory kills it | `"1m"` |

## `[repos]`

Each key is a GitHub `owner/name`, and its table holds that repository's recipes. Every key is
optional. See [Recipes](../daemon/runs.md#recipes) for when each runs and what a failure does.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `setup` | recipe | no | none | Runs after the daemon adds a task's new worktree, before its agent starts | `{ argv = ["npm", "ci"] }` |
| `resume` | recipe | no | none | Runs after the daemon adds back a worktree that a retirement removed, before the agent starts | `{ argv = ["npm", "ci", "--prefer-offline"] }` |
| `teardown` | recipe | no | none | Runs before the sweep or a retirement removes the worktree | `{ shell = "docker compose down" }` |
| `build` | array of strings | no | `["target"]` when the worktree has a `Cargo.toml`, else none | The folders, relative to the worktree, that a build regenerates. The sweep deletes them in idle worktrees when disk runs low, except a folder that holds a tracked file, a mount or a git repository. `[]` opts the repository out. `priory check` refuses an empty or absolute path, or one with `.` or `..`. See [sweep.md](../daemon/sweep.md#reclaiming-build-output) | `["target", "out"]` |
| `cloud` | boolean | no | `false` | Whether a task of the repository may start Claude cloud sessions, which push its branch before a person approves `open-pr`. Without it, the task blocks. See [cloud.md](../daemon/cloud.md#secrets) | `true` |
| `cloud_setup` | path | no | none | A script in the repository that installs what its checks need in a Claude cloud session. `priory cloud setup-script` copies it, from the default branch of Priory's clone, into the cloud environment's setup script. It holds no secret. See [cloud.md](../daemon/cloud.md#instructions-and-skills) | `"scripts/cloud-setup.sh"` |

Each recipe, `setup`, `resume` or `teardown`, is a table with exactly one of `argv` and `shell`:

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `argv` | array of strings | one of the two | | The program and its arguments. Priory execs them as they are, with no shell | `["cargo", "fetch"]` |
| `shell` | string | one of the two | | A shell command, run with `sh -c` | `"make deps && make build"` |
| `timeout` | duration | no | `command_timeout` | How long it may run before Priory kills it with its process group | `"15m"` |

```toml
[repos."owner/name"]
setup = { argv = ["npm", "ci"], timeout = "15m" }
resume = { argv = ["npm", "ci", "--prefer-offline"] }
teardown = { shell = "docker compose down --remove-orphans" }
```

## `[kit]`

A kit repository whose skills, instructions and memories every run gets, before the factory's own.
See [skills.md](../daemon/skills.md#a-kit-repository) for when each runner fetches it.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `repo` | string | yes | | The repository, as `git fetch` takes it: a URL or a path. A relative path starts at the factory folder | `"git@github.com:owner/abbey.git"` |
| `ref` | string | no | `"HEAD"`: the default branch | The branch, tag or commit to fetch | `"main"` |
| `skills` | path | no | `"skills"` | The skills folder inside the repository | `"skills"` |
| `instructions` | path | no | `"instructions.md"` | The instructions file inside the repository | `"claude/CLAUDE.md"` |
| `memories` | path | no | `"memories"` | The memories folder inside the repository | `"memories"` |
| `index` | path | no | none: no index is written | Without `[memories]`: the index file of the memories that each `open-memories-pr` pull request writes, for an interactive session to import | `"claude/MEMORY.md"` |
| `every` | duration | no | `"5m"` | How often each runner fetches the ref again | `"10m"` |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `repo` | string | yes | | The repository, as `git fetch` takes it: a URL or a path. A relative path starts at the factory folder | `"git@github.com:owner/scriptorium.git"` |
| `ref` | string | no | `"HEAD"`: the default branch | The branch, tag or commit to fetch | `"main"` |
| `path` | path | no | `"memories"` | The memories folder inside the repository | `"facts"` |
| `index` | path | no | none: no index is written | The index file of the memories that each `open-memories-pr` pull request writes, for an interactive session to import | `"MEMORY.md"` |
| `every` | duration | no | `"5m"` | How often each runner fetches the ref again | `"10m"` |

A missing folder gives nothing. Each path is relative and stays inside the repository. A runner
checks out only `path`. An `index` inside the memories folder must be named `MEMORY.md`. When `repo`
is the kit's, an `index` must not be the kit's `instructions` file or sit under its `skills` folder. The kit's own
`memories` folder still counts.

With `[memories]`, an `open-memories-pr` code step writes accepted memories to `path` in this
repository, on a branch based on `ref`, and opens a pull request onto it, in place of the kit.

## `[search]`

See [search.md](../daemon/search.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `tldr` | string | no | none: no summarizer runs | The agent whose model writes a new task's TL;DR. It needs `harness = "claude-code"` | `"reviewer"` |
| `embeddings` | boolean | no | `false` | Whether search compares embeddings as well as keywords | `true` |
| `model` | string | no | `"sentence-transformers/all-MiniLM-L6-v2"` | The embedding model Priory runs in process, a Hugging Face repository | |
| `command` | string | no | | A command that reads text on stdin and prints a JSON array of floats, instead of `model` | `"./embed.sh"` |

## `[review]`

See [guides.md](../daemon/guides.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `guide` | string | no | `haiku` with the harness's default effort | The agent whose `model` and `effort` write a pull request's review guide. It needs `harness = "claude-code"`. Its other keys are unused: the run has no tools, no MCP server and no secret | `"reviewer"` |

## `[log]`

Where the intake publishes its events and the daemon reads them. See
[routing.md](../daemon/routing.md) and
[ADR 0002](../adr/0002-a-factory-chooses-herdr-bus-or-postgres-for-its-event-log.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `backend` | `"herdr-bus"` or `"postgres"` | no | `"herdr-bus"` | The store. `"herdr-bus"` is the SQLite file `HERDR_BUS_DB` names. `"postgres"` is a database several machines share, and needs a `priory` built with `--features postgres` | `"postgres"` |
| `url_env` | string | no | `"PRIORY_LOG_URL"` | The environment variable that holds the Postgres connection string, a libpq URL such as `postgresql://user:password@host/db`. The file never holds the string itself | `"PRIORY_LOG_URL"` |
| `timeout` | duration | no | `"10s"` | How long one Postgres call waits on the database before the log counts as unreachable. See [runners.md](../daemon/runners.md#a-runner-cut-off-from-the-log) | `"30s"` |

Priory creates the tables `priory_log_messages` and `priory_log_cursors` on first connect. It uses
TLS when the server offers it and the machine's root certificates trust it; add `sslmode=require`
to the URL to refuse a plain connection.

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
| Hold | at most 3 connections at once: the intake's one, and two spare for a restart |

The SQL turns on row security on both tables, adds a policy that leaves every other role's access
as it was, and adds restrictive policies for `ROLE`. The tables' owner skips row security. Running it again
on a role an older version made takes away its table-wide `INSERT`, and lets it publish the message
types added since, such as `factory.intake.debounced`. Rerun it after each upgrade: a role made by
an older version refuses a newer type, and the intake stops with an error that names this command.
Rerun it before an upgrade that adds `github.pull_request.conflicted` and
`github.pull_request.conflict_ended`. A role that refuses those two does not stop the intake: it
goes on without them, prints a line that names this command once per type, and no gate wakes its
worker on a conflict (see [pull-requests.md](../intake/pull-requests.md#merge-conflicts)).
The processes that connect as the tables' owner, such as a hub's, need no change.

On Postgres, `timeout` bounds the connect, sets the server's `statement_timeout` and
`idle_in_transaction_session_timeout`, and sets `tcp_user_timeout` on the socket. A session whose
link hangs mid-publish ends after `timeout`, and frees the publish lock for the other runners. TCP keepalives probe a quiet connection after 10 seconds, every
10 seconds, 3 times. A call that gets no answer within `timeout`, such as over an ssh tunnel that
hangs, is given up on.

## `[upgrade]`

The releases the daemon installs by itself, and when. See [upgrades.md](../daemon/upgrades.md) for
how, and [How to upgrade Priory automatically](../upgrading-automatically.md) to turn it on.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `channel` | `"patch"` or `"minor"` | yes | | `patch` takes releases of the running major and minor version, `minor` those of the running major version. Neither takes a pre-release or an older version | `"patch"` |
| `every` | duration | no | `"1h"` | How often the daemon looks for a release. At least `"10m"` | `"6h"` |
| `units` | list of two strings | no | `["priory-daemon.service", "priory-intake.service"]` | The systemd user units of the daemon and the intake, in that order | `["acme-daemon.service", "acme-intake.service"]` |
| `not_during` | table | no | it may upgrade at any time | When the daemon never upgrades. See below | |

### `[upgrade.not_during]`

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `from` | `HH:MM` | yes | | When it starts | `"09:00"` |
| `until` | `HH:MM` | yes | | When it ends: the next day when it is not after `from` | `"19:00"` |
| `days` | list of weekdays | no | every day | The days it starts on: `mon`, `tue`, `wed`, `thu`, `fri`, `sat`, `sun` | `["mon", "fri"]` |
| `timezone` | string | no | the machine's own | The IANA zone of the hours | `"Europe/Paris"` |

## `[telemetry]`

See [trace.md](../daemon/trace.md), [metrics.md](../daemon/metrics.md) and, for backends, [How to send traces to an OpenTelemetry backend](../sending-traces-to-opentelemetry.md) and [How to send metrics to an OpenTelemetry backend](../sending-metrics.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `otlp` | string | yes | | The OTLP/HTTP base URL. Spans go to its `/v1/traces` | `"http://127.0.0.1:4318"` |
| `headers_env` | string | no | no headers | The environment variable that holds the headers each request carries, as `key1=value1,key2=value2` with URL-encoded values. The daemon refuses to start when it is unset, empty or malformed. `priory check` refuses a value that is not a variable name. No run, hook, `.envrc` or command the daemon starts gets the variable, even under its standard name. An agent gets it only through a secret it names whose `env` and `as` both name the variable ([secrets.md](../daemon/secrets.md#the-factorys-own-secrets)). Screens hide its value | `"OTEL_EXPORTER_OTLP_HEADERS"` |
| `metrics` | list of strings | no | `[]`: no metric is sent | The metric groups each process sends to `<otlp>/v1/metrics`. The groups are `process`, `log`, `runs`, `intake`, `work` and `room`, listed in [the metrics reference](metrics.md). `PRIORY_METRICS` replaces it for one process. See [metrics.md](../daemon/metrics.md) | `["process", "log", "runs", "intake", "work", "room"]` |
| `metrics_every` | duration | no | `"60s"` | How often a process samples its groups and sends one request. At least `"10s"` | `"30s"` |
| `metrics_cap` | integer | no | `1000` | The data points a process sends per minute at most, over a rolling minute. At least 1 | `500` |

## `[notify]`

See [serve.md](../daemon/serve.md#desktop-notifications).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `desktop` | boolean | no | `false` | Whether the daemon runs `notify-send` with the title of each new next item on the desk that is an ask or an alarm | `true` |

## `[desk]`

See [serve.md](../daemon/serve.md#repeats).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `repeat` | duration | no | `"30m"` | How long an unacknowledged alarm waits before it notifies again, each time, and an unacknowledged ask before its one repeat. At least `"1m"` | `"1h"` |

## `[sessions]`

See [outbox.md](../daemon/outbox.md#dialogs-the-daemon-answers).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `resume` | `"summary"` or `"full"` | no | `"summary"` | How Claude Code resumes a session it offers to resume from a summary: from the summary, or the full session as it was | `"full"` |
| `dialog_timeout` | duration | no | `"1h"` | How long a dialog may hold a run's prompts back before the daemon ends the run and blocks its task | `"30m"` |

## `[attention]`

See [trace.md](../daemon/trace.md#attention-notices).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `notice` | number above 0, at most 1 | no | none: no notice | The share of the week's person-minutes past which the tasks of one trigger that should have been no-ops post one `attention` report, once per trigger and week | `0.1` |
| `notice_minutes` | number, 0 or more | no | `60` | The person-minutes the week must total before a notice posts | `120` |

## `[serve]`

See [serve.md](../daemon/serve.md) for what the server does, and [serve.md](serve.md) for its
endpoints. With no `[serve]` table, nothing listens.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `listen` | string | no | `"127.0.0.1:7340"` | The IP address and port to listen on. A host name is refused | `"127.0.0.1:8080"` |
| `token_env` | string | no | `"PRIORY_TOKEN"` | The environment variable that holds the token clients send. Never the token itself | `"PRIORY_WEB_TOKEN"` |
| `web` | boolean | no | `true` | Serve the web view's files as well as `/api`. `false` serves only `/api` | `false` |
| `public` | boolean | no | `false` | Allow a `listen` address beyond this machine | `true` |
| `extension_origins` | array of strings | no | `[]` | The browser extensions whose pages may write, each an exact origin: `chrome-extension://` and the extension's 32-letter id, such as the [GitHub extension](../adapters/github.md)'s. They still send the token. `priory check` refuses any other value | `["chrome-extension://ekngedcpijdeijlmffkeehilmafoikkm"]` |
| `terminal` | string | no | `"watch"` | What a token holder may do with a run's terminal. `"watch"` serves its screen at [`/api/runs/{id}/screen`](serve.md#run-screen); `"type"` also lets a token holder take its [keyboard](serve-writes.md#keyboard) and type into it, past the tool guard; `"off"` serves none | `"off"` |
| `redact_env` | array of strings | no | `[]` | More environment variables whose values the screen hides, besides the token and the factory's other secrets. Evidence is also searched for their values ([evidence.md](../daemon/evidence.md#never-secrets)) | `["OPENAI_API_KEY"]` |
| `url` | string | no | none | The address a person opens the server at, `http://` or `https://` and a host. The Evidence section of a pull request body links each item to the task page under it. Without it, the section holds captions alone. `priory check` refuses another shape with `` `[serve] url` "<url>" is not an address: write it as https://host:port `` | `"https://runner.example.ts.net:7340"` |

The screen is redacted on a best effort basis: whoever holds the token may read what an agent's
screen shows. See [serve.md](../daemon/serve.md#a-runs-screen) for what it hides.

`public = true` exposes the factory's state to the network the address reaches. Whether a machine
may do that is the factory owner's choice, per machine. The server speaks plain HTTP, with no TLS.

## `[webhooks.github]`

See [webhooks.md](../intake/webhooks.md) for what a delivery publishes, and [serve-writes.md](serve-writes.md#post-hooksgithub)
for the endpoint. With this table, the server takes GitHub deliveries at `POST /hooks/github`.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `secret_env` | string | no | `"PRIORY_GITHUB_WEBHOOK_SECRET"` | The environment variable that holds the webhook's secret. Never the secret itself | `"GITHUB_WEBHOOK_SECRET"` |

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.linear]`

See [webhooks.md](../intake/webhooks.md#linear) for what a delivery publishes, and
[serve-writes.md](serve-writes.md#post-hookslinear) for the endpoint. With this table, the server takes Linear
deliveries at `POST /hooks/linear`.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `secret_env` | string | no | `"PRIORY_LINEAR_WEBHOOK_SECRET"` | The environment variable that holds the webhook's signing secret. Never the secret itself | `"LINEAR_WEBHOOK_SECRET"` |

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.sentry]`

See [sentry.md](../intake/sentry.md) for what a delivery publishes, and
[serve-writes.md](serve-writes.md#post-hookssentry) for the endpoint. With this table, the server takes Sentry
deliveries at `POST /hooks/sentry`. A [`sentry` trigger](triggers.md#sentry) needs it.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `secret_env` | string | no | `"SENTRY_CLIENT_SECRET"` | The environment variable that holds the Sentry integration's Client Secret. Never the secret itself | `"PRIORY_SENTRY_SECRET"` |

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.cloudwatch]`

See [cloudwatch.md](../intake/cloudwatch.md) for what a delivery publishes and how to set up
EventBridge, and [serve-writes.md](serve-writes.md#post-hookscloudwatch) for the endpoint. With this table, the
server takes CloudWatch alarm state changes from an EventBridge API destination at
`POST /hooks/cloudwatch`. A [`cloudwatch` trigger](triggers.md#cloudwatch) needs it.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `secret_env` | string | no | `"CLOUDWATCH_WEBHOOK_SECRET"` | The environment variable that holds the value of the EventBridge connection's API key, `X-Priory-Webhook-Token`. Never the value itself | `"PRIORY_CLOUDWATCH_SECRET"` |

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.honeycomb]`

See [honeycomb.md](../intake/honeycomb.md) for the payload template and what a delivery publishes,
and [serve-writes.md](serve-writes.md#post-hookshoneycomb) for the endpoint. With this table, the server takes
Honeycomb deliveries at `POST /hooks/honeycomb`. A [`honeycomb` trigger](triggers.md#honeycomb)
needs it.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `secret_env` | string | no | `"HONEYCOMB_WEBHOOK_SECRET"` | The environment variable that holds the Honeycomb webhook recipient's Shared Secret. Never the secret itself | `"PRIORY_HONEYCOMB_SECRET"` |

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.figma]`

See [figma.md](../intake/figma.md) for what the passcode proves, how to create the webhook and what
a delivery publishes, and [serve-writes.md](serve-writes.md#post-hooksfigma) for the endpoint. With this table,
the server takes Figma deliveries at `POST /hooks/figma`. A [`figma` trigger](triggers.md#figma)
needs it.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `secret_env` | string | no | `"FIGMA_WEBHOOK_PASSCODE"` | The environment variable that holds the passcode the Figma webhook was created with. Never the passcode itself | `"PRIORY_FIGMA_PASSCODE"` |

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[webhooks.intercom]`

See [intercom.md](../intake/intercom.md) for what a notification publishes, and
[serve-writes.md](serve-writes.md#post-hooksintercom) for the endpoint. With this table, the server takes Intercom
notifications at `POST /hooks/intercom` and answers `HEAD` there. An
[`intercom` trigger](triggers.md#intercom) needs it.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `secret_env` | string | no | `"INTERCOM_CLIENT_SECRET"` | The environment variable that holds the Intercom app's client secret. Never the secret itself | `"PRIORY_INTERCOM_SECRET"` |
| `workspace` | string | yes | | The workspace id whose notifications Priory takes, a notification's `app_id`. Notifications from other workspaces get `202` and publish nothing | `"a86dr8yl"` |

`priory serve` and `priory daemon` refuse to start while that variable is unset or empty.

## `[slack.shortcut]`

See [slack.md](../intake/slack.md#message-shortcut) for what the shortcut does and how to set up
its Slack app. With this table, `priory intake` holds a Socket Mode connection to Slack.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `token_env` | string | no | `"SLACK_APP_TOKEN"` | The environment variable that holds the app-level token (`xapp-`). Never the token itself | `"PRIORY_SLACK_APP_TOKEN"` |
| `users` | array of strings | yes | | The Slack user ids allowed to queue a task. Slack's profile menu shows yours under "Copy member ID" | `["U0123ABCD"]` |

`priory intake` refuses to start while that variable or `SLACK_BOT_TOKEN` is unset or empty.

## `[asks]`

See [asks.md](../daemon/asks.md) for when the daemon runs the `deliver` command and how it retries,
and [tools.md](tools.md#commands-an-answer-runs) for the commands an answer runs.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `deliver` | string | no | none: an answer is only stored | The command that delivers an outside ask's answer or dismissal to the session that asked, relative to the factory folder. It gets who decided in `PRIORY_ANSWERED_BY`: `person`, `session:<name>` or `agent:<name>`. `priory check` refuses one that is not an executable file | `"adapters/herdr/deliver"` |
| `targets` | table of strings | no | none: only `worktree` | The folders, by name, where an answer can run an agent's ask command besides the task's worktree, relative to the factory folder or absolute | `{ ops = "../ops" }` |

## `[auto_answer]`

See [waits.md](../daemon/waits.md#the-audit-sample) for what the daemon does with the sample.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `audit` | integer, at least 1 | no | `10` | One ask in this many that the daemon would answer by a task's `auto_answer` level goes to a person instead, with its confidence hidden until they answer | `20` |

## `[autopilot]`

See [waits.md](../daemon/waits.md#autopilot) for what `priory autopilot` answers while it is on.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `approve_plans` | array of strings | no | `[]`: no plan | The workflows whose green plans autopilot approves for a task with `intervention = "plan"`. `priory check` refuses a workflow where every green plan leads to a person, to a batch, or to an irreversible step before a person decides again, and any workflow in a factory with no `critic` | `["implement"]` |
| `timezone` | string | no | the machine's zone | The IANA zone that `--until HH:MM` and the default end, 08:00, are read in | `"Europe/Paris"` |

## `[runs]`

See [sessions.md](../daemon/sessions.md#opening-a-run-when-it-starts) for when the daemon runs the
`attach` command.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `attach` | string | no | none: no run opens by itself | The command that opens a new run of a step with `attach = true`, relative to the factory folder. It gets the task id and the run id as its arguments. `priory check` refuses one that is not an executable file | `"adapters/herdr/attach"` |

## `[keep]`

A kept run is a run of a step with `keep = true` that ended asleep while its agent process stays.
See [sessions.md](../daemon/sessions.md#kept-runs).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `max` | integer | no | `2` | The most kept runs a runner holds at once. Past it, the longest idle process stops | `3` |
| `idle` | string | no | `"8h"` | How long a kept run may stay idle before its process stops | `"4h"` |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `workflow` | string | yes | | The workflow a request starts when it names none, by file name. It is always [requestable](workflows.md#top-level-keys) | `"groom"` |
| `band` | string | no | none, as `priory request` without `--band` | The band of a request that names none | `"today"` |

## `[batch]`

What `priory batch add` starts: the planning workflow, and the workflow of each entry's task. See
[batches.md](../daemon/batches.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `workflow` | string | yes | | The planning task's workflow, by file name. It needs a human step right after a model step: the go | `"plan-batch"` |
| `entries` | string | no | `[request] workflow` | The workflow each entry's task runs | `"implement"` |
| `rollout` | integer, at least 1 | no | no window | How many pull requests a batch may open in a day before its new entries wait to start. See [runs.md](../daemon/runs.md#rollout-window) | `4` |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `commands` | array of tables | no | `[]` | Shell commands, each a guard of its own name | see below |
| `tools` | array of strings | no | `[]` | MCP tools, each a guard named as written: a full name, or a prefix ending in `*`. `guard.allow` names the pattern, such as `mcp__stripe__*` | `["mcp__stripe__create_refund", "mcp__pagerduty__*"]` |
| `caps` | table of tables | no | no cap | Write caps by guard name, built-in or from this table. Each counts every call of the guard that a workflow's or step's `guard.allow` grants (see [guard.md](../daemon/guard.md#write-caps)) | see below |

Each entry of `commands`:

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `name` | string | yes | | The guard's name, which no other guard has | `"fly-deploy"` |
| `run` | array of strings | yes | | The program, then the first words after its options | `["fly", "deploy"]` |
| `flags` | array of strings | no | `[]` | When set, the command matches only with one of these options | `["--prod"]` |

Each entry of `caps`, keyed by the guard's name, needs one key or both:

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `max_per_task` | integer, at least 1 | no | no cap | The most calls of the guard in one task, across all its steps, runs and generations | `3` |
| `max_per_day` | integer, at least 1 | no | no cap | The most calls of the guard since local midnight on the runner, across the tasks that the same trigger requested, in any workflow and step | `10` |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `repos` | array of strings | no | `[]`: nothing is screened | The GitHub repositories to keep the terms out of, each `owner/name`, in any case | `["acme/widgets"]` |
| `terms` | array of tables | no | `[]`: nothing is screened | The terms, in labelled groups | see below |

Each entry of `terms` needs `text` or `regex`, or both:

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `label` | string | yes | | The name a refusal gives in place of the term. Used once, and holds no term itself | `"ticket-id"` |
| `text` | array of strings | no | `[]` | Literal strings, matched in any case. An end that is a letter, a digit or `_` matches only at a word's edge, so `acme` does not match `acme_x`: use `regex` for that | `["acme-internal"]` |
| `regex` | array of strings | no | `[]` | Regexes, in the [regex crate's syntax](https://docs.rs/regex/latest/regex/#syntax), matched one line at a time | `['\bACME-\d+']` |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `task` | number | no | no cap | Dollars one task may spend. Past it, the task is held with an ask to raise the cap or stop | `5.0` |
| `day` | number | no | no cap | Dollars the factory may spend in a local day. Past it, a running task is held with an ask, and new runs wait | `50.0` |
| `week` | number | no | no cap | Dollars the factory may spend in a week from Monday 00:00 local time, as `day` | `200.0` |
| `lanes` | table of tables | no | no lane cap | Each lane's `task`, `day` and `week` caps, by its `<team>/<theme>` name. A lane's `day` or `week` cap only holds new runs | `{ "core/intake" = { day = 10.0 } }` |
| `usage` | table of tables | no | no usage cap | Usage caps on the Claude plan, by window. See [`[caps.usage.<window>]`](#capsusagewindow) | |

Each dollar cap is a number above zero. A run can overshoot a cap by one turn. A factory with a
dollar cap needs `prices.toml` beside `factory.toml`, which prices each model the transcripts name (see
[trace.md](../daemon/trace.md#costs)):

<!-- example: factory/prices.toml -->
```toml
# Dollars per million tokens of each kind, by the model name the transcript gives.
["claude-sonnet-5-5"]
input = 3.0
output = 15.0
cache_read = 0.3
cache_write = 3.75

["claude-haiku-5-5"]
input = 1.0
output = 5.0
cache_read = 0.1
cache_write = 1.25
```

### `[caps.usage.<window>]`

A ceiling on the Claude plan's usage, in percent of one window: `five_hour` or `seven_day`. New
Claude runs wait while the reading is at today's ceiling or above, or stale. See
[Usage caps](../daemon/spend.md#usage-caps).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `ceiling` | number or table | yes | | The percent of the window at which new runs wait, 1 to 100. A table gives one percent per weekday, keyed `mon` to `sun`. A day the table leaves out takes the nearest earlier day's percent. `priory budget set` overrides it for one budget day | `40`, `{ tue = 20, fri = 80 }` |
| `day_starts` | string | no | `"00:00"` | When a budget day starts, `HH:MM` in the runner's time zone. It picks the weekday of a `ceiling` table and ends a `priory budget set` | `"06:00"` |
| `stale` | string | no | `"wait"` | What a missing, unreadable, malformed or stale reading does: `"wait"` holds new runs, `"start"` holds nothing. With `"start"`, a stale reading at the ceiling or above still holds until its window's reset passes. See [spend.md](../daemon/spend.md#when-new-runs-wait) | `"start"` |
| `source` | table | no | the snapshot file | A JSON file to read instead of `~/.cache/over9k/usage/claude.json`: `file`, absolute or under `~/`; `used`, the field of the used percent; `at`, the field of the reading's time in Unix seconds; and optionally `resets`, the field of the window's reset time. A field is written `.seven_day.used_percentage`. A field holds a number or a string of one. A time above 100000000000 is read as milliseconds. A field that holds anything else is an error that names the file and the field. When the source has no reading, the cap reports the source's error | `{ file = "~/usage.json", used = ".week.pct", at = ".at" }` |
| `max_age` | duration | no | `"10m"` | How old a reading may be. Past it, the reading is stale. `1m` at least | `"15m"` |
| `when` | table | no | always | When the cap holds. It takes the `days`, `hours` and `timezone` of a runner filter's [`when`](runners.md), in the runner's own time zone without `timezone`. Outside it, the cap holds nothing | `{ days = ["mon", "tue", "wed", "thu", "fri"], hours = "08:00-18:00" }` |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `deadline` | duration | no | `"15m"` | How long from the `consult` call to its report, the wait for room included. Past it, the daemon ends the investigator's task, queued or running | `"10m"` |
| `cap` | number | no | `0.5` | Dollars one consult may cost. The daemon prices the investigator's tokens each second and ends its run once they cost this much | `0.25` |
| `per_task` | integer | no | `5` | How many consults one task may make | `3` |
| `allow` | table of arrays | no | nobody consults | Each asking agent's investigators, by the asking agent's name. An agent with no line gets no `consult` tool | `{ implementer = ["sentry"] }` |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `read_only` | string | no | | Where the service enforces that the server only reads. Priory cannot check it; `priory check --explain` prints it for review | `"The token has the org:read and event:read scopes only."` |

## `[sandboxes.<name>]`

A jail a workflow turns on with [`sandbox`](workflows.md#top-level-keys). Each run of the workflow
starts its agent in it, and sees only its worktree, its clone's git folder, its harness's own home,
what Priory gives it and the paths below, each at the same path as outside. See
[sandboxes.md](../daemon/sandboxes.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `kind` | string | yes | | `"bwrap"`: a bubblewrap jail. It needs Linux and the `bwrap` program | `"bwrap"` |
| `read` | array of paths | no | none | Paths bound read-only, each absolute or under `~/`. A missing path is skipped | `["~/.cargo", "~/.rustup"]` |
| `write` | array of paths | no | none | Paths bound read-write, each absolute or under `~/`. A missing path is skipped | `["~/.cache/sccache"]` |
| `env` | array of strings | no | none | The daemon's variables the run keeps, by name, beside `PATH`, `LANG`, `TERM`, `HOME`, `XDG_RUNTIME_DIR` and Priory's own | `["RUSTC_WRAPPER", "SCCACHE_DIR"]` |

```toml
[sandboxes.jail]
kind = "bwrap"
read = ["~/.cargo", "~/.rustup", "~/.gitconfig"]
write = ["~/.cache/sccache"]
env = ["RUSTC_WRAPPER", "SCCACHE_DIR"]
```

## `[secrets.<name>]`

A secret an agent or a step can get. The factory names the variable of the daemon's environment
that holds it, never its value. An agent names it in [`secrets`](agents.md#frontmatter-keys), a step
in [`secrets`](workflows.md#step-keys). See [secrets.md](../daemon/secrets.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `env` | string | yes | | The variable of the daemon's environment that holds the value. Every run starts without it | `"PRIORY_GH_REVIEW"` |
| `as` | string | yes | | The variable the run gets the value under. It cannot be one of the daemon's own secret variables, such as `PRIORY_TOKEN` | `"GH_TOKEN"` |
| `repos` | array of strings | no | every repository | The repositories, each `owner/name` in any case, whose tasks' runs get it. `priory check` warns about an entry that no `[repos]` key, trigger or sweep names | `["owner/name"]` |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `secrets` | array of strings | yes | | The declared [secrets](#secretsname) every staged irreversible run gets, and only these. `priory check` refuses a name the factory does not declare, and two names under one `as` | `["github-read"]` |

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

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `run` | string | yes | | The command, run with `sh -c` in the factory's folder. It reads the question as JSON on stdin and prints the answer as JSON | `"python3 jev.py"` |
| `key_env` | string | yes | | The environment variable that holds the model's key. Never the key itself. The command sees it, `PATH` and `HOME`, and no other variable | `"TYPESAFE_API_KEY"` |
| `evaluation` | string | yes | | The file of labeled cases, relative to the factory's folder. See [Labeled cases](#labeled-triage-cases) | `"triage.eval.toml"` |
| `agreement` | number | no | `0.9` | The least share of labeled cases the model must sort as the person did, from 0.5 to 1 | `0.9` |
| `threshold` | number | no | `0.9` | The least probability of an answer that Priory acts on, from 0.5 to 1 | `0.95` |
| `timeout` | duration | no | `"5s"` | How long one call may run, at most `30s` | `"3s"` |
| `daily_calls` | integer | no | `200` | The most calls the daemon makes in a local day | `500` |

### Labeled triage cases

The `evaluation` file holds `[[cases]]`, at least 10, with at least 3 of each class:

| Key | Type | Required | Meaning | Example |
| --- | ---- | -------- | ------- | ------- |
| `name` | string | yes | A name, unique in the file | `"thanks"` |
| `kind` | string | no | The event type; `github.pull_request.comment` when unset | `"github.pull_request_review_comment"` |
| `body` | string | yes | What the person wrote | `"Thanks, looks good."` |
| `label` | string | yes | `trivial`, `nothing-to-do` or `persons-call` | `"nothing-to-do"` |
| `why` | string | no | Why the person gave that class, for a reader | |

## `[decisions.intake]`

A decision model that drops a trigger's task request as noise, or sets its band, before the request
starts a task. Only a trigger with [`decision = "intake"`](triggers.md#keys-every-trigger-takes) asks
it. Its answers count only after `priory calibrate intake` measured it on a person's labeled
requests. See [decisions.md](../daemon/decisions.md#intake).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `run` | string | yes | | The command, as triage's `run` | `"python3 jev.py"` |
| `key_env` | string | yes | | The environment variable that holds the model's key, as triage's `key_env` | `"TYPESAFE_API_KEY"` |
| `evaluation` | string | yes | | The file of labeled requests, relative to the factory's folder. See [Labeled intake cases](#labeled-intake-cases) | `"intake.eval.toml"` |
| `agreement` | number | no | `0.9` | The least share of labeled requests the model must decide as the person did, from 0.5 to 1 | `0.9` |
| `threshold` | number | no | `0.9` | The least probability of a `noise` or `band` answer that Priory acts on, from 0.5 to 1 | `0.95` |
| `timeout` | duration | no | `"5s"` | How long one call may run, at most `30s` | `"3s"` |
| `daily_calls` | integer | no | `200` | The most intake calls the daemon makes in a local day, apart from triage's | `500` |

### Labeled intake cases

The `evaluation` file holds `[[cases]]`, at least 10, with at least 3 noise and 3 not noise:

| Key | Type | Required | Meaning | Example |
| --- | ---- | -------- | ------- | ------- |
| `name` | string | yes | A name, unique in the file | `"heartbeat"` |
| `kind` | string | yes | The source event's type | `"sentry.issue.created"` |
| `title` | string | yes | The request's title | `"Heartbeat ok"` |
| `text` | string | no | The request's text | `"The nightly check passed."` |
| `noise` | boolean | yes | Whether the request should start no task | `true` |
| `band` | string | when not noise | The band a person gave it, one of the factory's | `"now"` |
| `why` | string | no | Why the person labeled it so, for a reader | |

## `[decisions.asks]`

A decision model that must say a person would pick an agent's recommendation before the daemon
answers an ask by its task's [`auto_answer`](triggers.md#auto_answer) level. Its answers count only
after `priory calibrate asks` measured it on a person's labeled asks. See
[decisions.md](../daemon/decisions.md#asks).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `run` | string | yes | | The command, as triage's `run` | `"python3 jev.py"` |
| `key_env` | string | yes | | The environment variable that holds the model's key, as triage's `key_env` | `"TYPESAFE_API_KEY"` |
| `evaluation` | string | yes | | The file of labeled asks, relative to the factory's folder. See [Labeled asks cases](#labeled-asks-cases) | `"asks.eval.toml"` |
| `agreement` | number | no | `0.9` | The least share of labeled asks the model must answer as the person picked, from 0.5 to 1 | `0.9` |
| `threshold` | number | no | `0.9` | The least probability of a `yes` that Priory acts on, from 0.5 to 1 | `0.95` |
| `timeout` | duration | no | `"5s"` | How long one call may run, at most `30s` | `"3s"` |
| `daily_calls` | integer | no | `200` | The most asks calls the daemon makes in a local day, apart from the other points' | `500` |

### Labeled asks cases

The `evaluation` file holds `[[cases]]`, at least 10, with at least 3 picked and 3 not picked:

| Key | Type | Required | Meaning | Example |
| --- | ---- | -------- | ------- | ------- |
| `name` | string | yes | A name, unique in the file | `"rename-flag"` |
| `question` | string | yes | The ask's question | `"Rename --fmt to --format?"` |
| `options` | array of strings | yes | The ask's options | `["yes", "no"]` |
| `recommendation` | string | yes | The option the agent recommended, one of `options` | `"yes"` |
| `tradeoff` | string | no | The ask's trade-off | `"Scripts that pass --fmt break"` |
| `picked` | boolean | yes | Whether the person picked the recommendation | `true` |
| `why` | string | no | Why the person picked as they did, for a reader | |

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
