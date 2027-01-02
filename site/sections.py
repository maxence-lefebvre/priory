"""The docs site's sections, their groups, and each page's address on the site.

A page is (repository path, name). Its address is `<section folder>/<name>`, and an empty name
makes it the section's index page. The Markdown files stay where they are: only the site's
addresses follow this table, and build.py redirects each page's old address to its new one.
"""

# (section, folder, page its tab opens, [(group, [(path, name)])])
SECTIONS = [
    ("Start", "start", "GETTING_STARTED.md", [
        ("First steps", [
            ("docs/installing-a-release.md", "install"),
            ("GETTING_STARTED.md", "first-task"),
            ("docs/letting-github-start-tasks.md", "github-tasks"),
            ("docs/starting-from-a-starter.md", "starters"),
        ]),
    ]),
    ("Guides", "guides", "docs/using-the-web-view.md", [
        ("Run it every day", [
            ("docs/using-the-web-view.md", "using-the-web-view"),
            ("docs/running-as-services.md", "running-as-services"),
            ("docs/upgrading-automatically.md", "upgrading-automatically"),
            ("docs/adding-a-second-machine.md", "adding-a-second-machine"),
            ("docs/sharing-build-caches.md", "sharing-build-caches"),
        ]),
        ("Keep agents in bounds", [
            ("docs/jailing-a-workflow.md", "jailing-a-workflow"),
            ("docs/giving-an-agent-its-own-token.md", "giving-an-agent-its-own-token"),
            ("docs/checking-a-change-in-a-detached-checkout.md", "checking-a-change-in-a-detached-checkout"),
            ("docs/previewing-a-task.md", "previewing-a-task"),
            ("docs/testing-a-factory.md", "testing-a-factory"),
        ]),
        ("Start work from events", [
            ("docs/adopting-pull-requests.md", "adopting-pull-requests"),
            ("docs/filtering-and-enriching-events.md", "filtering-and-enriching-events"),
            ("docs/skipping-quiet-schedule-firings.md", "skipping-quiet-schedule-firings"),
            ("docs/comparing-a-report-with-last-week.md", "comparing-a-report-with-last-week"),
            ("docs/setting-up-a-nightly-dream.md", "setting-up-a-nightly-dream"),
            ("docs/journals.md", "journals"),
        ]),
        ("Measure", [
            ("docs/sending-traces-to-opentelemetry.md", "sending-traces-to-opentelemetry"),
            ("docs/sending-metrics.md", "sending-metrics"),
            ("docs/evaluating-a-prompt.md", "evaluating-a-prompt"),
            ("docs/measuring-speed.md", "measuring-speed"),
            ("docs/measuring-asks.md", "measuring-asks"),
            ("docs/measuring-the-path-to-main.md", "measuring-the-path-to-main"),
        ]),
        ("Connect", [
            ("docs/installing-the-herdr-adapter.md", "installing-the-herdr-adapter"),
            ("docs/using-priory-from-your-own-session.md", "using-priory-from-your-own-session"),
            ("docs/running-a-step-in-the-cloud.md", "running-a-step-in-the-cloud"),
            ("docs/keeping-a-long-task-in-its-context.md", "keeping-a-long-task-in-its-context"),
        ]),
        ("Adapters", [
            ("docs/adapters/herdr.md", "adapters/herdr"),
            ("docs/adapters/github.md", "adapters/github"),
            ("docs/adapters/claude-plugin.md", "adapters/claude-plugin"),
        ]),
    ]),
    ("Reference", "reference", "docs/reference/README.md", [
        ("Commands", [
            ("docs/reference/README.md", ""),
            ("docs/reference/cli.md", "cli"),
        ]),
        ("Factory files", [
            ("docs/reference/factory.md", "factory"),
            ("docs/reference/workflows.md", "workflows"),
            ("docs/reference/agents.md", "agents"),
            ("docs/reference/triggers.md", "triggers"),
            ("docs/reference/runners.md", "runners"),
            ("docs/reference/lanes.md", "lanes"),
            ("docs/reference/keep-busy.md", "keep-busy"),
            ("docs/reference/views.md", "views"),
            ("docs/reference/memories.md", "memories"),
            ("docs/reference/scorers.md", "scorers"),
            ("docs/reference/abbots.md", "abbots"),
            ("docs/reference/counts.md", "counts"),
            ("docs/reference/benchmarks.md", "benchmarks"),
            ("docs/reference/cases.md", "cases"),
        ]),
        ("What an agent calls", [
            ("docs/reference/tools.md", "tools"),
        ]),
        ("Sources and events", [
            ("docs/reference/events.md", "events"),
            ("docs/intake/github-issues.md", "sources/github-issues"),
            ("docs/intake/pull-requests.md", "sources/pull-requests"),
            ("docs/intake/github-polling.md", "sources/github-polling"),
            ("docs/intake/review-requests.md", "sources/review-requests"),
            ("docs/intake/linear.md", "sources/linear"),
            ("docs/intake/slack.md", "sources/slack"),
            ("docs/intake/schedule.md", "sources/schedule"),
            ("docs/intake/webhooks.md", "sources/webhooks"),
            ("docs/intake/sentry.md", "sources/sentry"),
            ("docs/intake/cloudwatch.md", "sources/cloudwatch"),
            ("docs/intake/honeycomb.md", "sources/honeycomb"),
            ("docs/intake/figma.md", "sources/figma"),
            ("docs/intake/intercom.md", "sources/intercom"),
            ("docs/intake/task-requests.md", "sources/task-requests"),
            ("docs/intake/cli.md", "sources/cli"),
            ("docs/intake/pre.md", "sources/pre"),
        ]),
        ("HTTP and measures", [
            ("docs/reference/serve.md", "serve"),
            ("docs/reference/serve-writes.md", "serve-writes"),
            ("docs/reference/serve-web.md", "serve-web"),
            ("docs/reference/metrics.md", "metrics"),
            ("docs/trace-schema.md", "trace-schema"),
        ]),
        ("Checks", [
            ("docs/reference/readiness.md", "readiness"),
            ("docs/reference/e2e-scenarios.md", "e2e-scenarios"),
            ("docs/reference/prompt-evals.md", "prompt-evals"),
            ("docs/reference/label.md", "label"),
        ]),
    ]),
    ("Concepts", "concepts", "docs/concepts.md", [
        ("Start here", [
            ("docs/concepts.md", ""),
            ("docs/priory-and-other-factories.md", "other-factories"),
            ("docs/daemon/README.md", "daemon"),
            ("docs/daemon/overview.md", "overview"),
        ]),
        ("Tasks and runs", [
            ("docs/daemon/routing.md", "routing"),
            ("docs/daemon/runs.md", "runs"),
            ("docs/daemon/sessions.md", "sessions"),
            ("docs/daemon/tools.md", "tools"),
            ("docs/daemon/batches.md", "batches"),
            ("docs/daemon/runbooks.md", "runbooks"),
            ("docs/daemon/relations.md", "relations"),
            ("docs/daemon/signals.md", "signals"),
            ("docs/daemon/outbox.md", "outbox"),
        ]),
        ("Asking and waiting", [
            ("docs/daemon/waits.md", "waits"),
            ("docs/daemon/asks.md", "asks"),
            ("docs/daemon/desk.md", "desk"),
            ("docs/daemon/decisions.md", "decisions"),
            ("docs/daemon/debates.md", "debates"),
            ("docs/daemon/reports.md", "reports"),
        ]),
        ("Machines", [
            ("docs/daemon/runners.md", "runners"),
            ("docs/daemon/room.md", "room"),
            ("docs/daemon/home.md", "home"),
            ("docs/daemon/sandboxes.md", "sandboxes"),
            ("docs/daemon/secrets.md", "secrets"),
            ("docs/daemon/cloud.md", "cloud"),
            ("docs/daemon/codex.md", "codex"),
            ("docs/daemon/sweep.md", "sweep"),
            ("docs/daemon/serve.md", "serve"),
            ("docs/daemon/reload.md", "reload"),
            ("docs/daemon/upgrades.md", "upgrades"),
        ]),
        ("Cost and quality", [
            ("docs/daemon/spend.md", "spend"),
            ("docs/daemon/trace.md", "trace"),
            ("docs/daemon/metrics.md", "metrics"),
            ("docs/daemon/score.md", "score"),
            ("docs/daemon/patterns.md", "patterns"),
            ("docs/daemon/bench.md", "bench"),
            ("docs/daemon/health.md", "health"),
            ("docs/daemon/evidence.md", "evidence"),
            ("docs/daemon/previews.md", "previews"),
            ("docs/daemon/guides.md", "review-guides"),
            ("docs/daemon/load.md", "load"),
        ]),
        ("What agents know", [
            ("docs/daemon/skills.md", "skills"),
            ("docs/daemon/writing.md", "writing"),
            ("docs/daemon/markdown.md", "markdown"),
            ("docs/daemon/guard.md", "guard"),
            ("docs/daemon/journals.md", "journals"),
            ("docs/daemon/search.md", "search"),
        ]),
        ("The intake", [
            ("docs/intake/README.md", "intake"),
            ("docs/intake/watches.md", "intake-watches"),
            ("docs/intake/envelope.md", "intake-envelope"),
            ("docs/intake/debounce.md", "intake-debounce"),
        ]),
    ]),
    ("Project", "project", "docs/prd.md", [
        ("Requirements", [
            ("docs/prd.md", "requirements"),
        ]),
        ("Decisions", []),
        ("Design notes", [
            ("docs/design/README.md", "design/"),
        ]),
    ]),
]

