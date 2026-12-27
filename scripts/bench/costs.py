"""How long `priory costs --json` takes on 90 days of 3 runners, before and after a change.

Usage: python3 scripts/bench/costs.py DIR BEFORE [AFTER] [RUNS]

DIR is a scratch folder it empties first. BEFORE, and AFTER when given, are `priory` binaries.
BEFORE makes the state's schema, then costs-state.sql beside this file fills it. Each binary reads
its own copy of the state, after one `priory daemon --once` of its own, RUNS times per window, 5 by default, and the script prints the best and
the median in ms. AFTER also reads the split by task and one machine, which BEFORE may lack. It
deletes the copies when done.
"""
import os, shutil, sqlite3, statistics, subprocess, sys, time

DIR, BEFORE = sys.argv[1], sys.argv[2]
AFTER = sys.argv[3] if len(sys.argv) > 3 else None
RUNS = int(sys.argv[4]) if len(sys.argv) > 4 else 5
HERE = os.path.dirname(os.path.abspath(__file__))
shutil.rmtree(DIR, ignore_errors=True)
os.makedirs(f"{DIR}/home/priory")
os.makedirs(f"{DIR}/gh")
FACTORY = f"{DIR}/factory"
FILES = {
    "factory.toml": 'name = "bench"\n',
    "prices.toml": "[m1]\ninput = 1.0\noutput = 2.0\ncache_read = 0.1\ncache_write = 1.25\n",
    "agents/implementer/agent.md": '+++\ndescription = "Implements one task."\nharness = "claude-code"\n+++\n',
    "workflows/implement.toml": 'start = "implement"\n\n[[steps]]\nid = "implement"\ndecides = "model"\n'
    'agent = "implementer"\nprompt = "Implement the issue."\neffect = "reversible"\n'
    'next = { passed = "done", failed = "stop" }\n',
    **{f"runners/{runner}.toml": 'platform = { os = "linux" }\n' for runner in ["box", "laptop", "server"]},
}
# The daemon tick that migrates a copy runs the factory without its runners, which name no machine.
for folder in [FACTORY, f"{DIR}/alone"]:
    for path, content in FILES.items():
        if folder == FACTORY or not path.startswith("runners/"):
            os.makedirs(os.path.dirname(f"{folder}/{path}"), exist_ok=True)
            open(f"{folder}/{path}", "w").write(content)


def env(db):
    # Nothing of the person's shell: no PRIORY_* or HERDR_* variable reaches a live state or bus.
    return {"PATH": "/usr/bin:/bin", "HOME": f"{DIR}/home", "XDG_STATE_HOME": f"{DIR}/home/state",
            "PRIORY_DB": db, "PRIORY_HOME": f"{DIR}/home/priory", "HERDR_BUS_DB": f"{DIR}/bus.db",
            "GH_CONFIG_DIR": f"{DIR}/gh", "TZ": "Europe/Paris"}


def costs(binary, db, args):
    began = time.perf_counter()
    out = subprocess.run([binary, "costs", FACTORY, "--json", *args], env=env(db), capture_output=True)
    if out.returncode != 0:
        sys.exit(f"{binary} costs {' '.join(args)} exited {out.returncode}: {out.stderr.decode().strip()}")
    return (time.perf_counter() - began) * 1000


made = f"{DIR}/made.db"
subprocess.run([BEFORE, "tasks"], env=env(made), capture_output=True, check=True)
db = sqlite3.connect(made)
db.executescript(open(f"{HERE}/costs-state.sql").read())
db.close()

WINDOWS = [[], ["--since", "90 days"], ["--since", "90 days", "--by", "machine"]]
MORE = [["--since", "90 days", "--by", "task"], ["--since", "90 days", "--machine", "laptop"]]
for name, binary in [("before", BEFORE), ("after", AFTER)]:
    if binary is None:
        continue
    copy = f"{DIR}/{name}.db"
    shutil.copy(made, copy)
    # A binary of a newer schema reads the state once its daemon migrated it.
    subprocess.run([binary, "daemon", f"{DIR}/alone", "--once"], env=env(copy), capture_output=True, check=True)
    db = sqlite3.connect(copy)
    db.execute("INSERT OR REPLACE INTO runner (id, name) VALUES (1, 'box')")
    db.commit()
    db.close()
    costs(binary, copy, [])
    for args in WINDOWS + (MORE if name == "after" else []):
        times = [costs(binary, copy, args) for _ in range(RUNS)]
        print(f"{name} {' '.join(args) or 'week'}: best {min(times):.0f} ms, median {statistics.median(times):.0f} ms")
shutil.rmtree(DIR, ignore_errors=True)
