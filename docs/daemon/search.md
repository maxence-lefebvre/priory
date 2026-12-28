# Search

A person or an agent finds tasks by what they are about: "who else touches the done gate?", "did a
task already do this?". Search reads each task's title, request, TL;DR and results.

## TL;DR

A task's TL;DR is a short summary of what it is about, kept beside its request. Until a task has
one, search uses its request's title and opening text instead, cut at 180 words. Four writers
can set it:

1. A request can carry `tldr`, such as `priory request --tldr TEXT`. The summarizer then skips the
   task.
2. The summarizer writes it once, from the request alone (see below).
3. The task's agent can replace it with the [`tldr` tool](../reference/tools.md), when its work
   drifted from the request. No prompt asks it to.
4. `priory tldr TASK TEXT` sets it by hand.

Every writer goes through one limit: 180 words, or with the in-process `model` the input the model
was trained on, counted with its tokenizer (256 tokens for all-MiniLM-L6-v2). The tool and the CLI
refuse a longer TL;DR; a summarizer answer and a request's `tldr` are cut to fit. The tokenizer is a
small file apart from the weights, so counting never waits for the model to load. Until the
embedding thread has downloaded it, every writer counts words.

## The summarizer

[`[search] tldr`](../reference/factory.md#search) names the summarizer agent, a Claude Code agent.
Its model is the agent's, or `haiku` when the agent sets none. Without it, no summarizer runs, and
new tasks keep the fallback. The daemon then marks the tasks it skips, at most 500 a pass.

The daemon calls it as it calls the stall handler ([health.md](health.md#stalls-and-the-handler)):
one headless `claude -p --output-format json` call in `PRIORY_HOME/summaries`, outside the task's
runs, scrubbed of the user's settings and MCP servers, with no tool, no session kept and no
[file mentions](guard.md#file-mentions), since the request is anyone's text. Its JSON reports the
model, tokens and cost. The call runs in the background, at most two at once, for at most two
minutes, so it never delays the task, which can start before its TL;DR arrives.

A call that fails, times out or answers nothing leaves the fallback. A TL;DR another writer set
while the call ran wins. Each call appends a `factory.summarizer.called` record to the trace, so
`priory report --cost` shows it as step `summarizer`. A daemon restart reads the answer of a call
the last daemon left, if it wrote one.

## Keyword search

Keyword search is always on. An SQLite FTS5 index with the Porter stemmer covers each task's
title, request, TL;DR and result summaries and evidence, and triggers keep it current. A query
matches any of its words and ranks by bm25. `priory search` and the `search` tool print the best
match first, 10 rows unless `--limit` says otherwise. The daemon answers the `search` tool on a
thread of its own, with its own state connection and embedder, so a slow embedder holds up searches
alone, never another tool call or a hook.

The web view's search, [`/api/search`](../reference/serve.md#search), reads a second index of the
same columns, `typeahead`. It adds a prefix index on terms of 1 to 3 characters, so a word still
being typed matches without merging every term it starts. On a state of 20,000 tasks, `f` takes 18
ms with it and 51 ms without. FTS5 cannot add a prefix index to an existing table, and replacing
`search` would stop the releases before it from opening the state, so both indexes are kept.

## Embeddings

Embeddings are opt-in, with `[search] embeddings = true`. They use the in-process `model` or a
`command` that reads one text on stdin and prints a JSON array of floats, within 30 seconds.

With embeddings on, a daemon thread looks each second for a new or changed TL;DR, or fallback, to
embed, and stores the vector with the embedder's name and the text it read. Changing `model` or
`command` makes every stored vector stale, so the thread embeds every task again. A search compares
only vectors of the current embedder and of the task's current text, so a task whose TL;DR changed
matches by keyword alone until the thread reaches it.

A search embeds the query with the same embedder and compares it with each stored vector one by
one in Rust, with cosine similarity. A task matches by vector at 0.3 or more. The keyword and the
vector rankings then merge by reciprocal rank fusion: a task scores `1 / (60 + rank)` in each
ranking it is in, so a match from both rankings adds both scores. Each ranking hands the fusion
its best 200 tasks, or `--limit` of them when that is larger.

A missing model, a failing command or a download failure never blocks a task. The daemon logs it
once and tries again a minute later. Until then search matches by keyword and says why embeddings
are unavailable: `priory search` on stderr, the `search` tool in its first line.

## The in-process model

`model` runs in process with [candle](https://github.com/huggingface/candle) and the Hugging Face
`tokenizers` crate, both pure Rust, on the CPU, and pools token vectors as sentence-transformers
does. Only the daemon's embedding thread downloads the model's files, with `curl` at first use,
into `PRIORY_HOME/models`. Nothing is fetched at build time, so a Nix build without network works,
where runtimes such as `ort` (ONNX Runtime) download a native library that a Nix sandbox refuses.

The runtime sits behind the `model` cargo feature, off by default: `cargo build --release
--features model`. On a 12-core machine it adds about 25 seconds to a clean release build and grows
the binary from 9.9 MB to 18.3 MB. all-MiniLM-L6-v2 takes 88 MB on disk and 30 to 45 ms per TL;DR on
that CPU. A priory built without the feature reports embeddings unavailable for `model`. `priory
search` and the `search` tool load their own copy of the model for each query, about 0.15 seconds.
