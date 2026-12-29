"""Where Priory's time goes on a generated state: one table, and the same numbers as JSON.

Usage: python3 scripts/bench/speed.py [--scale N] [--runs N] [--rtt-ms MS] [--postgres URL]
                                     [--chromium PATH [--priory BIN]] [--json FILE]

It runs three ignored tests in a release build, which seed their own state in scratch folders:
`pass_costs` in priory-core times each step of a daemon pass and counts its statements, the bytes
it read and its calls on the log, `speed` in priory times each read a page makes, the commands
a run's hooks call and a request until the Desk shows it, and `start_speed` starts 5 tasks together
on a repository of 50,000 files and gives the daemon's longest pass meanwhile. It then weighs the
web view's bundle.
--scale multiplies the seeded counts, --runs sets the runs of each measure (7), and --rtt-ms is the
round trip to a Postgres log that the log calls are priced at (100). --postgres times the requests
again on that database, in a schema of its own, through a proxy that adds --rtt-ms to each round
trip. --chromium times the web view's first draw and refresh in that Chromium with
scripts/bench/browser.mjs, on the state's reads served by BIN, target/debug/priory by default.
It sets no budget.
"""
import argparse, gzip, json, os, shutil, subprocess, sys, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# The round trips one call on the Postgres log makes: a statement is a prepare and an execute, and
# a publish runs four statements in a transaction (crates/priory-intake/src/log/postgres.rs).
ROUND_TRIPS = {"read": 2, "ack": 2, "backlog": 2, "message": 2, "messages": 2, "holds": 2,
               "publish": 6, "publish_all": 6, "recent": 6, "declare": 0}


def speed_line(args, env):
    """Runs cargo with `args` and returns the JSON of its `speed` line."""
    done = subprocess.run(["cargo", *args], cwd=ROOT, env=env, capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"cargo {' '.join(args)} failed:\n{done.stdout[-3000:]}{done.stderr[-3000:]}")
    for line in done.stdout.splitlines():
        if line.startswith("speed {"):
            return json.loads(line[len("speed "):])
    sys.exit(f"cargo {' '.join(args)} printed no speed line:\n{done.stdout[-3000:]}")


