# Groundwork for the big-bets jobs

Scripts and measurements from one cloud session on 2026-12-28, kept here so that the tasks which do the jobs can
fetch them. This branch is a hand-over, not a change to merge.

- `02-merge/baseline/`: the CI numbers of 2026-12-21 to 12-27 from the GitHub REST API. `baseline.txt` is the
  table, `commands.txt` the commands, `fetch.py` refills the cache that `baseline.py` reads.
- `02-merge/dev-set/`: real test failures and pairs of a faulty commit and its fix from before 2026-12-14, for
  building a test selector and a reviewer. The later ones are held out and are not in this repository.
