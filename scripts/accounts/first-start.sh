#!/bin/sh
# Tests which questions an interactive Claude Code asks in a new config folder, started in tmux with
# the flags Priory gives a run. docs/design/multiple-accounts.md holds the results. It signs in to
# nothing: `claude` gets a dummy API key and a local server that answers 500, all in a scratch HOME
# under TMPDIR. Each start seeds the folder's .claude.json with one more key. Needs claude, tmux and
# python3.
set -eu

root=$(mktemp -d "${TMPDIR:-/tmp}/priory-first-start.XXXXXX")
port=${FIRST_START_PORT:-18792}
key=dummy-key-signs-in-nothing
# Claude Code keeps an approved key by its last 20 characters.
tail=$(printf %s "$key" | tail -c 20)

cat >"$root/server.py" <<'EOF'
import http.server, sys
class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers.get("content-length", 0)))
        self.send_response(500)
        self.end_headers()
    do_GET = do_POST
    def log_message(self, *args):
        pass
http.server.HTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
EOF
python3 -I "$root/server.py" "$port" &
server=$!
trap 'kill "$server"' EXIT
printf '{"permissions": {"allow": [], "deny": []}}\n' >"$root/settings.json"
printf '{"mcpServers": {}}\n' >"$root/mcp.json"

# Prints the first question, or the prompt, that a start in a folder seeded with `seed` shows.
# `@WORK@` in `seed` stands for the run's folder.
first_screen() {
  label=$1
  seed=$2
  count=$((count + 1))
  # A short folder name, since a tmux socket's path may not be long.
  run="$root/$count"
  mkdir -p "$run/home/.claude" "$run/folder" "$run/work"
  chmod 700 "$run/folder"
  if [ -n "$seed" ]; then
    printf '%s\n' "$seed" | sed "s|@WORK@|$run/work|g" >"$run/folder/.claude.json"
  fi
  env -u TMUX tmux -S "$run/tmux" new-session -d -x 200 -y 50 -s probe -c "$run/work" \
    -e HOME="$run/home" -e CLAUDE_CONFIG_DIR="$run/folder" \
    -e ANTHROPIC_API_KEY="$key" -e ANTHROPIC_BASE_URL="http://127.0.0.1:$port" \
    -e DISABLE_TELEMETRY=1 -e CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 -- \
    env PATH="$PATH" claude --session-id 11111111-2222-3333-4444-555555555555 \
    --append-system-prompt probe --permission-mode "${FIRST_START_MODE:-acceptEdits}" \
    --settings "$root/settings.json" --strict-mcp-config --mcp-config "$root/mcp.json"
  sleep 10
  shown=$(env -u TMUX tmux -S "$run/tmux" capture-pane -p -t probe |
    grep -m 1 -E 'Choose the text style|Trust this folder|Detected a custom API key|^❯' |
    sed -e 's/^ *//' -e 's/^❯.*/the prompt, ready for a task/' || true)
  env -u TMUX tmux -S "$run/tmux" kill-server 2>/dev/null || true
  echo "$label: ${shown:-nothing known}"
}

count=0
echo "claude $(claude --version)"
first_screen "a new folder" ""
first_screen "hasCompletedOnboarding" '{"hasCompletedOnboarding": true}'
first_screen "and folder trust" '{"hasCompletedOnboarding": true, "projects": {"@WORK@": {"hasTrustDialogAccepted": true}}}'
first_screen "and the dummy key approved" "{\"hasCompletedOnboarding\": true, \"customApiKeyResponses\": {\"approved\": [\"$tail\"], \"rejected\": []}, \"projects\": {\"@WORK@\": {\"hasTrustDialogAccepted\": true}}}"
