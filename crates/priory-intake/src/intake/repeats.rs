//! The poll errors the intake logs: each one on one line, at journald's error priority, the first
//! time it fails and then at most once an hour with a count (docs/intake/github-polling.md#failures).

use std::collections::HashMap;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(3600);

/// When each error of the last poll was last logged, and how often it failed since.
#[derive(Default)]
pub(super) struct Repeats {
    seen: HashMap<String, (Instant, u64)>,
}

impl Repeats {
    /// The lines to log for one poll's `errors` at `now`. An error the poll did not repeat is
    /// forgotten, so it logs again the next time it fails.
    pub(super) fn poll(&mut self, errors: &[String], now: Instant) -> Vec<String> {
        let mut seen = HashMap::new();
        let mut lines = Vec::new();
        for error in errors {
            let error = error.split_whitespace().collect::<Vec<_>>().join(" ");
            if seen.contains_key(&error) {
                continue;
            }
            let (logged, count) = match self.seen.remove(&error) {
                None => {
                    lines.push(error.clone());
                    (now, 0)
                }
                Some((logged, count)) if now.duration_since(logged) >= EVERY => {
                    let times = count + 1;
                    lines.push(format!(
                        "{error} (failed {times} times since the last line)"
                    ));
                    (now, 0)
                }
                Some((logged, count)) => (logged, count + 1),
            };
            seen.insert(error, (logged, count));
        }
        self.seen = seen;
        lines
    }
}

/// Prints `line` to stderr, prefixed with `<3>` under journald, which then records it as an error.
pub(super) fn log(line: &str) {
    eprintln!(
        "{}",
        prefixed(line, std::env::var_os("JOURNAL_STREAM").is_some())
    );
}

fn prefixed(line: &str, journal: bool) -> String {
    match journal {
        true => format!("<3>{line}"),
        false => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Repeats, prefixed};
    use std::time::{Duration, Instant};

    #[test]
    fn two_hours_of_one_failure_log_three_lines_and_a_cleared_one_logs_again() {
        let start = Instant::now();
        let mut repeats = Repeats::default();
        let error = "gh api repos/a/b failed: please run:\n  gh auth login".to_owned();
        let lines: Vec<String> = (0..=120)
            .flat_map(|minute| {
                let at = start + Duration::from_secs(60 * minute);
                repeats.poll(std::slice::from_ref(&error), at)
            })
            .collect();
        assert_eq!(
            lines,
            [
                "gh api repos/a/b failed: please run: gh auth login",
                "gh api repos/a/b failed: please run: gh auth login (failed 60 times since the last line)",
                "gh api repos/a/b failed: please run: gh auth login (failed 60 times since the last line)",
            ]
        );
        let later = start + Duration::from_secs(60 * 121);
        assert!(repeats.poll(&[], later).is_empty());
        assert_eq!(repeats.poll(&[error], later).len(), 1);
    }

    #[test]
    fn a_line_under_journald_reads_as_an_error() {
        assert_eq!(prefixed("x failed", true), "<3>x failed");
        assert_eq!(prefixed("x failed", false), "x failed");
    }
}
