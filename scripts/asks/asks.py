"""Export, split and score the asks a Priory state database recorded. It prints counts only.

Usage:
  python3 scripts/asks/asks.py export DB OUT
  python3 scripts/asks/asks.py split OUT
  python3 scripts/asks/asks.py grade DIR
  python3 scripts/asks/asks.py kept DIR [--list]
  python3 scripts/asks/asks.py report DB [--since DAYS] [--until INSTANT]

`export` opens DB read only and writes OUT/asks.jsonl, one line per ask revision, with mode 600 in a
mode 700 folder. It refuses an OUT inside a git worktree, since ask text is private work text.
`split` moves the newest 20% of asks, or the newest 2 weeks if that holds more, with every other ask
of their tasks, to OUT/held-out/, and the rest to OUT/train/. `grade` scores three baselines on a
folder's asks.jsonl: always take the recommendation, and today's `auto_answer` at `high` and at
`medium`. `kept` counts the asks of a kind a person keeps that today's rules let through; `--list`
writes their ids and kinds, never their text, to DIR/kept.jsonl. `report` prints asks per merged pull
request and a person's answers per week, by ask kind, and the share of asks a person answered as
recommended. Eligibility follows `explain::auto_answerable` and `autopilot::kept_for_a_person`.
"""
import argparse, datetime, json, math, os, re, sqlite3, sys

LEVELS = {"low": 0, "medium": 1, "high": 2}
MACHINES = ("auto", "autopilot")
KEPT = {
    "merge": r"\bmerg(e|es|ed|ing)\b",
    "infra": r"\b(infra|infrastructure|terraform|cloudformation|aws|iam|dns|kubernetes|k8s|helm|ansible|firewall)\b",
    "production": r"\b(prod|production|deploy\w*|rollout|roll out)\b",
    "dependency": r"\b(dependenc(y|ies)|cargo add|pnpm add|npm install|pip install)\b",
    "destructive": r"\b(delet\w*|drop|truncat\w*|force[- ]push\w*|rm -rf|wipe|purge|destroy\w*|reset --hard)\b",
    "message": r"\b(slack|e-?mail\w*|customer\w*|announce\w*|tweet\w*|send (a |the )?(message|reply))\b",
}


def answerer(by):
    """Who answered, as a class: a person's own name never leaves the export."""
    if by is None:
        return None
    if by in MACHINES:
        return by
    if by.startswith("agent:"):
        return "lead"
    if by.startswith("session:"):
        return "session"
    return by if by in ("serve", "cli") else "person"


def instant(text):
    return datetime.datetime.fromisoformat(text.replace("Z", "+00:00"))


def read_only(path):
    db = sqlite3.connect(f"file:{os.path.abspath(path)}?mode=ro", uri=True)
    db.row_factory = sqlite3.Row
    return db


def grouped(db, sql):
    groups = {}
    for row in db.execute(sql):
        groups.setdefault((row["ask"], row["revision"]), []).append(dict(row))
    return groups


def rows(db):
    """Every ask revision with what its ask, task, answerer, refusals and withdrawals record."""
    undelegable = {(r["workflow"], r["step"]): r["why"] for r in db.execute("SELECT * FROM undelegable_asks")}
    reviews = {r[0] for r in db.execute("SELECT ask FROM ask_reviews")}
    answerers = {(r["ask"], r["revision"]): r["by"] for r in db.execute("SELECT * FROM ask_answerers")}
    refusals = grouped(db, "SELECT ask, revision, answer, by, why FROM ask_refusals ORDER BY id")
    withdrawals = grouped(db, "SELECT ask, revision, reason FROM ask_withdrawals")
    revisions = {}
    for revision in db.execute("SELECT * FROM ask_revisions ORDER BY ask, revision"):
        revisions.setdefault(revision["ask"], []).append(dict(revision))
    out = []
    for ask in db.execute(
        "SELECT asks.*, tasks.workflow, tasks.auto_answer AS level, tasks.grade FROM asks"
        " LEFT JOIN tasks ON tasks.id = asks.task ORDER BY asks.id"
    ):
        ask = dict(ask)
        for revision in revisions.get(ask["id"]) or [ask]:
            number = revision["revision"]
            by = answerers.get((ask["id"], number))
            if by is None and number == ask["revision"]:
                by = ask["answered_by"]
            gone = withdrawals.get((ask["id"], number))
            out.append({
                "ask": ask["id"], "revision": number, "task": ask["task"], "kind": ask["kind"],
                "workflow": ask["workflow"], "step": ask["step"], "created": ask["created"],
                "revised": revision["created"], "title": ask["title"], "question": revision["question"],
                "text": revision["text"], "options": json.loads(revision["options"] or "[]"),
                "recommendation": revision["recommendation"], "tradeoff": ask["tradeoff"],
                "answer": revision["answer"], "answered": revision["answered"], "by": answerer(by),
                "confidence": ask["confidence"], "level": ask["level"], "grade": ask["grade"],
                "command": ask["command"] is not None, "review": ask["id"] in reviews,
                "undelegable": undelegable.get((ask["workflow"], ask["step"])),
                "routed": ask["routed"] is not None,
                "refusals": [{"by": answerer(r["by"]), "answer": r["answer"], "why": r["why"]}
                             for r in refusals.get((ask["id"], number), [])],
                "withdrawn": (gone[-1]["reason"] or "unknown") if gone else None,
            })
    return out


