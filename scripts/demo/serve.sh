#!/bin/sh
# Seeds a scratch state with synthetic data and serves it on 127.0.0.1:$PORT, 7391 by default, for
# 15 minutes, with a daemon pass that folds each write the page makes.
# Usage: [PORT=N] [SEED=FILE] scripts/demo/serve.sh DIR [PRIORY_BIN]
# SEED is the SQL that fills the state, seed.sql by default; desk.sql holds the README's Desk.
# DIR is a new or scratch folder. PRIORY_BIN defaults to target/debug/priory.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
dir=${1:?usage: serve.sh DIR [PRIORY_BIN]}
bin=${2:-$root/target/debug/priory}
port=${PORT:-7391}
mkdir -p "$dir/home" "$dir/factory"
cp -R "$root/examples/batches/." "$dir/factory/"
cp "$here/prices.toml" "$dir/factory/prices.toml"
# seed.sql's runners: this machine and the two whose tasks and asks it mirrors
runners="$dir/factory/runners"
mv "$runners/my-machine.toml" "$runners/workstation.toml"
cp "$runners/workstation.toml" "$runners/laptop.toml"
cp "$runners/workstation.toml" "$runners/desktop.toml"
sed -i 's/^name = .*/name = "shop"/' "$dir/factory/factory.toml"
# the memory a seeded candidate replaces
mkdir -p "$dir/factory/memories"
printf -- '---\nname: release-day\ndescription: When releases go out. Read it before you plan or merge a change near a release.\n---\nReleases go out on Tuesdays. Merge nothing risky on a Monday afternoon.\n' > "$dir/factory/memories/release-day.md"
# the triggers whose journals seed.sql fills
schedule='source = "schedule"\nrepo = "example/shop"\nworkflow = "implement"\n'
# the abbot's triggers start its wake, whose first step is a triage
wake='source = "schedule"\nrepo = "example/shop"\nworkflow = "wake"\n'
printf "$wake"'at = "07:00"\n\n[journal]\nkeep = "60d"\nreads = ["weekly-retro"]\n' > "$dir/factory/triggers/daily-report.toml"
printf "$schedule"'at = "16:00"\n' > "$dir/factory/triggers/weekly-retro.toml"
printf "$wake"'at = "06:00"\n\n[journal]\nkeep = 200\n' > "$dir/factory/triggers/deps-upgrade.toml"
# the abbot whose page seed.sql's labels fill
mkdir -p "$dir/factory/agents/lookout" "$dir/factory/agents/lookout-triage" "$dir/factory/abbots"
printf '+++\ndescription = "Watches the reports."\nharness = "claude-code"\n+++\nYou watch the reports.\n' > "$dir/factory/agents/lookout/agent.md"
printf '+++\ndescription = "Sorts the reports."\nharness = "claude-code"\nmodel = "haiku"\n+++\nYou sort one report.\n' > "$dir/factory/agents/lookout-triage/agent.md"
printf 'start = "triage"\n\n[[steps]]\nid = "triage"\ndecides = "model"\nagent = "lookout-triage"\nprompt = "Sort the report."\neffect = "read"\nnext = { ignore = "done", note = "done", act = "act", ask = "act" }\n\n[[steps]]\nid = "act"\ndecides = "model"\nagent = "lookout"\nprompt = "Act on the report."\neffect = "reversible"\nnext = { acted = "done", failed = "stop" }\n' > "$dir/factory/workflows/wake.toml"
printf 'name = "Lookout"\ndescription = "Watches the daily report and the deps upgrade."\nagent = "lookout"\nlane = "ops/reports"\ntriggers = ["daily-report", "deps-upgrade"]\navatar = "abbots/lookout.svg"\n\n[caps]\nday = 5.0\nburn = 1.0\nworkers = 2\n\n[projects.reports]\nname = "Report cleanup"\nsource = { label = "team=ops" }\ngoal = "Every morning report lands with no open picks."\nworkers = 1\n' > "$dir/factory/abbots/lookout.toml"
# two more abbots, so the rail and More have an order to change
printf "$wake"'at = "08:00"\n' > "$dir/factory/triggers/standup.toml"
printf "$wake"'at = "17:00"\ndays = ["fri"]\n' > "$dir/factory/triggers/retro.toml"
printf 'name = "Bonjour"\ndescription = "Runs the morning standup."\nagent = "lookout"\nlane = "ops/reports"\ntriggers = ["standup"]\n' > "$dir/factory/abbots/bonjour.toml"
printf 'name = "Scribe"\ndescription = "Writes the weekly retro."\nagent = "lookout"\nlane = "ops/reports"\ntriggers = ["retro"]\n' > "$dir/factory/abbots/scribe.toml"
# its avatar: a 64 by 64 viewBox with no width or height, as an abbot's SVG usually is
printf '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" fill="#2f6f73"/><circle cx="32" cy="27" r="11" fill="#f2efe6"/><path d="M14 56c3-11 10-16 18-16s15 5 18 16z" fill="#f2efe6"/></svg>\n' > "$dir/factory/abbots/lookout.svg"
printf '\n[serve]\nlisten = "127.0.0.1:%s"\ntoken_env = "PRIORY_TOKEN"\n' "$port" >> "$dir/factory/factory.toml"
# A weekday cap on the 7-day window, and a reading of both windows near it, so the top bar's plan
# usage meters show. HOME is the folder's own, so no reading of this machine's account reaches the page.
printf '\n[caps.usage.seven_day]\nceiling = 60\nwhen = { days = ["mon", "tue", "wed", "thu", "fri"] }\n' >> "$dir/factory/factory.toml"
mkdir -p "$dir/userhome/.cache/over9k/usage"
now=$(date +%s)
printf '{"at": %s, "five_hour": {"used_percentage": 46, "resets_at": %s}, "seven_day": {"used_percentage": 54, "resets_at": %s}}\n' "$now" $((now + 7800)) $((now + 280000)) > "$dir/userhome/.cache/over9k/usage/claude.json"
unset PRIORY_FACTORY
# The page's writes go to a log of the folder's own, and no GitHub login reaches the folds.
mkdir -p "$dir/gh"
export PRIORY_DB="$dir/state.db" PRIORY_HOME="$dir/home" PRIORY_TOKEN=demo-token HERDR_BUS_DB="$dir/bus.db" GH_CONFIG_DIR="$dir/gh"
[ ! -e "$PRIORY_DB" ] || { echo "serve.sh: $PRIORY_DB exists; give a new folder" >&2; exit 1; }
"$bin" tasks --json > /dev/null # any verb creates and migrates the state
sqlite3 "$PRIORY_DB" < "${SEED:-$here/seed.sql}"
# Each step's stage, as a daemon records it when it loads the factory, so Work's floor has columns.
"$bin" check --explain --json "$dir/factory" | node -e 'let s = ""; process.stdin.on("data", (d) => s += d).on("end", () => { for (const { workflow, step, stage } of JSON.parse(s).stages) console.log(`INSERT OR REPLACE INTO step_stages VALUES ('"'"'${workflow}'"'"', '"'"'${step}'"'"', '"'"'${stage}'"'"');`); })' | sqlite3 "$PRIORY_DB"
# ENG-212's clone, and its pull request's head on GitHub
clone="$PRIORY_HOME/repos/example/shop"
branch=eng-212-retry-invoice-emails
head=$(node "$here/review.mjs" "$clone")
# A teammate's pull request, #215, that no task holds: the review page reads it at /review/example/shop/215
mate=$(node "$here/teammate.mjs" "$clone")
# and the person's two drafts on it, so its end shows with Approve, Request changes and Comment
node "$here/teammate.mjs" "$clone" drafts "$mate" | sqlite3 "$PRIORY_DB"
sqlite3 "$PRIORY_DB" "UPDATE inbox SET data = json_set(data, '\$.head_sha', '$head') WHERE subject = 'example/shop#212' AND json_extract(data, '\$.head_sha') IS NOT NULL"
# A ready review guide at that head, as a run would have written it
node "$here/guide.mjs" "$clone" "$head" | sqlite3 "$PRIORY_DB"
# Its review's comments: two on code and a pin on a screenshot, so the end shows with no run
[ "$(sqlite3 "$PRIORY_DB" "SELECT key FROM tasks WHERE id = 1")" != ENG-212 ] || node "$here/drafts.mjs" "$clone" "$head" "$PRIORY_HOME" | sqlite3 "$PRIORY_DB"
# The demo's own GitHub: a bare repository that git reads for every github.com address, so the
# review page's diff reads with no network and no login, and nothing reaches the real GitHub.
github="$dir/github/example/shop.git"
git init --quiet --bare "$github"
GIT_CONFIG_GLOBAL=/dev/null git -C "$clone" push --quiet "$github" main:refs/heads/main "$branch:refs/heads/$branch" "$branch:refs/pull/212/head" \
  dana/invoice-due-date:refs/heads/dana/invoice-due-date dana/invoice-due-date:refs/pull/215/head
