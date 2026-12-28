"""Baseline for the path from a finished agent to main, over the 7 full UTC days before TODAY.

Reads only the cache that fetch.py filled, plus `git log` of origin/main. Run fetch.py first.
Prints a table and writes baseline.json beside this file.
"""
import collections
import json
import os
import re
import subprocess
from datetime import datetime, timedelta, timezone

import fetch

REPO = "/home/user/priory"
HERE = os.path.dirname(os.path.abspath(__file__))
END = datetime(fetch.TODAY.year, fetch.TODAY.month, fetch.TODAY.day, tzinfo=timezone.utc)
START = END - timedelta(days=fetch.WINDOW_DAYS)
SHARD = re.compile(r"^test \(\d+\)$")
FIX_START = r"(Fix|Stop|Repair|Recover|Restore|Correct|Revert)\b"
FIX_WORD = r"\b(fix(es|ed)?|bugs?|flak\w*|race[sd]?|broken|wrong\w*|stale|leak\w*|regress\w*|no longer|crash\w*|stuck|hangs?|hung|lost|twice)\b"
# The scouts' wider class (cls.py, "fix/hardening"): a first word from this list, or one of these phrases.
WIDE_FIRST = set("fix stop keep hold repair refuse never wait bound cap recover survive retry restore guard close clear "
                 "count end carry settle free reclaim finish clean kill drain avoid prevent handle tolerate don't no require".split())
WIDE_WORD = r"\b(fix|flak|no longer|instead of|in place of|rather than|survive|race|broken|wrong|stale|leak|twice|lost)\b"


def when(text):
    return datetime.fromisoformat(text.replace("Z", "+00:00"))


def minutes(start, end):
    return (when(end) - when(start)).total_seconds() / 60


def quantile(values, share):
    """Linear interpolation between the two nearest ranks."""
    ordered = sorted(values)
    if not ordered:
        return None
    spot = share * (len(ordered) - 1)
    low = int(spot)
    high = min(low + 1, len(ordered) - 1)
    return ordered[low] + (ordered[high] - ordered[low]) * (spot - low)


def spread(values, digits=1):
    values = list(values)
    if not values:
        return {"n": 0}
    return {"n": len(values), "median": round(quantile(values, 0.5), digits), "p90": round(quantile(values, 0.9), digits),
            "mean": round(sum(values) / len(values), digits)}


def share(part, whole):
    return {"n": part, "of": whole, "percent": round(100 * part / whole, 1) if whole else None}


def kind(run):
    if run["event"] == "pull_request":
        return "pull request"
    if run["event"] == "push" and run["head_branch"] == "main":
        return "main"
    return "other"


def is_wide_fix(subject):
    first = subject.split()[0].rstrip(":").lower()
    return first in WIDE_FIRST or bool(re.search(WIDE_WORD, subject, re.I))


def is_fix(subject):
    return bool(re.match(FIX_START, subject) or re.search(FIX_WORD, subject, re.I))


