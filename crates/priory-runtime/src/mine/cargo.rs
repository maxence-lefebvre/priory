//! What a `cargo test` run printed: whether it compiled, and how each test it ran ended.

/// Why a run fails when cargo stops before it builds or runs any test, such as when it cannot
/// fetch a dependency. The miner tries such a commit again on its next run.
pub const EARLY: &str = "cargo failed before any test ran";

/// One `cargo test` run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub compiled: bool,
    /// True when cargo stopped on an error before it built or ran any test.
    pub early: bool,
    /// Each test it ran, by its path, with true when it passed.
    pub tests: Vec<(String, bool)>,
}

/// Reads `cargo test` output, its stdout and stderr together.
pub fn read(output: &str) -> Run {
    let compiled = !output
        .lines()
        .any(|line| line.starts_with("error[E") || line.starts_with("error: could not compile"));
    let tests: Vec<(String, bool)> = output
        .lines()
        .filter_map(|line| line.strip_prefix("test "))
        .filter_map(|rest| {
            let (path, status) = rest.rsplit_once(" ... ")?;
            let path = path.strip_suffix(" - should panic").unwrap_or(path);
            match status.trim() {
                "ok" => Some((path.to_owned(), true)),
                "FAILED" => Some((path.to_owned(), false)),
                _ => None,
            }
        })
        .collect();
    let early =
        compiled && tests.is_empty() && output.lines().any(|line| line.starts_with("error:"));
    Run {
        compiled,
        early,
        tests,
    }
}

impl Run {
    fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = bool> + 'a {
        self.tests
            .iter()
            .filter(move |(path, _)| path.rsplit("::").next() == Some(name))
            .map(|(_, passed)| *passed)
    }

    /// Why this run at the commit does not pass `names`, or None when every one ran and passed.
    pub fn refuses(&self, names: &[String]) -> Option<&'static str> {
        if !self.compiled {
            return Some("broken at the commit");
        }
        if self.early {
            return Some(EARLY);
        }
        if self.tests.is_empty() {
            return Some("0 tests ran");
        }
        if self.tests.iter().any(|(_, passed)| !passed) {
            return Some("fails at the commit");
        }
        if names.iter().any(|name| self.named(name).next().is_none()) {
            return Some("a named test did not run");
        }
        None
    }

    /// True when one of `names` failed.
    pub fn fails(&self, names: &[String]) -> bool {
        names
            .iter()
            .any(|name| self.named(name).any(|passed| !passed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_reads_its_tests_and_whether_it_compiled() {
        let names = vec!["two".to_owned()];
        let passed = read("running 2 tests\ntest a::one ... ok\ntest a::two ... ok\n");
        let failed = read("test a::two ... FAILED\ntest a::three ... ignored\n");
        let empty = read("running 0 tests\ntest result: ok. 0 passed\n");
        let broken = read("error[E0425]: cannot find function `two`\n");

        assert_eq!(passed.refuses(&names), None);
        assert!(failed.fails(&names));
        assert_eq!(failed.tests.len(), 1);
        assert_eq!(empty.refuses(&names), Some("0 tests ran"));
        assert_eq!(
            read("test a::one ... ok\n").refuses(&names),
            Some("a named test did not run")
        );
        assert!(!broken.compiled);
        assert_eq!(broken.refuses(&names), Some("broken at the commit"));
    }

    #[test]
    fn a_should_panic_test_reads_under_its_own_name() {
        let run = read("running 1 test\ntest a::dies - should panic ... ok\n");

        assert_eq!(run.refuses(&["dies".to_owned()]), None);
    }

    #[test]
    fn a_cargo_error_before_any_test_is_its_own_reason() {
        let run = read("error: failed to get `x` as a dependency of package `tiny v0.1.0`\n");

        assert_eq!(run.refuses(&["two".to_owned()]), Some(EARLY));
    }
}
