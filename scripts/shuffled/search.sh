#!/bin/sh
# Runs the shuffled test's binary BIN in PARTS parallel parts of CASES cases each, part N with
# seed BASE + N, and writes each part's output to OUT/part-N.log. Fails when a part fails.
# Usage: search.sh BIN CASES BASE PARTS OUT
set -u
bin=$1 cases=$2 base=$3 parts=$4 out=$5
mkdir -p "$out"
part=0
while [ "$part" -lt "$parts" ]; do
  seed=$((base + part))
  (
    start=$(date +%s)
    PRIORY_SHUFFLE_SEED=$seed PRIORY_SHUFFLE_CASES=$cases "$bin" shuffled_events_keep_the_rules \
      > "$out/part-$part.log" 2>&1
    echo "seed $seed: $cases cases, exit $?, $(($(date +%s) - start)) s" >> "$out/part-$part.log"
  ) &
  part=$((part + 1))
done
wait
failed=0
for log in "$out"/part-*.log; do
  tail -n 1 "$log"
  tail -n 1 "$log" | grep -q ', exit 0, ' || failed=1
done
exit "$failed"
