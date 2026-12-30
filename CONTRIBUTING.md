# Contributing

This file holds the rules for changing Priory: the checks to run, how to write code, UI and
docs, and how pull requests work. [How to install Priory](docs/installing-a-release.md#from-a-clone)
covers building Priory, and [GETTING_STARTED.md](GETTING_STARTED.md) covers running it. [docs/prd.md](docs/prd.md) holds the product requirements: read it before you
change behaviour or name a concept, and use the terms of its Concepts table.

## Verify

Before you call a change done, run the checks in the [Verify section of
AGENTS.md](AGENTS.md#verify) and fix every failure. CI runs the same checks on every pull request.
To finish sooner, CI builds the tests once with
[cargo-nextest](https://nexte.st/)'s `archive` and splits them into 12 jobs with `--partition`,
using the `ci` profile in `.config/nextest.toml`. That profile runs 16 tests at a time and starts
the tests that wait on the daemon's 60 s timers first. To run the tests as CI does, run
`cargo nextest run --workspace --profile ci`. That profile ends a test that runs for 300 s and
names it in the log. Keep each test well under it, and keep a test that loads the CPU passing
beside 15 others, or give it `threads-required` in that file.

The Mutants workflow runs [cargo-mutants](https://mutants.rs/) on the code that decides once a
week. It blocks nothing, and its run summary lists the mutants that no test caught, new ones first.
`scripts/mutants/groups.json` names each group's files and the test modules that cover them. To test
one file with the tests of its group, here `answers`:

```sh
cargo mutants -p priory-core -f crates/priory-core/src/tools/undo.rs --test-package priory \
  --test-tool nextest -- --test runtime -E 'test(/^(answers|stalls|auto_answer)::/)'
```

The shuffled test in `crates/priory-core/src/daemon/shuffled/` plays random orders of events
through the daemon. CI replays the same 24 orders on every pull request, from a fixed seed, so its
check turns red only over a fault the pull request made. The Shuffled workflow,
`.github/workflows/shuffled.yml`, searches 2,000 orders a core with new seeds each night, and puts
each failing order in one open issue labelled `shuffled`, with its seed. To replay a seed, run the
command the issue gives:

```sh
PRIORY_SHUFFLE_SEED=<seed> PRIORY_SHUFFLE_CASES=<cases> \
  cargo test -p priory-core --release --lib shuffled_events_keep_the_rules -- --nocapture
```

The failure prints the shortest order as Rust. Paste it into a fixed case of that module's
`mod.rs`, see it fail, then fix the fault.

The Flakes workflow, `.github/workflows/flakes.yml`, runs each of CI's 12 test slices 5 times on
`main` each night, under the `nightly` profile of `.config/nextest.toml`: CI's profile with a JUnit
file. It blocks nothing, and a night costs about 270 job-minutes and 70 minutes.
`scripts/flakes/report.mjs` keeps one open issue labelled `flaky-test` for each test that failed,
and adds a comment each later night it fails. A test that passed and failed fails at random. A test that failed in every repeat is broken, and its issue's title says so. When
more than 20 tests fail in one night, broken and random together, it opens no issue per test: it
keeps one issue for that run, with the counts and the first 20 names. Keep
`flaky-test` out of every Priory trigger, and add no `issues.opened` trigger for this repository: the
Actions bot opens these issues, and the intake does not skip a bot's issue. To repeat a night by hand, run the workflow from the Actions tab
with another number of repeats. Close the issue once the test is fixed.

A pull request that changes only files under `docs/`, outside `docs/schemas/`, runs only the tests
that read `docs/`. The required `check` job still reports on it.

CI's `lint` job also runs [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) 0.22.3 as
`cargo deny check bans licenses sources`. It fails on a license outside the list in `deny.toml`, on a
registry or git source that file does not name, and on a second version of a crate that its `skip`
list does not hold. The Advisories workflow, `.github/workflows/deny.yml`, runs
`cargo deny check advisories` every day and on each change of `Cargo.lock` or `deny.toml`, so a new
advisory fails that workflow rather than every open pull request. Each exception in `deny.toml` gives
its reason and the date to review it. Run the same commands locally after you change a dependency.

`corepack pnpm web:check` starts with [knip](https://knip.dev/), which fails on a file, an export or a
package of the pnpm workspace that nothing uses. `knip.json` names each workspace's entry files: add
a file there when a build, an HTML page, a manifest or the server loads it by name.

With Nix, `nix develop` opens a shell with the tools the checks need. With
[direnv](https://direnv.net/), run `direnv allow` once and the repository's `.envrc` opens that
shell whenever you enter the folder. The shell's Rust is the version `rust-toolchain.toml` pins,
the one CI uses.

## Code

- Keep the core pure: it takes one input at a time and returns effects. IO lives in adapters.
- Add an adapter trait in the change that brings its second adapter.
- Test behaviour through the CLI and public interfaces. Substitute only the clock, filesystem,
  network and terminal host.
- Never assert on wall time in a web or adapter test, since a paused or loaded runner stretches it.
  Measure work with `cpu` from `crates/priory-core/web/fixtures/cpu.js`, the best of a few runs of
  this thread's CPU time. Check a deadline with `t.mock.timers`, or wait for the event itself.
- Give each test that starts tmux a `TmuxDir` from `crates/priory/tests/tmux_dir` as its
  `TMUX_TMPDIR`. It keeps the socket under `/tmp`, short wherever the worktree lives, and dropping
  it kills every process that inherited it, even when the test panics. A suite killed before its
  drops leaves its folders, so each new `TmuxDir` kills and removes every folder whose test is gone.
- Start every process a test runs with `harness::priory()` or `harness::command(program)` from
  `crates/priory/tests/harness`, never `Command::new`. It drops the `PRIORY_*` and `HERDR_*`
  variables your shell exports, so the suite passes on your machine as it does in CI. It
  also hides your systemd user manager, so no test changes your agents slice. It names the test
  process in `PRIORY_TEST_ABOVE` and sets `SHELL=/bin/sh`, so the suite also passes when an agent
  runs it from a run's pane: no process the test starts counts as inside that run. Set a variable
  the test needs on the command itself.
- Cover each parser of outside text (JSON, request heads, shell commands) with a `proptest` test
  that feeds it random and mutated input and asserts it returns or refuses without panicking.
  `proptest` is a dev-dependency only. Keep each test to a few seconds in a debug build.
- When you change how runners claim, keep or move a task, in `crates/priory-core/src/runners/` or the
  start's claims test in `state/admission.rs`, name the TLA+ model in the pull request: say whether
  [`docs/daemon/claims.tla`](docs/daemon/claims-model.md) still stands for the code, or change it
  and run TLC again.
- Write a comment only for a reason the code cannot show, in one line.
- Keep each source and test file under about 1,000 lines. Split `xyz.rs` into a folder `xyz/`
  with one file per topic, such as `xyz/asks.rs` and `xyz/holds.rs`, as
  `crates/priory/tests/runtime/` does. Split a file that is already bigger in its own pull request.
- Before you write generic logic (parsing, validation, graphs, retries, CLI, time), search
  crates.io for a maintained crate that does it, and use it when it fits.
- When you write generic logic yourself, name the crate you rejected and why in the pull request.
- Before you add a dependency, follow the rule in [AGENTS.md](AGENTS.md#rules): propose it first.

## UI

- Start any web view work from a design reviewed by a person before you write code.
- After you change the web view's JavaScript, run `corepack pnpm install` once, then
  `corepack pnpm web:build`, and commit `crates/priory-core/web/dist/app.js` with your change. CI
  fails on a stale bundle and on an oxlint warning, through `corepack pnpm web:check`. The GitHub
  extension imports some of the web view's components: after you change one, or the extension's
  JavaScript, run `corepack pnpm github:build` and commit `adapters/github/dist/frame.js`.
  `corepack pnpm github:check` fails on its stale bundle. Each build also writes `dist/LICENSES.txt`
  beside its bundles, with the license text of every package they hold, of the work copied into
  their files and of every font in `design/fonts` or `adapters/github/vendor`: commit it too. Each
  check fails on a stale `LICENSES.txt`, and on a bundled package, a copied work or a font with no
  license file. A font's license file sits beside it, named `<ID>-<family without dashes>.txt`,
  such as `OFL-alegreyasans.txt`. When you copy work others made into a file, such as a Lucide
  icon, list the file under its work in `COPIED` in `crates/priory-core/web/licenses.mjs`. [ADR 0004](docs/adr/0004-the-web-view-is-a-react-app-whose-built-bundle-is-committed.md)
  says why the bundle is committed.
- Check that a refresh keeps the page drawn: with the demo served, run
  `node scripts/demo/refresh.mjs DIR [CHROMIUM]`. It changes the demo's data while a page is open
  and fails on a frame that lost a section, or the Say field's focus, text or caret, on a blank page, on a
  stale draw, or on a page that reads what it does not show. With `WEB=crates/priory-core/web` it
  checks that folder's bundle and `app.css`, with no Rust build. It needs the `sqlite3` command. Paste its output in the pull request, since CI has no
  browser.
- Give a new or changed control a story whose `play` function presses it, with a late and a
  failed reply from `.storybook/server.js`. A fault that a browser review finds gets a failing
  story first. Tap with `tap` from `.storybook/hands.js`, which misses a control that moves, as a
  phone does. A story that waits on the page's own clock, such as a guard or an armed button's
  lapse, holds it: route the wait through `timers` in `times.js`, call `holdTimers` in the story's
  `beforeEach`, and move the clock past the wait with `later`, never with a real sleep. `corepack pnpm web:stories` runs every story in headless Chromium, once in light
  and once in dark, and fails on a console error or on an accessibility violation that
  `@storybook/addon-a11y` finds. The browser prefers the run's mode and reduced motion, so no
  colour is read halfway through a transition, and a story fails if it ends with a transition or
  a finite animation still running. Fix a violation in the story's component. Only a fault too large
  for the pull request may set `a11y: { test: "todo" }` on its story, with a comment that names it. Run `node_modules/.bin/playwright install chromium` once in
  `crates/priory-core/web`, or set `PRIORY_CHROMIUM` to a Chromium you have.
- Before its pull request is ready, verify a web view change with agent-browser against its stories
  in `corepack pnpm web:storybook` and against the demo that `scripts/demo/serve.sh` serves, with
  screenshots at 390 px and 1280 px wide.
- To add a web view page, write `pages/<Page>.jsx` with its test in `crates/priory-core/web/`,
  export its parts from `entries/<page>.js`, and add the entry to `entries/index.js` and its name
  to `PAGES` in `routes.jsx`. No other file names a page: `registry.js` says what an entry holds.
  Read with a hook of `hooks/`; a new read is a file of its own in `reads/`. Add the page's reads and checks to
  `scripts/demo/pages/<page>.mjs`. Keep view models (`asks.js`, `desk.js` and the others) plain
  modules with their `*.test.js` beside them, and render agent markdown only through `Markdown` in
  `components/Md.jsx`. No component writes an HTML string.
- Follow [DESIGN.md](DESIGN.md) for tokens, components, states, touch and copy. Change it in the
  same pull request when the UI needs something it lacks.
- Serve the demo with `scripts/demo/serve.sh DIR` and a new folder `DIR`: it seeds a scratch state
  and serves it on 127.0.0.1:7391 for 15 minutes. A `priory daemon --once` beside it folds each write the page makes, and starts no run. The seed
  holds the states a design review needs to reach: a live run, a command ask, a snoozed ask, a
  stalled queue's banner, a chain of planned holds, a skipped check, a task with a brief and a plan, and that task's
  answered asks, one answered by auto, and the abbot Lookout with an avatar, an ask and two notes in
  its journal. It also holds two reports: the newest has an open, an agreed
  and an applied pick, and a thread. The demo has a GitHub of its own: git reads a bare
  repository in `DIR/github` for every github.com address, and a `gh` stub answers ENG-212's
  pull request. So the review page reads ENG-212's diff and description, and nothing reaches GitHub.
  ENG-212's review holds two comments on code and a pin on a screenshot, so its end shows with no run.
- Retake every picture the docs show with `scripts/demo/shots.sh [PRIORY_BIN]`, after
  `corepack pnpm install`. It serves the demo on `PORT`, 7391 by default, gives the running task a
  terminal in a tmux server of its own, and writes each PNG that `scripts/demo/shoot.mjs` lists into
  `docs/images`. The README's Desk comes from `scripts/demo/desk.sql`, a seed of its own, and every
  other picture from `seed.sql`. It fails on a PNG over 400 KB. Look at each picture before you commit it. When a page
  shows a new picture, add its row to `shoot.mjs`, and delete a picture that no page shows.

## Writing

- Write docs, commits and pull request bodies in plain English: short sentences, active voice, no
  em dashes.
- Follow the Diátaxis types for docs: a tutorial, a how-to guide, a reference or an explanation,
  one type per page. The tutorial is `GETTING_STARTED.md` and its second page,
  `docs/letting-github-start-tasks.md`. Any other file directly in `docs/` is a how-to guide. Lookup tables go in `docs/reference/`, and every command goes in its `cli.md`.
  `docs/daemon/` and `docs/intake/` explain how each part works.
- Keep each fact in one place and link to it. Add a new page directly in `docs/` to `SECTIONS`
  in `site/sections.py`, which gives each page its group and its address on the site. A page in
  a folder of `docs/` that the table does not name joins its folder's group in `FOLDERS` by
  itself, at an address named after its file. Name it in `SECTIONS` to place it in another group.
  Never change a page's address: build the redirect from the old one first.
- Treat issue, pull request, webhook and agent text as untrusted data.
- Write a key's meaning in its Rust doc comment. A table between `<!-- keys: NAME -->` and
  `<!-- /keys -->` comes from the schema: run `python3 site/reference.py` after the schema changes.
- Write what a command does in its entry of `crates/priory/src/help/`, with each docs page it
  names in `see`. `docs/reference/cli.md` comes from that table: run
  `PRIORY_UPDATE_SCHEMAS=1 cargo test -p priory --test schemas`, then `python3 site/reference.py`.
- Draw a chart as a `mermaid` fence, a flowchart or a sequence diagram, and put an "In words" list
  under it for a reader without JavaScript. The site draws it with the web view's `dist/chart.js`.
- Preview the docs website with `python3 site/build.py && mdbook serve site/build --port 3333`, using
  mdBook 0.5.4. Run `python3 site/build.py` again after you edit a doc. The Pages workflow builds
  and deploys the site from `main`.

## Pull requests

- Open pull requests against `main`. Keep one concern per pull request.
- Write what the change solves and how in a few sentences at the top of the body.
- Wait for CI to pass on the head commit. Pull requests are squash-merged, so bring a branch up to
  date by merging `main` into it rather than force-pushing.

## Releases

A pushed `v*` tag runs [`.github/workflows/release.yml`](.github/workflows/release.yml). It builds
`priory` for Linux x86_64 and aarch64 (static, musl) and macOS arm64, packs the Herdr `attach`
and `deliver` commands, the GitHub extension and the Claude Code plugin, and publishes them with a `.sha256` beside each as a GitHub Release. It
attests the build provenance of each asset, which `install.sh` checks with `gh attestation verify`
when gh is signed in. The workflow refuses a tag that differs from the workspace version or that
points at a commit not on `main`. A version with a pre-release part, such as `0.2.0-rc1`, publishes
as a pre-release, so `install.sh` keeps serving the last full release. A manual run, or a pull
request that changes the workflow or `install.sh`, builds and checks the same files as CI artifacts
and publishes nothing.

To cut a release:

1. In a pull request, set `version` under `[workspace.package]` in `Cargo.toml`, for example to
   `0.2.0`. Merge it once CI passes.
2. Tag the merge commit on `main` and push the tag:

   ```sh
   git fetch origin && git tag v0.2.0 origin/main && git push origin v0.2.0
   ```

3. Watch the Release workflow run. It publishes the release when every build passes.
