//! What a `cargo test` run printed: whether it compiled, and how each test it ran ended.

/// Why a run fails when cargo stops before it builds or runs any test, such as when it cannot
/// fetch a dependency. The miner tries such a commit again on its next run.
pub const EARLY: &str = "cargo failed before any test ran";

/// Why a run fails when the machine failed it, such as a compiler killed by a signal or a full
/// disk. The miner tries such a commit again on its next run.
pub const FAULT: &str = "a fault of the machine";

/// One `cargo test` run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub compiled: bool,
    /// True when cargo stopped on an error before it built or ran any test.
    pub early: bool,
    /// True when the machine failed the run: a signal killed a compiler, or the disk is full.
    pub fault: bool,
    /// Each test it ran, by its path, with true when it passed.
    pub tests: Vec<(String, bool)>,
}

/// Reads `cargo test` output, its stdout and stderr together.
pub fn read(output: &str) -> Run {
    // Only a compiler error says that the code does not build: a linker or a compiler that the
    // machine killed says "could not compile" too. A warning's span is no error.
    let lines: Vec<&str> = output.lines().collect();
    let diagnostic = lines.iter().enumerate().any(|(at, line)| {
        line.starts_with("error[E")
            || line.starts_with("error:")
                && lines.get(at + 1).is_some_and(|next| {
                    next.trim_start().starts_with("--> ") && next.contains(".rs:")
                })
    });
    let could_not = output
        .lines()
        .any(|line| line.starts_with("error: could not compile"));
    let compiled = !diagnostic && !could_not;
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
    // A test binary that started and then died, such as on an abort, is no early error.
    let early = compiled
        && tests.is_empty()
        && !output.lines().any(|line| line.starts_with("running "))
        && output.lines().any(|line| line.starts_with("error:"));
    let fault = could_not && !diagnostic
        || output.lines().any(|line| {
            line.contains("process didn't exit successfully") && line.contains("(signal: ")
                || line.contains("terminated with signal")
                || line.contains("No space left on device")
                || line.contains("Cannot allocate memory")
        });
    Run {
        compiled,
        early,
        fault,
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
        if self.fault {
            return Some(FAULT);
        }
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

    #[test]
    fn a_compiler_the_machine_killed_is_a_fault_and_not_a_verdict() {
        let killed = read(
            "   Compiling tiny v0.1.0\nerror: could not compile `tiny` (lib)\n\nCaused by:\n  process didn't exit successfully: `rustc --crate-name tiny` (signal: 9, SIGKILL: kill)\n",
        );
        let full = read(
            "error: failed to write `/t/x.rlib`\n\nCaused by:\n  No space left on device (os error 28)\nerror: could not compile `tiny` (lib)\n",
        );

        assert_eq!(killed.refuses(&["a".to_owned()]), Some(FAULT));
        assert_eq!(full.refuses(&["a".to_owned()]), Some(FAULT));
    }

    #[test]
    fn a_linker_the_machine_killed_is_a_fault_and_not_a_compile_case() {
        let killed = read(
            "   Compiling tiny v0.1.0\nerror: linking with `cc` failed: exit status: 1\n  |\n  = note: collect2: fatal error: ld terminated with signal 9 [Killed]\n\nerror: could not compile `tiny` (test \"two\") due to 1 previous error\n",
        );
        let unexplained = read("error: could not compile `tiny` (lib)\n");
        let code = read(
            "error[E0425]: cannot find function `two` in crate `tiny`\n --> tests/two.rs:3:22\n\nerror: could not compile `tiny` (test \"two\") due to 1 previous error\n",
        );

        assert!(
            killed.fault && unexplained.fault,
            "{killed:?} {unexplained:?}"
        );
        assert!(!code.fault && !code.compiled, "{code:?}");
    }

    #[test]
    fn a_warning_is_no_compile_error() {
        let warned = "warning: unused variable: `x`\n --> src/lib.rs:2:9\n  |\n2 |     let x = 1;\n  |         ^\n\nwarning: `tiny` (lib) generated 1 warning\n";
        let passed = read(&format!("{warned}running 1 test\ntest a ... ok\n"));
        let killed = read(&format!(
            "{warned}error: linking with `cc` failed: exit status: 1\n  = note: collect2: fatal error: ld terminated with signal 9 [Killed]\n\nerror: could not compile `tiny` (test \"a\") due to 1 previous error\n"
        ));
        let syntax = read(
            "error: expected one of `!` or `::`, found `x`\n --> tests/a.rs:1:5\n  |\n\nerror: could not compile `tiny` (test \"a\") due to 1 previous error\n",
        );

        assert!(passed.compiled && !passed.fault, "{passed:?}");
        assert_eq!(passed.refuses(&["a".to_owned()]), None);
        assert!(killed.fault, "{killed:?}");
        assert!(!syntax.compiled && !syntax.fault, "{syntax:?}");
    }

    #[test]
    fn a_test_binary_that_aborts_is_no_early_cargo_error() {
        let aborted = read(
            "running 1 test\nerror: test failed, to rerun pass `--lib`\n\nCaused by:\n  process didn't exit successfully: `/t/deps/tiny-1` (signal: 6, SIGABRT: process abort signal)\n",
        );

        assert!(!aborted.early);
        assert_eq!(aborted.refuses(&["a".to_owned()]), Some(FAULT));
    }
}
