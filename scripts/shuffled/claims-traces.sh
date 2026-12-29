#!/bin/sh
# Writes what the shuffled test's daemon did on a runner as traces of the claims model, then checks
# each with TLC: docs/daemon/claims-trace.md says how to read the result.
# Usage: scripts/shuffled/claims-traces.sh [FOLDER]. PRIORY_SHUFFLE_SEED and PRIORY_SHUFFLE_CASES
# choose the orders, as for the shuffled test. TLC comes from `nix shell nixpkgs#tlaplus`.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$(mktemp -d)}
mkdir -p "$out"
PRIORY_SHUFFLE_TRACE="$out" cargo test -q --manifest-path "$root/Cargo.toml" -p priory-core --lib \
  shuffled_events_keep_the_rules >/dev/null
cp "$root/docs/daemon/claims.tla" "$root/docs/daemon/ClaimsTrace.tla" "$out/"
cd "$out"
refused=0
checked=0
for cfg in trace_*.cfg; do
  [ -e "$cfg" ] || continue
  name=${cfg%.cfg}
  log=$(nix shell nixpkgs#tlaplus -c env JAVA_OPTS=-Xmx512m tlc -workers 1 -config "$cfg" "$name.tla" 2>&1 || true)
  rm -rf states
  checked=$((checked + 1))
  if printf '%s\n' "$log" | grep -q "Invariant Unmatched is violated"; then
    echo "$name: the model allows it"
  else
    matched=$(printf '%s\n' "$log" | grep -o '"matched", [0-9]*' | tail -1 | grep -o '[0-9]*$' || echo 0)
    echo "$name: the model allows the first ${matched:-0} records only; see $out/$name.tla"
    refused=$((refused + 1))
  fi
done
echo "$checked traces in $out, $refused refused"
[ "$refused" -eq 0 ]