def ci(runs, start=START):
    window = [run for run in runs if start <= when(run["created_at"]) < END]
    verdicts = [run for run in window if run["conclusion"] in ("success", "failure")]
    first = [run for run in verdicts if run["run_attempt"] == 1]
    out = {"runs": len(window), "runs_per_day": round(len(window) / fetch.WINDOW_DAYS, 1),
           "by_kind": dict(collections.Counter(kind(run) for run in window)),
           "conclusions": dict(collections.Counter(run["conclusion"] or run["status"] for run in window))}
    # Wall time as GitHub reports it: start of the attempt to the last update. First attempts only,
    # because a rerun restarts only the failed jobs and its clock.
    out["wall_minutes"] = {name: spread(minutes(run["run_started_at"], run["updated_at"]) for run in first
                                        if name in ("all", kind(run))) for name in ("pull request", "main", "all")}
    queue, longest_wait, job_waits, job_minutes, shard_minutes = [], [], [], [], []
    verdict, days = collections.defaultdict(list), collections.defaultdict(lambda: collections.defaultdict(list))
    for run in verdicts:
        jobs = [job for job in fetch.jobs(run["id"]) if job["conclusion"] != "skipped" and job["started_at"] and job["completed_at"]]
        if not jobs:
            continue
        day = days[run["created_at"][:10]]
        spent = [max(0.0, minutes(job["started_at"], job["completed_at"])) for job in jobs]
        job_minutes.append(sum(spent))
        day["job_minutes"].append(sum(spent))
        shard_minutes.append(sum(time for job, time in zip(jobs, spent) if SHARD.match(job["name"])))
        if run["run_attempt"] == 1:
            waits = [max(0.0, minutes(job["created_at"], job["started_at"])) for job in jobs]
            queue.append(max(0.0, minutes(run["created_at"], min(job["started_at"] for job in jobs))))
            longest_wait.append(max(waits))
            job_waits.extend(waits)
            day["job_waits"].extend(waits)
            day["wall"].append(minutes(run["run_started_at"], run["updated_at"]))
            for name in ("all", kind(run)):
                verdict[name].append(minutes(run["created_at"], max(job["completed_at"] for job in jobs)))
    out["wall_minutes_created_to_last_job"] = {name: spread(values) for name, values in verdict.items()}
    out["queue_minutes_created_to_first_job"] = spread(queue, 2)
    out["longest_job_wait_minutes"] = spread(longest_wait, 2)
    out["job_wait_minutes_job_created_to_started"] = spread(job_waits, 2)
    out["job_minutes_per_run"] = spread(job_minutes)
    out["job_minutes_per_day"] = round(sum(job_minutes) / fetch.WINDOW_DAYS)
    out["test_shard_share_of_job_minutes"] = share(round(sum(shard_minutes)), round(sum(job_minutes)))
    out["by_day"] = {name: {"wall_minutes_first_attempts": spread(day["wall"]), "job_minutes_per_run": spread(day["job_minutes"]),
                            "job_wait_minutes": spread(day["job_waits"], 2)} for name, day in sorted(days.items())}
    reruns = [run for run in window if run["run_attempt"] > 1]
    out["runs_with_attempt_over_1"] = share(len(reruns), len(window))
    out["reruns_that_ended_green"] = share(sum(run["conclusion"] == "success" for run in reruns), len(reruns))
    out["rerun_green_share_of_all_runs"] = share(sum(run["conclusion"] == "success" for run in reruns), len(window))
    out["failed_share_of_all_runs"] = share(sum(run["conclusion"] == "failure" for run in window), len(window))
    out["failed_share_of_verdicts"] = share(sum(run["conclusion"] == "failure" for run in verdicts), len(verdicts))
    out["cancelled_share_of_all_runs"] = share(sum(run["conclusion"] == "cancelled" for run in window), len(window))
    return out


def pull_requests(runs, pulls):
    merged = [pull for pull in pulls if pull["merged_at"] and START <= when(pull["merged_at"]) < END]
    by_branch = collections.defaultdict(list)
    for run in runs:
        if run["event"] == "pull_request":
            by_branch[run["head_branch"]].append(run)
    counts = []
    for pull in merged:
        opened, closed = when(pull["created_at"]) - timedelta(minutes=2), when(pull["merged_at"]) + timedelta(minutes=2)
        counts.append(sum(opened <= when(run["created_at"]) <= closed for run in by_branch[pull["head"]["ref"]]))
    plain = [pull for pull in merged if not pull["title"].startswith("Release ")]
    window_pr_runs = sum(run["event"] == "pull_request" and START <= when(run["created_at"]) < END for run in runs)
    return {
        "merged": len(merged), "merged_per_day": round(len(merged) / fetch.WINDOW_DAYS, 1),
        "merged_per_day_by_date": dict(sorted(collections.Counter(pull["merged_at"][:10] for pull in merged).items())),
        "merged_release": len(merged) - len(plain),
        "pr_runs_per_merged_pr": spread(counts, 2),
        "merged_prs_with_no_ci_run_found": sum(count == 0 for count in counts),
        "pr_runs_in_window_over_merges_in_window": round(window_pr_runs / len(merged), 2) if merged else None,
        "open_to_merge_minutes": spread(minutes(pull["created_at"], pull["merged_at"]) for pull in merged),
        "open_to_merge_minutes_without_release": spread(minutes(pull["created_at"], pull["merged_at"]) for pull in plain),
    }


