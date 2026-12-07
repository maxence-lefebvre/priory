//! A run's secrets reach its harness through a file that only the run's own wrapper reads, so no
//! value is on a command line, in tmux's environment or in an error.

use std::fmt;
use std::path::{Path, PathBuf};

/// A secret's value. It prints as `[secret]`, so a `Debug` of what holds it shows no value.
#[derive(Clone)]
pub struct Value(String);

impl Value {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// The value itself, for the one place that hands it to a process.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[secret]")
    }
}

/// The `sh -c` script that exports the pairs of the file `$0`, removes it, then execs the rest.
pub const WRAPPER: &str = r#". "$0" && rm -f "$0" && exec "$@""#;

/// The file that hands `session`'s secrets to its wrapper.
pub fn file(home: &Path, session: &str) -> PathBuf {
    home.join("secrets").join(session)
}

/// Writes `secrets`, each a variable name and its value, to `file` with mode 0600, as `export`
/// lines that `sh` reads back byte for byte.
pub fn write(file: &Path, secrets: &[(String, Value)]) -> Result<(), String> {
    let mut text = String::new();
    for (name, value) in secrets {
        if !variable(name) {
            return Err(format!("secret variable `{name}` is not a variable name"));
        }
        let quoted = value.expose().replace('\'', r"'\''");
        text.push_str(&format!("export {name}='{quoted}'\n"));
    }
    crate::runtime::write_private(file, text.as_bytes())
        .map_err(|error| format!("{}: {error}", file.display()))
}

fn variable(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|next| next.is_ascii_alphanumeric() || next == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn the_wrapper_exports_each_value_byte_for_byte_and_removes_its_file() {
        let dir = std::env::temp_dir().join(format!("priory-secrets-{}", std::process::id()));
        let file = file(&dir, "session");
        let tricky = "a'b\"c $HOME `x` \\ \nnext";
        write(
            &file,
            &[("FAKE_TOKEN".to_owned(), Value::new(tricky.to_owned()))],
        )
        .unwrap();
        let output = Command::new("sh")
            .args(["-c", WRAPPER])
            .arg(&file)
            .args(["printenv", "FAKE_TOKEN"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{tricky}\n")
        );
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_value_never_shows_in_debug() {
        assert_eq!(
            format!("{:?}", Value::new("fake-value".to_owned())),
            "[secret]"
        );
    }
}
