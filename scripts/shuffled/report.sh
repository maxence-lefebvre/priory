#!/bin/sh
# Opens one issue labelled `shuffled` with each failing part's seed, its replay command and its
# shortest sequence, or comments on the open one. Needs gh, GH_TOKEN and GITHUB_REPOSITORY.
# Usage: report.sh CASES LOG...
set -eu
cases=$1
shift
body=$(mktemp)
for log in "$@"; do
  grep -q 'Test failed: ' "$log" || continue
  # The panic message: the seed, the broken rule, then the sequence as Rust, up to its `];`.
  failure=$(awk '/Test failed: /{on=1; sub(/.*Test failed: /, "")} on{print} on && /\];/{exit}' "$log" \
    | sed 's/\];.*/];/')
  seed=$(printf '%s\n' "$failure" | sed -n '1s/^PRIORY_SHUFFLE_SEED=\([0-9]*\) .*/\1/p')
  rule=$(printf '%s\n' "$failure" | sed -n '1s/^PRIORY_SHUFFLE_SEED=[0-9]* //p')
  {
    echo "Seed $seed, in a run of $cases cases: $rule"
    echo
    echo "Replay it:"
    echo
    echo '```sh'
    echo "PRIORY_SHUFFLE_SEED=$seed PRIORY_SHUFFLE_CASES=$cases cargo test -p priory-core --release --lib shuffled_events_keep_the_rules -- --nocapture"
    echo '```'
    echo
    echo "Its shortest sequence, to paste into a fixed case of \`crates/priory-core/src/daemon/shuffled/mod.rs\`:"
    echo
    echo '```rust'
    printf '%s\n' "$failure" | sed '1d'
    echo '```'
    echo
  } >> "$body"
done
if [ ! -s "$body" ]; then
  echo "no part printed a failing sequence"
  exit 0
fi
echo "Found by ${GITHUB_SERVER_URL:-https://github.com}/$GITHUB_REPOSITORY/actions/runs/${GITHUB_RUN_ID:-0}." >> "$body"
gh label create shuffled --repo "$GITHUB_REPOSITORY" --color d93f0b \
  --description "A sequence the shuffled test's nightly search found" --force
issue=$(gh issue list --repo "$GITHUB_REPOSITORY" --label shuffled --state open --limit 1 \
  --json number --jq '.[0].number // empty')
if [ -n "$issue" ]; then
  gh issue comment "$issue" --repo "$GITHUB_REPOSITORY" --body-file "$body"
else
  gh issue create --repo "$GITHUB_REPOSITORY" --label shuffled \
    --title "The shuffled test found an order of events that breaks a rule" --body-file "$body"
fi