def last_ci_change():
    """The last commit before END that changed ci.yml: runs before it used another workflow."""
    row = subprocess.run(["git", "-C", REPO, "log", "--first-parent", "-1", f"--before={END.isoformat()}", "--format=%h %ct",
                          "origin/main", "--", ".github/workflows/ci.yml"], capture_output=True, text=True).stdout.split()
    return row[0], datetime.fromtimestamp(int(row[1]), timezone.utc)


def ci_changes():
    log = subprocess.run(["git", "-C", REPO, "log", "--first-parent", f"--since={START.isoformat()}", "--format=%h %cI",
                          "origin/main", "--", ".github/workflows/ci.yml"], capture_output=True, text=True).stdout
    return log.strip().split("\n")


def commits():
    log = subprocess.run(["git", "-C", REPO, "log", "--first-parent", "--format=%H\x02%ct\x02%s\x02%b\x01", "origin/main"],
                         capture_output=True, text=True, errors="replace").stdout
    rows = [row.strip("\n").split("\x02", 3) for row in log.split("\x01") if row.strip()]
    return [{"sha": sha, "at": datetime.fromtimestamp(int(seconds), timezone.utc), "subject": subject, "body": body}
            for sha, seconds, subject, body in rows]


def reverts(history):
    by_sha = {commit["sha"]: commit for commit in history}
    found = []
    for commit in history:
        if not commit["subject"].startswith("Revert"):
            continue
        named = re.search(r"This reverts commit ([0-9a-f]{7,40})", commit["body"])
        target = next((by_sha[sha] for sha in by_sha if named and sha.startswith(named[1])), None)
        quoted = re.match(r'Revert "(.*)"', commit["subject"])
        if not target and quoted:
            target = next((other for other in history if other["subject"] == quoted[1] and other["at"] < commit["at"]), None)
        found.append({"sha": commit["sha"][:8], "at": commit["at"].isoformat(), "subject": commit["subject"][:100],
                      "in_window": START <= commit["at"] < END, "reverted": target["sha"][:8] if target else None,
                      "minutes_on_main": round((commit["at"] - target["at"]).total_seconds() / 60) if target else None})
    return found


def history_numbers(history):
    plain = [commit for commit in history if not commit["subject"].startswith("Release ")]
    window = [commit for commit in plain if START <= commit["at"] < END]
    found = reverts(history)
    return {
        "commits_in_window": sum(START <= commit["at"] < END for commit in history),
        "non_release_commits_in_window": len(window),
        "fix_share_window": share(sum(is_fix(commit["subject"]) for commit in window), len(window)),
        "fix_share_all_history": share(sum(is_fix(commit["subject"]) for commit in plain), len(plain)),
        "wide_fix_share_window": share(sum(is_wide_fix(commit["subject"]) for commit in window), len(window)),
        "wide_fix_share_all_history": share(sum(is_wide_fix(commit["subject"]) for commit in plain), len(plain)),
        "fix_words": {"subject starts with": FIX_START, "or subject contains": FIX_WORD,
                      "wide (the scouts' cls.py class)": "first word in " + " ".join(sorted(WIDE_FIRST)) + "; or " + WIDE_WORD},
        "reverts_in_window": sum(revert["in_window"] for revert in found),
        "reverts_all_history": len(found),
        "reverts": found,
    }


def line(label, value):
    print(f"{label:<70} {value}")


