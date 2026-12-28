"""Fill the cache that baseline.py reads: CI runs per UTC day, all pull requests, jobs of the window's runs."""
import sys
from datetime import date, timedelta

import ghcache

FIRST_DAY = date(2026, 11, 17)  # the repository's first CI run
TODAY = date(2026, 12, 28)
WINDOW_DAYS = 7


def ci_runs(day, refresh=False):
    span = f"{day}T00:00:00Z..{day}T23:59:59Z"
    return ghcache.pages(f"actions/workflows/ci.yml/runs?created={span}", key="workflow_runs", refresh=refresh)


def all_ci_runs():
    runs, day = [], FIRST_DAY
    while day <= TODAY:
        runs.extend(ci_runs(day))
        day += timedelta(days=1)
    return runs


def pulls():
    return ghcache.pages("pulls?state=all&sort=created&direction=asc")


def jobs(run_id):
    return ghcache.pages(f"actions/runs/{run_id}/jobs?filter=latest", key="jobs")


def in_window(run):
    start = TODAY - timedelta(days=WINDOW_DAYS)
    return str(start) <= run["created_at"][:10] < str(TODAY)


if __name__ == "__main__":
    runs = all_ci_runs()
    print("CI runs", len(runs), flush=True)
    print("pull requests", len(pulls()), flush=True)
    window = [run for run in runs if in_window(run)]
    for count, run in enumerate(window):
        jobs(run["id"])
        if count % 100 == 0:
            print("jobs", count, "of", len(window), "calls", ghcache.calls(), flush=True)
    print("done, calls", ghcache.calls())
