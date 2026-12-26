<div class="home">
<section class="hero">
<div>

# Run coding agents on machines you own, and answer them in one place.

<!-- include README.md "intro" -->

<div class="cta">
<a class="btn primary" href="start/first-task.html">Get started</a>
<a class="btn secondary" href="#where-next">Read the docs</a>
</div>
</div>
<figure>
<img class="shot" src="docs/images/web-view-desk-1440-dark.png" alt="The Desk on a 1440 px screen in dark mode: the rail, the 6 turns that wait on a person, and the open turn Pick the retry policy for webhooks, with a table of three policies, its trade-off and three options.">
<figcaption>The Desk in the web view, dark mode, with synthetic data.</figcaption>
</figure>
</section>

<section class="sec">

## Start in three steps

<p class="sub">Priory needs Linux, or macOS on Apple silicon, with git, tmux, gh logged in to GitHub, openssl, and claude or codex.</p>

<ol class="steps">
<li>

### Install Priory

```sh
curl -fsSL https://raw.githubusercontent.com/maxence-lefebvre/priory/main/install.sh | sh
```

```sh
nix profile install github:maxence-lefebvre/priory
```

Install the release binary with the script, or build it with Nix. Building from source with `cargo install --path crates/priory` works too.

[Install Priory](docs/installing-a-release.md)

</li>
<li>

### Write and check a factory

```sh
priory check example
priory draw example implement
```

A factory is a folder: one agent, one workflow and one trigger to start.

[Write a factory](GETTING_STARTED.md#1-write-the-factory)

</li>
<li>

### Run it and answer the first ask

```sh
mkdir -p ~/.local/state/priory-oss
export PRIORY_DB=~/.local/state/priory-oss/priory.db
export PRIORY_TOKEN=$(openssl rand -hex 32)
echo "$PRIORY_TOKEN"
priory daemon example
```

In a second terminal, with the same `PRIORY_DB`:

```sh
priory add example --repo owner/name "Fix the typo in the README"
```

The daemon runs one agent per task in tmux and a git worktree. Its question lands on the desk, in the web view on `127.0.0.1:7340`, which asks for the token the `echo` printed.

[Run it](GETTING_STARTED.md#2-run-the-daemon)

</li>
</ol>
</section>

<section class="sec">

## What is different

<!-- include README.md "What is different" -->

</section>

<section class="sec concepts">

## Concepts

A factory is a folder of files: agents, workflows and triggers. A trigger turns an event into a task.
A task goes through its workflow's steps, and each step is decided by a model, a person or code.
What waits on a person lands on one list, the desk.

[Read the concepts](docs/concepts.md)

</section>

<section class="sec">

## What Priory is not for

<!-- include README.md "What Priory is not for" -->

</section>

<section class="sec">

## State and limits

<!-- include README.md "State and limits" -->

</section>

<section class="sec docmap">

## Where next

<!-- include README.md "Where next" -->

</section>
</div>
