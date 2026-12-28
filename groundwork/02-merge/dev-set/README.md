# Dev set for job 02-merge

Built 2026-12-28 by scripts, from data before 2026-12-14 only. The builders of the selector and the reviewer may use it.
The same method on later dates makes the held-out sets, which you must not read (`big-bets/sealed/`).

| File | What it is |
|---|---|
| `selection.jsonl` | One failed CI run per line (run created before 2026-12-14) with the names of its failing tests. |
| `failures-without-test-names.jsonl` | Failed runs with no failing test name: compile errors, lint and other jobs. |
| `rerun-went-green.jsonl` | Runs that went green on a rerun of the same commit: random failures, with the tests that failed first. |
| `reviewer-pairs.jsonl` | One (introducer, fix) pair per line, introducer committed before 2026-12-14. |

## selection.jsonl

- Source: CI runs with final conclusion `failure`. Failing tests are parsed from the failed jobs' logs:
  nextest `FAIL|TIMEOUT|ABORT|SIG*|LEAK-FAIL` lines and cargo test `... FAILED` lines. Binaries use nextest's names (`priory::runtime`).
- `sha` is the run's head. For a commit on main, `parent` is its first parent and `changed_files` is `git diff --name-only`.
  For a pull request head, `parent` is the merge base with main and `changed_files` comes from GitHub's `compare/main...<sha>`.
  Pull request heads are not in the local clone.
- `main_at_run` is main's last commit when the run started. A pull request run tests the head merged into it.
- `failed_at_random_elsewhere` counts earlier runs (before 2026-12-14) where the same test failed and a rerun of the same commit went green.
  `suspect_random` is true when every failing test of the entry has such a count. Filter on it.
- Limits: a failed run that nobody reran may still be random. A pull request run can fail from a fault on main.
  Several entries can be one fault pushed again. In the first week the binary names come from cargo test, renamed.

## reviewer-pairs.jsonl

- A fix-like commit: the subject starts with Fix, Stop or Repair, or the body has 2 or more fault words. `fix_match` says which.
- `git blame` at the fix's parent on the lines it removed or changed, and on the 2 lines around each pure insertion, in code files only.
  The introducer is the non-release commit that owns the most of those lines.
- `confidence` = introducer's lines / all blamed lines. `blamed_lines` is the total. `other_candidates` lists the next 4 commits.
- `seen_in_trial` marks pairs whose fix or introducer was one of the 10 cases of an earlier reviewer trial.
- Limits: blame names who last wrote a line, not who caused the fault. The filter is loose. Confirm a pair before you trust it.
  Start from `confidence >= 0.5`, `blamed_lines >= 5`, `within_7_days`.
