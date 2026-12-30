# Benchmark cases

A case is a past task captured into a folder by `priory bench capture`
([bench.md](../daemon/bench.md)). `priory bench replay` plays a captured case again under another
configuration; it refuses a [mined case](#mined-cases), which records no model step. Keep
each case in `benchmarks/cases/<name>/` of the factory, and commit it with the factory once a
person has read it. Seal a bank of mined cases before you commit it, as
[the sealed slice](#the-sealed-slice) says.

| File | Holds | Schema |
| ---- | ----- | ------ |
| `case.toml` | The task, its request, where a replay starts and ends, its gaps and its real history | [`config/case.json`](../schemas/config/case.json) |
| `gh/<n>.toml` | One `gh` command the task's agent ran before the first irreversible step, with what it printed. Numbered from `001`, in the order the agents ran them | [`config/case-gh.json`](../schemas/config/case-gh.json) |
| `answers.toml` | The answer a person gave at each human step before the first irreversible step. Absent when there was none | [`config/case-answers.json`](../schemas/config/case-answers.json) |

Each file starts with a `#:schema` line, so an editor validates it as you fill a gap by hand.

## `case.toml`

| Key | Type | Required | Meaning | Example |
| --- | ---- | -------- | ------- | ------- |
| `workflow` | string | yes | The workflow the task ran | `"groom"` |
| `key` | string | yes | What the task worked on, prefixed by its source | `"github:owner/repo#42"` |
| `repo` | string | no | The repository of the task's worktree, as `owner/name` | `"owner/repo"` |
| `start` | string | yes | The commit the task's worktree was created from, its `base_sha` | `"280754dd..."` |
| `ends_at` | string | yes | The first irreversible step the task reached. A replay ends there and never runs it. For a `failed` or `blocked` task that reached none, the step it stopped at | `"open-pr"` |
| `partial` | boolean | yes | Whether `gaps` names anything | `true` |
| `gaps` | array of strings | yes | What the capture could not keep, one line each | `["run 2: its transcript is gone"]` |
| `request` | table | no | The first message the inbox routed to the task: `type`, `subject` and `data`, with its null fields left out | |
| `reference.path` | array of strings | yes | Every step the task finished, in order, each as `step:outcome` | `["groom:red", "approve-plan:approved"]` |
| `reference.labels` | array of strings | yes | The task's outcome labels that no `priory label --clear` withdrew | `["marked-wrong"]` |
| `spent` | array of tables | no | What each model step before `ends_at` spent, in order. A replay's estimate prices it. Absent in a case captured before Priory recorded it | |
| `spent[].step` | string | yes | The model step | `"groom"` |
| `spent[].model` | string | no | The model the run reported | `"claude-sonnet-5-5"` |
| `spent[].minutes` | integer | yes | How long the step took, in whole minutes rounded up, at least 1 | `4` |
| `spent[].tokens` | table | no | The step's `input`, `output`, `cache_read` and `cache_write` tokens. Absent when Priory could not read them | `{ input = 3, output = 812, cache_read = 40210, cache_write = 2210 }` |
| `mined` | table | no | For a case `priory cases mine` made: the commit and the tests it hides. Absent in a captured case | |
| `mined.commit` | string | yes | The commit whose tests the case hides. `start` is its parent | `"9f1c..."` |
| `mined.kind` | string | yes | `fails` when a hidden test fails at `start`, `compile` when `start` does not build them | `"compile"` |
| `mined.tests` | array of tables | yes | The hidden tests, one entry per cargo target | |
| `mined.tests[].package` | string | yes | The cargo package | `"priory-core"` |
| `mined.tests[].target` | array of strings | yes | The flags that pick the target | `["--test", "runtime"]` |
| `mined.tests[].names` | array of strings | yes | The test functions' names | `["a_held_task_waits"]` |

## `gh/<n>.toml`

| Key | Type | Required | Meaning | Example |
| --- | ---- | -------- | ------- | ------- |
| `run` | integer | yes | The run whose agent ran the command | `1` |
| `step` | string | yes | That run's step | `"groom"` |
| `args` | array of strings | yes | The command's arguments after `gh` | `["issue", "view", "42", "--json", "title,body"]` |
| `output` | string | yes | What the command printed, as the transcript holds it | `'{"title":"Add a widget"}'` |

## `answers.toml`

| Key | Type | Required | Meaning | Example |
| --- | ---- | -------- | ------- | ------- |
| `answers` | array of tables | yes | One entry per answered ask of a human step, in order | |
| `answers[].step` | string | yes | The human step | `"approve-plan"` |
| `answers[].answer` | string | yes | The option or text the person answered | `"approved"` |

## Mined cases

`priory cases mine` ([cli.md](cli.md#priory-cases)) makes a case from a past commit that added
Rust tests. No model runs, but the miner builds and runs the old commits' code as you, with no
sandbox. The case's folder holds `case.toml` and `hidden.patch`: the commit's test lines as a
patch on `start`. A replay's worktree never holds them, and only a scorer applies them.

The hidden lines are the commit's changes to test files, and its changes inside `#[cfg(test)]`
items of other Rust files. A test file is under a `tests` folder or is named `tests.rs`,
`*_tests.rs` or `*_test.rs`. `hidden.patch` also holds every file other than Rust that the
commit changes under a `tests` folder, such as a fixture a test reads, as a binary patch. The
miner checks each such file out of the commit, so it keeps its mode, a link stays a link, a file
that `.gitignore` covers is kept, and its bytes are not changed. A commit that changes a file
other than Rust in an `examples`, `fixtures` or `testdata` folder outside `tests` is no case,
since the patch does not hold that file. The named tests are the `#[test]` functions the commit added and the parent did not define in the
same package, so a commit that only moves tests is no case.

REPO may be any folder of the repository. The miner keeps its log, its worktree and its cargo
target in the `--state` folder, and refuses one inside the case bank or inside a git work tree:
the log names every valid commit, so with the bank, or committed beside it, it would tell which
cases were sealed. A path with a `..` after a folder that does not exist is refused too. The miner
makes the worktree in a new folder, marks it, and refuses a `--work` folder it did not make. Its
git and cargo take no `GIT_DIR`, `GIT_WORK_TREE` or other repository variable from the
environment, as git sets one for an alias or a hook it runs. So it never checks out or cleans a
person's checkout. The worktree stays registered in the repository: `git worktree remove` drops
it. Git runs no hook of the repository. The miner fixes the diff settings it relies on, but
`diff.interHunkContext` and `log.showSignature` can still change what it reads.

A commit is a valid case when both checks hold:

1. At the commit, the named tests run and pass 3 times. A run that ran 0 tests, or did not run a
   named test, is invalid.
2. On the parent with only `hidden.patch` applied, a named test fails (`fails`), or the tests do
   not compile (`compile`).

Commits whose subject starts with `Release ` are skipped. Each commit it tried is a line of
`mined.jsonl` in the `--state` folder, with its `kind` or the `why` of an invalid case:

| `why` | Cause |
| ----- | ----- |
| `adds no Rust test` | The commit added no `#[test]` function |
| `only moves tests` | Every test it added was already defined on the parent |
| `broken at the commit` | The commit does not compile its tests |
| `0 tests ran` | The filter ran nothing, such as a test behind a feature |
| `a named test did not run` | One named test did not run in its target |
| `cargo failed before any test ran` | Cargo stopped on an error before it built, such as a dependency it cannot fetch. This line is not logged, so the next run tries the commit again |
| `a symlink on the parent's path to a hidden file` | A folder on the way to a hidden file is a link on the parent. The miner never writes through it |
| `a file on the parent's path to a hidden file` | A folder on the way to a hidden file is a file on the parent |
| `fails at the commit` | A test failed on the first run |
| `flaky at the commit` | A test failed on the second or third run |
| `passes on the parent` | Every named test passed with only the tests applied |
| `a named test did not run on the parent` | The tests applied to the parent compiled, and a named test did not run |
| `changes a fixture outside a tests folder` | The commit changes a file other than Rust in an `examples`, `fixtures` or `testdata` folder outside `tests`, which the patch does not hold |
| `a fault of the machine` | A signal killed a compiler, or the disk was full. This line is not logged, so the next run tries the commit again |
| `timeout` | One `cargo test` ran past `--minutes` |
| `has no parent` | The repository's first commit |

A `--commit` that names no commit of the repository is an error, and so is a git that fails while
the miner reads a commit's parents. A signal, such as Ctrl-C, stops the miner with cargo and the
tests cargo runs, and logs nothing for the commit it was on. A `timeout` is logged, so a rerun
with a larger `--minutes` skips the commit.

A mined case has no `request`, no `spent` and no `gh` answers, and its `gaps` says so. The
commit's pull request body is not a request: it was written after the work, and it tells the
answer.

### The sealed slice

`priory cases seal BANK --sealed DIR --salt FILE` moves each case whose salted hash falls in the
sealed share, 30% by default, to DIR. The hash is SHA-256 of the salt, a newline and the case's
`key`. So a case keeps its side as the bank grows, and a new case lands on either side by the
same rule. DIR gets mode 700 and the salt file mode 600. A DIR or a salt inside a git work tree or
inside BANK is refused, and a refused DIR is not made. Once DIR holds a case, a missing salt is an
error rather than a new salt, since a new salt would split the bank again. DIR must be on BANK's
file system, since `seal` moves each folder.

Seal a bank before you commit it. A commit made before the seal keeps the sealed cases in the
repository's history.

The folder hides the cases only from an agent that runs in a
[sandbox](../daemon/sandboxes.md), whose jail binds no path that the sandbox does not name. Every
agent of a factory runs as the same user, so an agent outside a jail can read DIR.

## Gaps

| Gap | Cause |
| --- | ----- |
| `` run <n>: `<command>` is not one gh command alone `` | The call ran `gh` in a pipe, a list, a script, a substitution or behind a variable or redirection |
| `` run <n>: `<command>` has no output in the transcript `` | The transcript holds the call and no result for it |
| `` run <n>: `<command>` failed, and the transcript does not hold its exit code `` | The call failed or was interrupted |
| `` run <n>: `<command>` printed more than the transcript holds `` | Claude cut the output down |
| `run <n>: its transcript is gone` | The run's transcript file no longer exists, as a harness deletes old ones |
| `run <n>: its transcript cannot be read` | The file exists and cannot be read |
| `run <n>: no transcript was recorded` | No hook of the run named a transcript |
| `run <n>: it ran on Codex, whose transcript the capture does not read yet` | The run's agent uses the `codex` harness |
| `the task's request is not in the inbox` | No inbox message was routed to the task |

A command in a gap is shown on one line, cut to 80 characters.

## Example

`crates/priory/tests/capture/red-case/` is the case a test captures from
`crates/priory/tests/capture/red.toml`, a red issue played through `examples/groom`:

```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/case.json
# Captured from task 1 by priory bench capture. Read it before you share it.
workflow = "groom"
key = "github:owner/repo#42"
repo = "owner/repo"
start = "280754ddff3d9064d54abdfab6e40999b7156695"
ends_at = "open-pr"
partial = true
gaps = ["run 1: `gh issue view 42 --comments | head -n 20` is not one gh command alone"]

[request]
type = "factory.task.requested"
subject = "github:owner/repo#42"

[request.data]
key = "github:owner/repo#42"
source = "e2e-request"
trigger = "groom-label"
workflow = "groom"

[reference]
path = ["groom:red", "approve-plan:approved", "implement:passed", "review:clean", "risk:low", "describe:described", "open-pr:opened"]
labels = []

[[spent]]
step = "groom"
model = "claude-fake-5"
minutes = 1

[spent.tokens]
input = 101
output = 11
cache_read = 1001
cache_write = 51
```

The file goes on with one `[[spent]]` entry for each of the other model steps.