printf '[url "file://%s/github/"]\n\tinsteadOf = https://github.com/\n' "$dir" > "$dir/gitconfig"
export GIT_CONFIG_GLOBAL="$dir/gitconfig" GIT_CONFIG_SYSTEM=/dev/null
# Its API: `gh` answers ENG-212's pull request and the teammate's, keeps the reviews the page sends
# in gh/reviews.jsonl, and refuses every other call (gh.mjs).
mkdir -p "$dir/bin"
printf '{"body": "## Why\\n\\nA failed invoice email is lost today. This sends it again up to five times, and the wait doubles: 1, 2, 4, 8 and 16 minutes.\\n\\n## How\\n\\n- `crates/billing/src/backoff.rs` holds the wait.\\n- Each retry step has its own file in `crates/billing/src/retry/`.\\n- `docs/retries.md` says how a retry works.\\n\\n## Tests\\n\\nThe mailer tests pass: 48 passed, 0 failed.", "head": {"sha": "%s"}, "updated_at": "2026-01-02T10:00:00Z"}\n' "$head" > "$dir/bin/pull-212.json"
printf '{"body": "Reminders say when an invoice is due, in the customer'"'"'s time zone, so nobody reads a UTC date.", "title": "Name the due date in invoice reminders", "state": "open", "merged": false, "user": {"login": "dana-teammate"}, "base": {"ref": "main"}, "head": {"sha": "%s", "ref": "dana/invoice-due-date"}, "html_url": "https://github.com/example/shop/pull/215", "updated_at": "2026-01-03T09:00:00Z"}\n' "$mate" > "$dir/bin/pull-215.json"
printf '#!/bin/sh\nexec node "%s/gh.mjs" "%s" "$@"\n' "$here" "$dir" > "$dir/bin/gh"
chmod +x "$dir/bin/gh"
export PATH="$dir/bin:$PATH"
# The server publishes the page's writes, and only a daemon folds them. A `daemon --once` folds them
# and starts no run, but it also moves the revision on each pass, so it runs only after a new write.
# Its own pass publishes one priory.watch.posted, which is no write.
# The daemon takes this machine's runner from its hostname, so it reads `workstation` from a copy of /proc.
mkdir -p "$dir/proc/sys/kernel"
for entry in /proc/*; do
  case ${entry##*/} in sys | [0-9]*) continue ;; esac
  ln -s "$entry" "$dir/proc/${entry##*/}"
done
echo workstation > "$dir/proc/sys/kernel/hostname"
fold() {
  # Away from the script's output, so a caller that reads it to its end does not wait on the folds.
  # dash keeps copies of the output it redirects for a function call, so this redirects inside.
  exec < /dev/null > /dev/null 2>&1
  seen=0
  # $$ is the server once exec runs, so the folds end with it.
  while kill -0 $$ 2> /dev/null && sleep 1; do
    now=$(sqlite3 "$HERDR_BUS_DB" "SELECT coalesce(max(seq), 0) FROM messages WHERE type <> 'priory.watch.posted'" 2> /dev/null) || now=0
    [ "$now" != "$seen" ] || continue
    seen=$now
    PRIORY_PROC="$dir/proc" "$bin" daemon --once "$dir/factory" > /dev/null 2>&1 || true
  done
}
export HOME="$dir/userhome"
unset CLAUDE_CONFIG_DIR
fold &
exec timeout 900 "$bin" serve "$dir/factory"
