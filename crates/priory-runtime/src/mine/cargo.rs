//! What a `cargo test` run printed: whether it compiled, and how each test it ran ended.

/// One `cargo test` run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub compiled: bool,
    /// Each test it ran, by its path, with true when it passed.
    pub tests: Vec<(String, bool)>,
}

/// Reads `cargo test` output, its stdout and stderr together.
pub fn read(output: &str) -> Run {
    let compiled = !output
        .lines()
        .any(|line| line.starts_with("error[E") || line.starts_with("error: could not compile"));
    let tests = output
        .lines()
        .filter_map(|line| line.strip_prefix("test "))
        .filter_map(|rest| {
            let (path, status) = rest.rsplit_once(" ... ")?;
            match status.trim() {
                "ok" => Some((path.to_owned(), true)),
                "FAILED" => Some((path.to_owned(), false)),
                _ => None,
            }
        })
        .collect();
    Run { compiled, tests }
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
}