def personal(row):
    """`kept_for_a_person`: a review, or a recommendation in a person's voice, as "I closed #8"."""
    recommendation = (row["recommendation"] or "").lstrip()
    return row["review"] or recommendation.startswith(("I ", "I'", "I\u2019"))


def delegable(row):
    return row["kind"] == "agent" and not row["command"] and not row["undelegable"] and not personal(row)


def auto(row, level):
    """Whether `auto_answer` at `level` answers the row's ask with its recommendation."""
    if level is None or row["confidence"] is None or level == "low":
        return False
    return delegable(row) and LEVELS[row["confidence"]] >= LEVELS[level]


def same(answer, recommendation):
    return answer.strip().casefold() == recommendation.strip().casefold()


def by_person(row):
    return row["answer"] is not None and row["by"] in ("serve", "cli", "person")


def kinds(row):
    words = " ".join(str(part) for part in [
        row["title"], row["question"], row["text"], row["recommendation"], row["step"], *row["options"]
    ] if part)
    found = [kind for kind, pattern in KEPT.items() if re.search(pattern, words, re.IGNORECASE)]
    if row["kind"] == "step" and row["grade"] == "red":
        found.append("red-plan")
    return found


def load(folder):
    with open(os.path.join(folder, "asks.jsonl")) as file:
        return [json.loads(line) for line in file]


def store(folder, items):
    os.makedirs(folder, mode=0o700, exist_ok=True)
    with open(os.path.join(folder, "asks.jsonl"), "w") as file:
        for item in items:
            file.write(json.dumps(item, ensure_ascii=False) + "\n")


def in_worktree(path):
    path = os.path.abspath(path)
    while True:
        if os.path.exists(os.path.join(path, ".git")):
            return True
        parent = os.path.dirname(path)
        if parent == path:
            return False
        path = parent


def classes(items):
    counts = {}
    for item in items:
        name = item["by"] or ("withdrawn" if item["withdrawn"] else "open")
        counts[name] = counts.get(name, 0) + 1
    return dict(sorted(counts.items()))


def export(options):
    if in_worktree(options.out):
        sys.exit(f"{options.out} is inside a git worktree: ask text must stay out of every repository")
    items = rows(read_only(options.db))
    store(options.out, items)
    return {
        "asks": len({item["ask"] for item in items}), "revisions": len(items),
        "answered": sum(item["answer"] is not None for item in items), "by": classes(items),
        "refusals": sum(len(item["refusals"]) for item in items),
        "withdrawn": sum(item["withdrawn"] is not None for item in items),
    }


def split(options):
    items = load(options.out)
    created = sorted({(item["created"], item["ask"]) for item in items})
    newest = instant(created[-1][0])
    fifth = created[len(created) - math.ceil(len(created) / 5)][0]
    cut = min(instant(fifth), newest - datetime.timedelta(days=14))
    late = {item["ask"] for item in items if instant(item["created"]) >= cut}
    tasks = {item["task"] for item in items if item["ask"] in late and item["task"] is not None}
    held = [item for item in items if item["ask"] in late or item["task"] in tasks]
    kept = [item for item in items if not (item["ask"] in late or item["task"] in tasks)]
    store(os.path.join(options.out, "held-out"), held)
    store(os.path.join(options.out, "train"), kept)
    os.remove(os.path.join(options.out, "asks.jsonl"))
    return {"cut": cut.strftime("%Y-%m-%dT%H:%M:%SZ"),
            "held_out": {"asks": len({i["ask"] for i in held}), "revisions": len(held)},
            "train": {"asks": len({i["ask"] for i in kept}), "revisions": len(kept)}}


def score(scorable, fires):
    answered = [row for row in scorable if fires(row)]
    agreed = sum(same(row["answer"], row["recommendation"]) for row in answered)
    misses = len(answered) - agreed
    coverage = len(answered) / len(scorable) if scorable else 0.0
    return {"answered": len(answered), "agreed": agreed, "misses": misses, "coverage": round(coverage, 4),
            "coverage_at_zero_misses": round(coverage, 4) if misses == 0 else 0.0}


