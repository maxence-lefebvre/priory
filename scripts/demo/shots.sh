#!/bin/sh
# Retakes the pictures the docs show: serves the demo, waits for it, then runs shoot.mjs into
# docs/images with the web view's own Playwright and Chromium.
# Usage: [PORT=N] [PRIORY_CHROMIUM=PATH] scripts/demo/shots.sh [PRIORY_BIN]
# PORT is 7391 by default, and OUT is docs/images. PRIORY_BIN defaults to target/debug/priory.
# SETS names the lists of shoot.mjs to take, "docs desk" by default. Other variables pass to
# shoot.mjs, such as SHOTS for other rows and WEB for this checkout's bundle.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
bin=${1:-$root/target/debug/priory}
port=${PORT:-7391}
out=${OUT:-$root/docs/images}
web=$root/crates/priory-core/web
playwright=$web/node_modules/playwright/index.mjs
[ -x "$bin" ] || { echo "shots.sh: no priory binary at $bin" >&2; exit 1; }
[ -e "$playwright" ] || { echo "shots.sh: run corepack pnpm install first" >&2; exit 1; }
if curl -s -o /dev/null "http://127.0.0.1:$port/"; then
  echo "shots.sh: port $port is in use; set PORT" >&2
  exit 1
fi
# The demo reads only its own folder, whatever this shell points at.
for name in $(env | sed -n -e 's/^\(PRIORY_[A-Z_]*\)=.*/\1/p' -e 's/^\(HERDR_[A-Z_]*\)=.*/\1/p'); do
  [ "$name" = PRIORY_CHROMIUM ] || unset "$name"
done
unset TMUX
dir=$(mktemp -d)
# The running task's terminal: a tmux server of the demo's own, its pane tagged as run 108's.
export TMUX_TMPDIR="$dir"
tmux new-session -d -s demo -x 96 -y 32 "cat '$here/terminal.txt'; exec sleep 900"
tmux set-option -p -t =demo: @priory demo-108
server=
# The demo's folds stop within a second of its server.
stop() {
  [ -z "$server" ] || { kill "$server" 2> /dev/null || true; wait "$server" 2> /dev/null || true; sleep 2; }
  server=
}
trap 'stop; tmux kill-server 2> /dev/null || true; rm -rf "$dir"' EXIT
# Each list of shoot.mjs, from its own seed: desk from desk.sql, docs from seed.sql.
for set in ${SETS:-docs desk}; do
  seed=$here/seed.sql
  [ "$set" != desk ] || seed=$here/desk.sql
  SEED=$seed PORT=$port sh "$here/serve.sh" "$dir/$set" "$bin" > "$dir/$set.log" 2>&1 &
  server=$!
  tries=0
  until curl -s -o /dev/null "http://127.0.0.1:$port/"; do
    tries=$((tries + 1))
    if [ "$tries" -gt 60 ] || ! kill -0 "$server" 2> /dev/null; then
      echo "shots.sh: the $set demo did not serve on port $port" >&2
      cat "$dir/$set.log" >&2
      exit 1
    fi
    sleep 1
  done
  SET=$set PORT=$port PLAYWRIGHT=$playwright node "$here/shoot.mjs" "$out"
  stop
done
for png in "$out"/*.png; do
  size=$(wc -c < "$png")
  [ "$size" -le 409600 ] || { echo "shots.sh: $png is $size bytes, over 400 KB" >&2; exit 1; }
done
