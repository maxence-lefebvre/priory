#!/bin/sh
# Tests which parts of a Claude Code config folder Claude Code reads through a symbolic link, and
# whether a write through a link replaces it with a file. docs/design/multiple-accounts.md holds the
# results. It signs in to nothing: each `claude` gets a dummy API key and a local server that records
# every request and answers 500, all in a scratch HOME under TMPDIR. Needs claude and python3.
# TMPDIR must not lie in a Claude Code session's scratchpad, where Claude Code loads no CLAUDE.md.
set -eu

root=$(mktemp -d "${TMPDIR:-/tmp}/priory-links.XXXXXX")
main="$root/home/.claude"
second="$root/home/.claude-second"
work="$root/work"
port=${LINKS_PORT:-18791}
mkdir -p "$main/skills/probe-skill" "$main/agents" "$main/commands" "$main/projects" "$second" "$work"
mkdir -p "$root/market/.claude-plugin" "$root/market/probe/.claude-plugin" "$root/market/probe/skills/probe-plugin-skill"

cat >"$root/recorder.py" <<'EOF'
import http.server, sys
class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        with open(sys.argv[2], "ab") as log:
            log.write(body + b"\n")
        self.send_response(500)
        self.end_headers()
    def log_message(self, *args):
        pass
http.server.HTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
EOF

echo "MARKER_CLAUDE_MD" >"$main/CLAUDE.md"
printf -- '---\nname: probe-skill\ndescription: MARKER_SKILL\n---\nA probe.\n' >"$main/skills/probe-skill/SKILL.md"
printf -- '---\nname: probe-agent\ndescription: MARKER_AGENT\n---\nA probe.\n' >"$main/agents/probe-agent.md"
printf -- '---\ndescription: MARKER_COMMAND\n---\nA probe.\n' >"$main/commands/probe-command.md"
printf '{"model": "marker-settings-model"}\n' >"$main/settings.json"
printf '{"name": "probe-market", "owner": {"name": "probe"}, "plugins": [{"name": "probe", "source": "./probe"}]}\n' \
  >"$root/market/.claude-plugin/marketplace.json"
printf '{"name": "probe", "version": "1.0.0"}\n' >"$root/market/probe/.claude-plugin/plugin.json"
printf -- '---\nname: probe-plugin-skill\ndescription: MARKER_PLUGIN\n---\nA probe.\n' \
  >"$root/market/probe/skills/probe-plugin-skill/SKILL.md"

claude_in() {
  folder=$1
  shift
  (cd "$work" && env -i PATH="$PATH" HOME="$root/home" CLAUDE_CONFIG_DIR="$folder" \
    ANTHROPIC_API_KEY=dummy-key-signs-in-nothing ANTHROPIC_BASE_URL="http://127.0.0.1:$port" \
    DISABLE_TELEMETRY=1 CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1 timeout 60 claude "$@")
}

# The plugin is installed in the main folder, as a person installs one.
claude_in "$main" plugin marketplace add "$root/market" >/dev/null
claude_in "$main" plugin install probe@probe-market --scope user >/dev/null

for part in settings.json CLAUDE.md skills agents commands plugins projects; do
  ln -s "$main/$part" "$second/$part"
done

# Prints each marker the requests of one `claude -p` in `folder` carry.
markers() {
  rm -f "$root/requests.log"
  python3 -I "$root/recorder.py" "$port" "$root/requests.log" &
  server=$!
  sleep 1
  claude_in "$1" -p hi --max-turns 1 >/dev/null 2>&1 || true
  kill "$server"
  grep -o 'MARKER_[A-Z_]*\|marker-settings-model' "$root/requests.log" 2>/dev/null | sort -u | tr '\n' ' '
}

echo "claude $(claude --version)"
echo "control, the main folder itself: $(markers "$main")"
echo "through links, a folder that never signed in: $(markers "$second")"
transcripts=$(find "$main/projects" -name '*.jsonl' | wc -l)
echo "transcripts in the target of projects/: $transcripts"

kind() {
  if [ -L "$1" ]; then echo link; elif [ -e "$1" ]; then echo file; else echo missing; fi
}
claude_in "$second" plugin disable probe@probe-market --scope user >/dev/null 2>&1 || true
echo "settings.json after a plugin disable through it: $(kind "$second/settings.json"), main's enabledPlugins: $(grep -o '"probe@probe-market": [a-z]*' "$main/settings.json" || echo none)"
claude_in "$second" plugin enable probe@probe-market --scope user >/dev/null 2>&1 || true
echo "settings.json after a plugin enable through it: $(kind "$second/settings.json")"
for part in CLAUDE.md skills agents commands plugins projects; do
  echo "$part after the runs: $(kind "$second/$part")"
done
rm -rf "$root"
