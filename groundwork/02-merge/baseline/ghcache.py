"""Read-only GitHub REST access through `gh api`, with every response cached on disk.

A cached response is never fetched again unless refresh=True, so a rerun costs no API calls.
"""
import gzip
import json
import os
import re
import subprocess
import sys
import time

REPO = "repos/maxence-lefebvre/priory"
HERE = os.path.dirname(os.path.abspath(__file__))
CACHE = os.path.join(HERE, "cache")
FLOOR = 1500  # stop when fewer REST calls than this remain
_calls = 0


def _name(path):
    return re.sub(r"[^A-Za-z0-9._=-]+", "_", path).strip("_")


def _remaining():
    out = subprocess.run(["gh", "api", "rate_limit"], capture_output=True, text=True).stdout
    return json.loads(out)["resources"]["core"]["remaining"]


def _gh(path, jq=None):
    global _calls
    if _calls % 200 == 0:
        left = _remaining()
        if left < FLOOR:
            sys.exit(f"stopping: only {left} REST calls left")
    _calls += 1
    for attempt in range(4):
        done = subprocess.run(["gh", "api", f"{REPO}/{path}", *(["--jq", jq] if jq else [])], capture_output=True)
        if done.returncode == 0:
            return done.stdout
        error = done.stderr.decode(errors="replace")
        if "404" in error or "410" in error:
            return None
        time.sleep(5 * (attempt + 1))
    raise RuntimeError(f"gh api {path}: {error[:300]}")


def get(path, refresh=False, cache=CACHE, jq=None):
    """Return the parsed JSON of one GET, or None for a 404. `jq` keeps only part of a large response."""
    file = os.path.join(cache, _name(path) + ".json")
    if os.path.exists(file) and not refresh:
        with open(file) as handle:
            return json.load(handle)
    body = _gh(path, jq)
    value = json.loads(body) if body else None
    os.makedirs(cache, exist_ok=True)
    with open(file + ".tmp", "w") as handle:
        json.dump(value, handle)
    os.replace(file + ".tmp", file)
    return value


def pages(path, key=None, refresh=False, cache=CACHE):
    """Page by hand with per_page=100, because --paginate can stop after one page."""
    items, page = [], 1
    joiner = "&" if "?" in path else "?"
    while True:
        value = get(f"{path}{joiner}per_page=100&page={page}", refresh=refresh, cache=cache)
        batch = value[key] if key else value
        items.extend(batch)
        if len(batch) < 100:
            return items
        page += 1


def log(job_id, cache):
    """Return one job's log text, or None when GitHub no longer has it. Stored gzipped."""
    file = os.path.join(cache, f"{job_id}.log.gz")
    if os.path.exists(file):
        with gzip.open(file, "rt", errors="replace") as handle:
            return handle.read()
    if os.path.exists(file + ".missing"):
        return None
    body = _gh(f"actions/jobs/{job_id}/logs")
    os.makedirs(cache, exist_ok=True)
    if body is None:
        open(file + ".missing", "w").close()
        return None
    with gzip.open(file + ".tmp", "wb") as handle:
        handle.write(body)
    os.replace(file + ".tmp", file)
    with open(os.path.join(cache, "bytes.tsv"), "a") as handle:
        handle.write(f"{job_id}\t{len(body)}\n")
    return body.decode(errors="replace")


def calls():
    return _calls
