//! Where a Rust file keeps its tests: whole test files, and `#[cfg(test)]` items found by matching
//! braces outside comments, strings and character literals.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

/// Whether `path` is a Rust file that holds only tests or their helpers.
pub fn test_file(path: &str) -> bool {
    let Some(file) = path.strip_suffix(".rs") else {
        return false;
    };
    let name = file.rsplit('/').next().unwrap_or(file);
    path.split('/').any(|part| part == "tests")
        || name == "tests"
        || name.ends_with("_tests")
        || name.ends_with("_test")
}

/// For each character of `source`, whether it is code rather than a comment or a literal's text.
fn code(source: &[char]) -> Vec<bool> {
    let mut mask = vec![true; source.len()];
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = 0;
    while i < source.len() {
        let at = |k: usize| source.get(k).copied().unwrap_or('\0');
        let start = i;
        match at(i) {
            '/' if at(i + 1) == '/' => {
                while i < source.len() && at(i) != '\n' {
                    i += 1;
                }
            }
            '/' if at(i + 1) == '*' => {
                let mut depth = 0;
                while i < source.len() {
                    if at(i) == '/' && at(i + 1) == '*' {
                        depth += 1;
                        i += 2;
                    } else if at(i) == '*' && at(i + 1) == '/' {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            'r' | 'b' if i == 0 || !word(at(i - 1)) => {
                let mut k = i + 1;
                if at(i) == 'b' && at(k) == 'r' {
                    k += 1;
                }
                let raw = at(i) == 'r' || at(i + 1) == 'r';
                let hashes = (k..).take_while(|&j| at(j) == '#').count();
                if at(k + hashes) != '"' || !raw && at(i + 1) != '"' {
                    i += 1;
                    continue;
                }
                if !raw {
                    i += 1;
                    i = string_end(source, i);
                } else {
                    i = k + hashes + 1;
                    while i < source.len() {
                        if at(i) == '"' && (1..=hashes).all(|h| at(i + h) == '#') {
                            i += 1 + hashes;
                            break;
                        }
                        i += 1;
                    }
                }
            }
            '"' => i = string_end(source, i),
            '\'' if at(i + 1) == '\\' => {
                i += 2;
                while i < source.len() && at(i) != '\'' {
                    i += 1;
                }
                i += 1;
            }
            '\'' if at(i + 2) == '\'' => i += 3,
            _ => i += 1,
        }
        if i > start + 1 || source.get(start) == Some(&'"') {
            for slot in &mut mask[start..i.min(source.len())] {
                *slot = false;
            }
        }
    }
    mask
}

/// The index after the string that opens at `start`, a `"`.
fn string_end(source: &[char], start: usize) -> usize {
    let mut i = start + 1;
    while i < source.len() {
        match source[i] {
            '\\' => i += 2,
            '"' => return i + 1,
            _ => i += 1,
        }
    }
    i
}

/// The lines, counted from 1, of each `#[cfg(test)]` item: from the attribute to the `;` or the
/// closing brace that ends the item.
pub fn test_regions(source: &str) -> Vec<RangeInclusive<usize>> {
    let chars: Vec<char> = source.chars().collect();
    let mask = code(&chars);
    let line_at = |index: usize| 1 + chars[..index].iter().filter(|&&c| c == '\n').count();
    let attribute: Vec<char> = "#[cfg(test)]".chars().collect();
    let mut regions = Vec::new();
    let mut i = 0;
    while i + attribute.len() <= chars.len() {
        if !mask[i] || chars[i..i + attribute.len()] != attribute[..] {
            i += 1;
            continue;
        }
        let first = i;
        i += attribute.len();
        let mut depth = 0usize;
        while i < chars.len() {
            if mask[i] {
                match chars[i] {
                    ';' if depth == 0 => break,
                    '{' => depth += 1,
                    '}' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        let last = i.min(chars.len().saturating_sub(1));
        regions.push(line_at(first)..=line_at(last));
        i += 1;
    }
    regions
}

/// The names of the test functions whose `fn` line is one of `added`, lines counted from 1.
pub fn tests_named(source: &str, added: &BTreeSet<usize>) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut names = Vec::new();
    let mut marked = false;
    for (index, line) in lines.iter().enumerate() {
        let text = line.trim_start();
        if text.starts_with("#[test]") || text.starts_with("#[tokio::test") {
            marked = true;
        }
        let Some(at) = text.find("fn ").filter(|_| marked) else {
            if !(text.starts_with("#[") || text.starts_with("//") || text.is_empty()) {
                marked = false;
            }
            continue;
        };
        marked = false;
        let name: String = text[at + 3..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if added.contains(&(index + 1)) && !name.is_empty() {
            names.push(name);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_module_ends_at_its_closing_brace_whatever_its_literals_hold() {
        let source = r##"fn a() {}

#[cfg(test)]
mod tests {
    // a } in a comment
    const RAW: &str = r#"}"#;
    const TEXT: &str = "}\"";
    const BRACE: char = '}';
    fn tick<'a>(x: &'a str) -> &'a str { x }
    /* nested /* } */ } */
    #[test]
    fn t() {}
}

#[cfg(test)]
mod more;
fn b() {}
"##;

        assert_eq!(test_regions(source), vec![3..=13, 15..=16]);
    }

    #[test]
    fn only_test_functions_on_added_lines_are_named() {
        let source = "#[test]\nfn old() {}\n#[test]\n#[ignore]\nfn new() {}\nfn helper() {}\n";
        let added: BTreeSet<usize> = [2, 5, 6].into();

        assert_eq!(tests_named(source, &added), vec!["old", "new"]);
        assert_eq!(tests_named(source, &[5, 6].into()), vec!["new"]);
    }

    #[test]
    fn test_files_are_those_under_tests_or_named_for_tests() {
        for path in [
            "crates/a/tests/x.rs",
            "src/x/tests.rs",
            "src/parse_tests.rs",
        ] {
            assert!(test_file(path), "{path}");
        }
        for path in ["src/lib.rs", "src/testsuite.rs", "tests/fixture.txt"] {
            assert!(!test_file(path), "{path}");
        }
    }
}
