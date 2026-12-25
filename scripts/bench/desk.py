"""How long `priory desk --json` takes on a large made state, and whether two binaries print the same desk.

Usage: python3 scripts/bench/desk.py DIR BEFORE [AFTER] [RUNS]

DIR is a scratch folder it empties first. BEFORE, and AFTER when given, are `priory` binaries.
BEFORE makes the state's schema, then desk-state.sql beside this file fills it: 330,000 inbox rows
and no real data. Each binary reads its own copy of the state RUNS times, 3 by default, and the script
prints the best and the median in ms. With AFTER it then compares the two binaries' full output
and prints "same output" or each path that differs, and exits 1 on a difference.
"""
import json, os, shutil, sqlite3, statistics, subprocess, sys, time

DIR, BEFORE = sys.argv[1], sys.argv[2]
AFTER = sys.argv[3] if len(sys.argv) > 3 else None
RUNS = int(sys.argv[4]) if len(sys.argv) > 4 else 3
HERE = os.path.dirname(os.path.abspath(__file__))
shutil.rmtree(DIR, ignore_errors=True)
os.makedirs(f"{DIR}/home/priory")
os.makedirs(f"{DIR}/gh")


def env(db):
    # Nothing of the person's shell: no PRIORY_* or HERDR_* variable reaches a live state or bus.
    return {"PATH": "/usr/bin:/bin", "HOME": f"{DIR}/home", "XDG_STATE_HOME": f"{DIR}/home/state",
            "PRIORY_DB": db, "PRIORY_HOME": f"{DIR}/home/priory", "HERDR_BUS_DB": f"{DIR}/bus.db",
            "GH_CONFIG_DIR": f"{DIR}/gh"}


def desk(binary, db):
    began = time.perf_counter()
    out = subprocess.run([binary, "desk", "--json"], env=env(db), capture_output=True, text=True)
    took = (time.perf_counter() - began) * 1000
    if out.returncode != 0:
        sys.exit(f"{binary} desk --json exited {out.returncode}: {out.stderr.strip()}")
    return took, json.loads(out.stdout)


made = f"{DIR}/made.db"
desk(BEFORE, made)
db = sqlite3.connect(made)
began = time.perf_counter()
db.executescript(open(f"{HERE}/desk-state.sql").read())
db.close()
print(f"made the state in {time.perf_counter() - began:.1f} s")

outputs = {}
for name, binary in [("before", BEFORE), ("after", AFTER)]:
    if binary is None:
        continue
    copy = f"{DIR}/{name}.db"
    shutil.copy(made, copy)
    times = []
    for _ in range(RUNS):
        took, outputs[name] = desk(binary, copy)
        times.append(took)
    items = len(outputs[name]["items"])
    print(f"{name}: best {min(times):.0f} ms, median {statistics.median(times):.0f} ms, {items} items")


def diff(a, b, path="$"):
    if type(a) is not type(b):
        return [path]
    if isinstance(a, dict):
        return [p for key in sorted(set(a) | set(b)) for p in diff(a.get(key), b.get(key), f"{path}.{key}")]
    if isinstance(a, list):
        if len(a) != len(b):
            return [f"{path} ({len(a)} items, then {len(b)})"]
        return [p for i, (x, y) in enumerate(zip(a, b)) for p in diff(x, y, f"{path}[{i}]")]
    return [] if a == b else [path]


if AFTER:
    differs = diff(outputs["before"], outputs["after"])
    if not differs:
        print("same output")
    for path in differs[:40]:
        print("differs:", path)
    sys.exit(1 if differs else 0)