def table(out):
    c, p, h = out["ci"], out["pull_requests"], out["history"]
    print(f"Baseline, {out['window']['start'][:10]} to {out['window']['end'][:10]} UTC (end not included), ci.yml at 50e7e05d")
    line("CI runs (per day)", f"{c['runs']} ({c['runs_per_day']}); {c['by_kind']}; {c['conclusions']}")
    for name in ("pull request", "main", "all"):
        w, v = c["wall_minutes"][name], c["wall_minutes_created_to_last_job"].get(name, {"n": 0})
        line(f"wall min, {name}, first attempts: median / p90 (n)", f"{w.get('median')} / {w.get('p90')} ({w['n']})")
        line("  same, created to last job done", f"{v.get('median')} / {v.get('p90')} ({v['n']})")
    q, w = c["queue_minutes_created_to_first_job"], c["longest_job_wait_minutes"]
    line("queue min, created to first job start: median / p90 (n)", f"{q['median']} / {q['p90']} ({q['n']})")
    line("longest wait of one job in a run, min: median / p90 (n)", f"{w['median']} / {w['p90']} ({w['n']})")
    w = c["job_wait_minutes_job_created_to_started"]
    line("wait of each job, its created to started, min: median / p90 (n jobs)", f"{w['median']} / {w['p90']} ({w['n']})")
    j = c["job_minutes_per_run"]
    line("job-minutes per run: mean / median / p90 (n)", f"{j['mean']} / {j['median']} / {j['p90']} ({j['n']})")
    line("job-minutes per day", c["job_minutes_per_day"])
    for key in ("test_shard_share_of_job_minutes", "runs_with_attempt_over_1", "reruns_that_ended_green",
                "rerun_green_share_of_all_runs", "failed_share_of_all_runs", "failed_share_of_verdicts", "cancelled_share_of_all_runs"):
        line(key.replace("_", " "), f"{c[key]['percent']}% ({c[key]['n']} of {c[key]['of']})")
    print("by day: runs with a verdict | wall median / p90 | job-minutes mean | job wait p90")
    for name, day in c["by_day"].items():
        a, b, d = day["wall_minutes_first_attempts"], day["job_minutes_per_run"], day["job_wait_minutes"]
        print(f"  {name}  {b['n']:>4} | {a['median']} / {a['p90']} | {b['mean']} | {d['p90']}")
    f = out["ci_after_last_workflow_change_in_window"]
    line(f"after ci.yml last changed in the window ({f['commit']}, {f['at'][:16]})",
         f"{f['runs']} runs; wall all {f['wall_minutes']['all'].get('median')} / {f['wall_minutes']['all'].get('p90')} "
         f"({f['wall_minutes']['all']['n']}); job-minutes mean {f['job_minutes_per_run'].get('mean')} ({f['job_minutes_per_run']['n']})")
    line("ci.yml changes since the window began (some after it ended)", len(out["ci_yml_changes_since_window_start"]))
    line("merged pull requests (per day), of which Release", f"{p['merged']} ({p['merged_per_day']}), {p['merged_release']}")
    line("merged per day, by date", p["merged_per_day_by_date"])
    r = p["pr_runs_per_merged_pr"]
    line("PR runs per merged PR: mean / median / p90 (n)", f"{r['mean']} / {r['median']} / {r['p90']} ({r['n']})")
    line("  PR runs in window / merges in window", p["pr_runs_in_window_over_merges_in_window"])
    for key in ("open_to_merge_minutes", "open_to_merge_minutes_without_release"):
        line(key.replace("_", " ") + ": median / p90 (n)", f"{p[key]['median']} / {p[key]['p90']} ({p[key]['n']})")
    line("reverts on main: window / all history", f"{h['reverts_in_window']} / {h['reverts_all_history']}")
    for revert in h["reverts"]:
        line(f"  {revert['sha']} {revert['at'][:10]}", f"reverted {revert['reverted']}, {revert['minutes_on_main']} min on main")
    for key in ("fix_share_window", "fix_share_all_history", "wide_fix_share_window", "wide_fix_share_all_history"):
        line(key.replace("_", " ") + " (non-release commits)", f"{h[key]['percent']}% ({h[key]['n']} of {h[key]['of']})")


def main():
    runs = fetch.all_ci_runs()
    commit, changed = last_ci_change()
    after = ci(runs, changed)
    out = {"window": {"start": START.isoformat(), "end": END.isoformat()}, "ci": ci(runs),
           "ci_after_last_workflow_change_in_window": {"commit": commit, "at": changed.isoformat(), **{
               key: after[key] for key in ("runs", "wall_minutes", "job_minutes_per_run", "job_wait_minutes_job_created_to_started")}},
           "ci_yml_changes_since_window_start": ci_changes(),
           "pull_requests": pull_requests(runs, fetch.pulls()), "history": history_numbers(commits())}
    with open(os.path.join(HERE, "baseline.json"), "w") as handle:
        json.dump(out, handle, indent=1)
    table(out)


if __name__ == "__main__":
    main()