# A page of these folders that the table does not name joins this group, named after its file.
# Design notes follow their README's link order, then the alphabet.
FOLDERS = {
    "docs/daemon": ("Tasks and runs", ""),
    "docs/reference": ("Factory files", ""),
    "docs/intake": ("Sources and events", "sources/"),
    "docs/adapters": ("Adapters", "adapters/"),
    "docs/adr": ("Decisions", "decisions/"),
    "docs/design": ("Design notes", "design/"),
}

# The sections in the top bar, in order. Project is linked from the footer and left out of search.
TABS = ["Start", "Guides", "Reference", "Concepts"]
UNSEARCHED = ["Project"]

# Addresses of pages that were merged into others, and of built design notes that became pages:
# (old address, page, anchor).
MERGED = [
    ("docs/daemon/memory-gate.html", "docs/daemon/room.md", "memory-gate"),
    ("docs/daemon/agents-slice.html", "docs/daemon/room.md", "agents-slice"),
    ("docs/daemon/kept-runs.html", "docs/daemon/sessions.md", "kept-runs"),
    ("docs/design/standalone-runbooks.html", "docs/daemon/runbooks.md", "standalone-runbooks"),
    ("project/design/standalone-runbooks.html", "docs/daemon/runbooks.md", "standalone-runbooks"),
    ("docs/design/agent-markdown.html", "docs/daemon/markdown.md", "markdown-for-agent-text"),
    ("project/design/agent-markdown.html", "docs/daemon/markdown.md", "markdown-for-agent-text"),
]