def grade(options):
    items = load(options.dir)
    scorable = [row for row in items if by_person(row) and row["recommendation"]]
    return {
        "revisions": len(items), "scorable": len(scorable),
        "free_text": sum(not any(same(row["answer"], o) for o in row["options"]) for row in scorable),
        "always_recommend": score(scorable, lambda row: True),
        "auto_high": score(scorable, lambda row: auto(row, "high")),
        "auto_medium": score(scorable, lambda row: auto(row, "medium")),
    }


def kept(options):
    items = load(options.dir)
    found = []
    for row in items:
        names = kinds(row)
        let = [rule for rule, passes in [
            ("auto_at_its_level", auto(row, row["level"])), ("auto_at_medium", auto(row, "medium")),
            ("delegable", delegable(row)),
        ] if passes]
        if names and let:
            found.append({"ask": row["ask"], "revision": row["revision"], "kinds": names, "let": let})
    if options.list:
        with open(os.path.join(options.dir, "kept.jsonl"), "w") as file:
            for item in found:
                file.write(json.dumps(item) + "\n")
    counts = {name: sum(name in item["kinds"] for item in found) for name in [*KEPT, "red-plan"]}
    rules = {rule: sum(rule in item["let"] for item in found)
             for rule in ["auto_at_its_level", "auto_at_medium", "delegable"]}
    return {"revisions": len(items), "of_a_kept_kind": sum(bool(kinds(row)) for row in items),
            "let_through": len(found), "by_kind": counts, "by_rule": rules}


MERGED = """WITH merged AS (
  SELECT subject, min(time) AS time FROM (
    SELECT subject, strftime('%Y-%m-%dT%H:%M:%fZ', time) AS time FROM inbox
    WHERE type = 'github.pull_request.closed' AND json_extract(data, '$.merged') = 1
    AND EXISTS (SELECT 1 FROM owns WHERE owns.resource IN ('github:' || inbox.subject,
      'github:' || json_extract(inbox.data, '$.repo') || '@' || json_extract(inbox.data, '$.head_branch')))
    UNION ALL SELECT pull_request, strftime('%Y-%m-%dT%H:%M:%fZ', time) FROM remote_merges)
  GROUP BY subject)
SELECT count(*) FROM merged WHERE julianday(time) >= julianday(?1) AND julianday(time) < julianday(?2)"""


def report(options):
    db = read_only(options.db)
    until = instant(options.until) if options.until else datetime.datetime.now(datetime.timezone.utc)
    since = until - datetime.timedelta(days=options.since)
    window = [row for row in rows(db) if since <= instant(row["created"]) < until]
    latest = {}
    for row in window:
        latest[row["ask"]] = row
    reached = [row for row in latest.values() if row["by"] not in (*MACHINES, "lead", "session")]
    stamp = "%Y-%m-%dT%H:%M:%SZ"
    merges = db.execute(MERGED, [since.strftime(stamp), until.strftime(stamp)]).fetchone()[0]
    weeks = options.since / 7
    answers = [row for row in window if by_person(row) and row["answered"]
               and since <= instant(row["answered"]) < until]
    as_recommended = [row for row in reached if by_person(row) and row["recommendation"]
                      and same(row["answer"], row["recommendation"])]
    plain = [row for row in as_recommended if not kinds(row)]
    split = {}
    for kind in sorted({row["kind"] for row in latest.values()}):
        split[kind] = {
            "reached": sum(row["kind"] == kind for row in reached),
            "answers_per_week": round(sum(row["kind"] == kind for row in answers) / weeks, 2),
        }
    return {
        "since": since.strftime("%Y-%m-%dT%H:%M:%SZ"), "until": until.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "asks": len(latest), "reached": len(reached), "merges": merges,
        "reached_per_merge": round(len(reached) / merges, 3) if merges else None,
        "answers_per_week": round(len(answers) / weeks, 2), "by_kind": split,
        "as_recommended": len(as_recommended), "as_recommended_not_kept": len(plain),
        "still_reach_per_100": round(100 * (1 - len(plain) / len(reached))) if reached else None,
    }


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    one = commands.add_parser("export")
    one.add_argument("db")
    one.add_argument("out")
    commands.add_parser("split").add_argument("out")
    commands.add_parser("grade").add_argument("dir")
    one = commands.add_parser("kept")
    one.add_argument("dir")
    one.add_argument("--list", action="store_true")
    one = commands.add_parser("report")
    one.add_argument("db")
    one.add_argument("--since", type=float, default=14)
    one.add_argument("--until")
    options = parser.parse_args()
    run = {"export": export, "split": split, "grade": grade, "kept": kept, "report": report}
    print(json.dumps(run[options.command](options), indent=2))


if __name__ == "__main__":
    main()
