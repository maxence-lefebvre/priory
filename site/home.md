<div class="home">
<section class="hero">
<div>

# Run coding agents on machines you own, and answer them in one place.

<!-- include README.md "intro" -->

<div class="cta">
<a class="btn primary" href="start/first-task.html">Run your first task</a>
<a class="btn" href="concepts/index.html">How it works</a>
</div>
</div>
<div class="install">

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/maxence-lefebvre/priory/main/install.sh | sh
```

```sh
nix profile install github:maxence-lefebvre/priory
```

<p>Linux, or macOS on Apple silicon. Priory needs git, tmux, openssl, gh logged in to GitHub, and claude or codex. Building from source with <code>cargo install --path crates/priory</code> works too. <a href="start/install.html">What the script checks</a></p>
</div>
</section>
<figure class="desk">
<img class="shot mode-light" src="docs/images/web-view-desk-1440-light.png" alt="The Desk on a 1440 px screen. On the left, under a ladder of counts, the 6 turns that wait on a person in two bands: Stopped with one stopped task, then Decide with 5 asks, each with the agent's confidence as three pips. On the right, the open turn Pick the retry policy for webhooks: the agent's sentence and its high confidence, a table of three retry policies with the events each lost in a replay of 10,000 deliveries, the trade-off, what waits, and three options, exponential capped at 10 min recommended." width="1440" height="900">
<img class="shot mode-dark" src="docs/images/web-view-desk-1440-dark.png" alt="The Desk on a 1440 px screen. On the left, under a ladder of counts, the 6 turns that wait on a person in two bands: Stopped with one stopped task, then Decide with 5 asks, each with the agent's confidence as three pips. On the right, the open turn Pick the retry policy for webhooks: the agent's sentence and its high confidence, a table of three retry policies with the events each lost in a replay of 10,000 deliveries, the trade-off, what waits, and three options, exponential capped at 10 min recommended." width="1440" height="900">
<figcaption>The Desk in the web view, with synthetic data. Every question an agent asks lands here, with its options and a recommendation.</figcaption>
</figure>

<section class="band">

## One task, turn by turn

<p class="sub">At any moment a task waits on one party: you, an agent, or the world. The marks are the ones the web view uses. Gold is always yours.</p>

<div class="two">
<div class="thread">
<ol class="turns" aria-label="One task, turn by turn">
<li><svg class="mk world" viewBox="0 0 16 16" role="img" aria-label="Priory's turn"><circle cx="8" cy="8" r="6.25"/></svg><div><div class="who">An event</div><b>Someone adds the label <code>agent</code> to issue 42.</b><small>The intake sees the label, and a trigger turns the event into a task.</small></div></li>
<li><svg class="mk agent" viewBox="0 0 16 16" role="img" aria-label="An agent's turn"><path d="M8 2a6 6 0 1 1-6 6"/></svg><div><div class="who">An agent's turn</div><b>The step <code>implement</code> runs.</b><small>Claude Code works in the task's own git worktree, in a tmux session you can attach to.</small></div></li>
<li><svg class="mk you" viewBox="0 0 16 16" role="img" aria-label="Your turn"><circle cx="8" cy="8" r="6.25"/></svg><div><div class="who you">Your turn</div><b>Open the pull request for issue 42?</b><small>The agent ended its turn. No process waits for you.</small><div class="opts"><span class="rec">open</span><span>stop</span></div></div></li>
<li><svg class="mk world" viewBox="0 0 16 16" role="img" aria-label="Priory's turn"><circle cx="8" cy="8" r="6.25"/></svg><div><div class="who">Code's turn</div><b>The step <code>open-pr</code> pushes the branch and opens the pull request.</b><small>It is irreversible, so it runs only after your answer approved it.</small></div></li>
<li><svg class="mk world" viewBox="0 0 16 16" role="img" aria-label="Priory's turn"><circle cx="8" cy="8" r="6.25"/></svg><div><div class="who">Waits on the checks</div><b>The task sleeps until the checks finish.</b><small>The agent fixes what the checks find before the task ends.</small></div></li>
<li><svg class="mk done" viewBox="0 0 16 16" role="img" aria-label="Done"><path d="M3.5 8.5l3 3 6-7"/></svg><div><div class="who">Done</div><b>The checks are green. You review and merge.</b><small>Every step's outcome, tokens and time are on the task's page.</small></div></li>
</ol>
</div>
<div class="claims">

### Code schedules. Models judge.

The daemon is ordinary code. An agent that waits on checks, a review or your answer holds no process. The daemon resumes its session when the event arrives.

### Every question lands on the Desk.

Answer in the web view, on a phone, with `priory answer`, or on the pull request's page. A question never waits in a terminal nobody reads.

### A workflow is checked before it runs.

Each step declares who decides it and what it changes. `priory check` refuses a workflow that reaches an irreversible step with no person's approval, unless the file marks the step `autonomous` and gives a reason.

### You can see what it costs.

Priory records each step's outcome, tokens and time. [Spend caps](docs/daemon/spend.md) per task, day or week make a task wait for you.

</div>
</div>
</section>

<section class="band">

## Find your page

<div class="map">
<div>
<h3><a href="start/first-task.html">Start</a></h3>
<p>Follow one path, from an install to an answered question.</p>
<ul>
<li><a href="start/install.html">Install Priory</a></li>
<li><a href="start/first-task.html">Run your first task</a></li>
<li><a href="start/starters.html">Start from a starter factory</a></li>
</ul>
</div>
<div>
<h3><a href="guides/using-the-web-view.html">Guides</a></h3>
<p>One task per page, for a factory that already runs.</p>
<ul>
<li><a href="guides/using-the-web-view.html">Use the web view</a></li>
<li><a href="guides/running-as-services.html">Run Priory as services</a></li>
<li><a href="guides/adding-a-second-machine.html">Add a second machine</a></li>
<li><a href="guides/jailing-a-workflow.html">Jail a workflow</a></li>
</ul>
</div>
<div>
<h3><a href="reference/index.html">Reference</a></h3>
<p>Every command, key, tool, endpoint and event.</p>
<ul>
<li><a href="reference/cli.html"><code>priory</code> commands</a></li>
<li><a href="reference/factory.html"><code>factory.toml</code></a></li>
<li><a href="reference/workflows.html">Workflows</a></li>
<li><a href="reference/tools.html">MCP tools</a></li>
</ul>
</div>
<div>
<h3><a href="concepts/index.html">Concepts</a></h3>
<p>What the terms mean and how the daemon works.</p>
<ul>
<li><a href="concepts/index.html">Concepts</a></li>
<li><a href="concepts/waits.html">Asks, waits and checks</a></li>
<li><a href="concepts/spend.html">Spend caps</a></li>
<li><a href="concepts/runners.html">Several runners</a></li>
</ul>
</div>
</div>
</section>

<section class="band">
<div class="two">
<div>

## What Priory is not for

<!-- include README.md "What Priory is not for" -->

</div>
<div>

## Its state and its limits

<!-- include README.md "State and limits" -->

</div>
</div>
</section>
</div>
