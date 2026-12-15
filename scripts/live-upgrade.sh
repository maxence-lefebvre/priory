#!/bin/sh
# Builds the commit this branch forked from main, and this branch with one more, additive,
# migration, then runs the live-run upgrade test between them and back:
# `scripts/live-upgrade.sh [REVISION]`. CI's `live-upgrade` job runs it.
# If that fork point does not build, it uses the first of its 5 first-parent ancestors that does.
set -eu
root=$(git rev-parse --show-toplevel)
# Not the last release: a migration since it that is not additive would rightly refuse the rollback.
base=$(git -C "$root" merge-base HEAD origin/main)
work=$(mktemp -d)
trap 'git -C "$root" worktree remove --force "$work/old" 2>/dev/null; rm -rf "$work"' EXIT

build_old() {
  git -C "$root" worktree add --detach "$work/old" "$1" >/dev/null
  cargo build -q -p priory --manifest-path "$work/old/Cargo.toml" --target-dir "$root/target/live-upgrade/old"
}
if [ $# -gt 0 ]; then
  build_old "$1"
else
  # A broken main must not block the pull request that fixes it.
  tag=
  for candidate in $(git -C "$root" rev-list --first-parent --max-count=6 "$base"); do
    if build_old "$candidate"; then tag=$candidate; break; fi
    git -C "$root" worktree remove --force "$work/old"
  done
  [ -n "$tag" ] || { echo "live-upgrade: neither $base nor its 5 first-parent ancestors build" >&2; exit 1; }
  [ "$tag" = "$base" ] || echo "live-upgrade: $(git -C "$root" rev-parse --short "$base") does not build, using $(git -C "$root" rev-parse --short "$tag")"
fi

# A copy of this branch whose state gains a table, as an additive release does.
mkdir "$work/new"
git -C "$root" ls-files -z | (cd "$root" && xargs -0 cp --parents -t "$work/new")
python3 - "$work/new/crates/priory-core/src/state.rs" "$work/new/crates/priory-core/src/state/versions.rs" <<'PY'
import re, sys
root, path = sys.argv[1], sys.argv[2]
text = open(root).read()
version = int(re.search(r"const VERSION: i64 = (\d+);", text).group(1))
new = version + 1
open(root, "w").write(text.replace(f"const VERSION: i64 = {version};", f"const VERSION: i64 = {new};", 1))
text = open(path).read()
text = text.replace("/// Each schema change in order", f'''const SCHEMA_{new}: &str = "
CREATE TABLE IF NOT EXISTS live_upgrade (id INTEGER PRIMARY KEY, note TEXT);
ALTER TABLE inbox ADD COLUMN live_upgrade TEXT DEFAULT 'x';
PRAGMA user_version = {new};
";

/// Each schema change in order''', 1)
text = re.sub(r"(const MIGRATIONS: \[&str; VERSION as usize\] = \[.*?)(\n\];)", lambda m: m.group(1) + f" SCHEMA_{new}," + m.group(2), text, count=1, flags=re.S)
text = re.sub(r"(const KINDS: \[Kind; VERSION as usize - UNDECLARED\] = \[)(.*?)(\];)", lambda m: m.group(1) + m.group(2) + ("" if m.group(2).strip() == "" or m.group(2).rstrip().endswith(",") else ", ") + "Kind::Additive" + m.group(3), text, count=1, flags=re.S)
open(path, "w").write(text)
PY
cargo build -q -p priory --manifest-path "$work/new/Cargo.toml" --target-dir "$root/target/live-upgrade/new"

PRIORY_TEST_OLD="$root/target/live-upgrade/old/debug/priory" \
PRIORY_TEST_NEW="$root/target/live-upgrade/new/debug/priory" \
  cargo test -p priory --manifest-path "$root/Cargo.toml" --test runtime -- --ignored --exact \
  live_upgrade::processes_that_outlive_an_upgrade_and_its_rollback_keep_working