def bundle():
    """Each file of the web view's bundle, as served and gzipped, in bytes."""
    dist = os.path.join(ROOT, "crates/priory-core/web/dist")
    parts = []
    for folder, _, files in os.walk(dist):
        for name in files:
            if not name.endswith((".js", ".css", ".wasm")):
                continue
            with open(os.path.join(folder, name), "rb") as file:
                data = file.read()
            parts.append({"file": os.path.relpath(os.path.join(folder, name), dist),
                          "bytes": len(data), "gzip": len(gzip.compress(data, 6))})
    return sorted(parts, key=lambda part: -part["bytes"])


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--scale", type=int, default=1)
    parser.add_argument("--runs", type=int, default=7)
    parser.add_argument("--rtt-ms", type=float, default=100.0)
    parser.add_argument("--postgres", metavar="URL")
    parser.add_argument("--chromium")
    parser.add_argument("--priory", default=os.path.join(ROOT, "target/debug/priory"))
    parser.add_argument("--json")
    options = parser.parse_args()
    # A worker's shell names live state: the tests must see none of it.
    env = {key: value for key, value in os.environ.items()
           if not key.startswith(("PRIORY_", "HERDR_")) and key != "TMUX"}
    # The pass asks tmux about its seeded runs: a folder of its own keeps it off this machine's.
    tmux = tempfile.mkdtemp(prefix="priory-speed-tmux-")
    env.update(LOAD_SCALE=str(options.scale), SPEED_RUNS=str(options.runs), TMUX_TMPDIR=tmux,
               SPEED_RTT_MS=str(int(options.rtt_ms)))
    features = []
    if options.postgres:
        env["SPEED_POSTGRES_URL"] = options.postgres
        features = ["--features", "postgres"]
    release = ["--release"]
    passes = speed_line(["test", "-p", "priory-core", *release, "--lib", "pass_costs", "--",
                         "--ignored", "--nocapture", "--exact", "daemon::pass_costs::pass_costs"], env)
    cli = speed_line(["test", "-p", "priory", *release, *features, "--test", "speed", "--",
                      "--ignored", "--nocapture", "--exact", "speed"], env)
    starts = speed_line(["test", "-p", "priory", *release, "--test", "runtime", "--", "--ignored",
                         "--nocapture", "--exact", "start_speed::starts_on_a_large_repository"], env)
    shutil.rmtree(tmux, ignore_errors=True)
    parts = bundle()
    for phase in passes["phases"]:
        trips = sum(ROUND_TRIPS.get(call, 2) * count for call, count in phase["log_calls"].items())
        phase["log_round_trips"] = trips
        phase["log_ms_at_rtt"] = trips * options.rtt_ms

    print(f"\nscale {options.scale}: pass seed {passes['seeded']}, cli seed {cli['seeded']}")
    print(f"\n{'daemon pass step':<40}{'ms':>9}{'stmts':>8}{'MB read':>9}{'log calls':>11} "
          f"{'log ms @' + str(int(options.rtt_ms)):>11}")
    for phase in passes["phases"]:
        read = phase["read_bytes"]
        calls = sum(phase["log_calls"].values())
        print(f"{phase['phase']:<40}{phase['ms']:>9.1f}{phase['statements']:>8}"
              f"{'' if read is None else f'{read / 1e6:.1f}':>9}{calls or '':>11}"
              f"{phase['log_ms_at_rtt'] or '':>11}")
    print(f"\n{'table':<12}{'MB':>9}{'index MB':>10}")
    for size in passes.get("sizes", []):
        print(f"{size['table']:<12}{size['bytes'] / 1e6:>9.1f}{size['index_bytes'] / 1e6:>10.1f}")
    print(f"\n{'group':<12}{'measure':<44}{'median':>9}{'p95':>9}{'worst':>9}{'bytes':>10}")
    for row in cli["measures"]:
        print(f"{row['group']:<12}{row['name']:<44}{row['median_ms']:>9.1f}{row['p95_ms']:>9.1f}"
              f"{row['worst_ms']:>9.1f}{row['bytes'] or '':>10}")
    print(f"\n{starts['tasks']} starts together on {starts['files']} files: all started in "
          f"{starts['all_started_s']:.1f} s, longest pass {starts['longest_pass_s']:.2f} s")
    print(f"{'worktree phase':<44}{'count':>9}{'s in all':>10}")
    for phase in starts["phases"]:
        print(f"{phase['phase']:<44}{phase['count']:>9}{phase['seconds']:>10.2f}")
    print(f"\n{'bundle file':<44}{'bytes':>12}{'gzip':>12}")
    for part in parts[:8]:
        print(f"{part['file']:<44}{part['bytes']:>12}{part['gzip']:>12}")
    browser = None
    if options.chromium:
        with tempfile.NamedTemporaryFile(suffix=".json") as out:
            done = subprocess.run(["node", "scripts/bench/browser.mjs", "--chromium", options.chromium,
                                   "--priory", options.priory, "--runs", str(options.runs),
                                   "--json", out.name], cwd=ROOT, env=env)
            if done.returncode != 0:
                sys.exit("scripts/bench/browser.mjs failed")
            browser = json.load(open(out.name))
    report = {"scale": options.scale, "runs": options.runs, "rtt_ms": options.rtt_ms,
              "pass": passes, "cli": cli, "starts": starts, "bundle": parts,
              "browser": browser}
    if options.json:
        with open(options.json, "w") as file:
            json.dump(report, file, indent=1)
        print(f"\nwrote {options.json}")


if __name__ == "__main__":
    main()
