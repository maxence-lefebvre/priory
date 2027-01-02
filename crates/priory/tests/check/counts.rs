use super::*;
use std::os::unix::fs::PermissionsExt;

const COUNT: &str = "repo = \"acme/api\"\nargv = [\"scripts/count\"]\nunit = \"operation\"\nunits = \"operations\"\nevery = \"15m\"\ntimeout = \"120s\"\nenv = [\"GH_TOKEN\"]\n";

/// The valid factory with `counts/framework-move.toml`, or the count file `file` as `text`, and
/// its executable script.
fn counted(name: &str, file: &str, text: &str) -> PathBuf {
    let mut files = valid();
    files.push((file, text));
    files.push(("scripts/count", "#!/bin/sh\necho '{}'\n"));
    let dir = factory(name, &files);
    fs::set_permissions(dir.join("scripts/count"), fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

#[test]
fn a_count_file_with_a_script_in_the_factory_passes() {
    let outcome = check(&counted("count", "counts/framework-move.toml", COUNT));

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn each_count_rule_fails_with_its_file_and_line() {
    let count = |from: &str, to: &str| COUNT.replace(from, to);
    let cases = [
        (
            "count-repo",
            "counts/framework-move.toml",
            count("acme/api", "acme"),
            "counts/framework-move.toml:1: `repo` needs `owner/name`\n",
        ),
        (
            "count-outside",
            "counts/framework-move.toml",
            count("scripts/count", "../count"),
            "counts/framework-move.toml:2: `argv`: ../count leaves the factory folder\n",
        ),
        (
            "count-missing",
            "counts/framework-move.toml",
            count("scripts/count", "scripts/none"),
            "counts/framework-move.toml:2: `argv`: scripts/none is not a file in the factory folder\n",
        ),
        (
            "count-unit",
            "counts/framework-move.toml",
            count("\"operation\"", &format!("\"{}\"", "o".repeat(33))),
            "counts/framework-move.toml:3: `unit` needs 1 to 32 bytes\n",
        ),
        (
            "count-every",
            "counts/framework-move.toml",
            count("15m", "2m"),
            "counts/framework-move.toml:5: `every` runs from 5m to 24h\n",
        ),
        (
            "count-timeout",
            "counts/framework-move.toml",
            count("120s", "11m"),
            "counts/framework-move.toml:6: `timeout` is 660s: a count runs at most 10m\n",
        ),
        (
            "count-env",
            "counts/framework-move.toml",
            count("GH_TOKEN", "GH-TOKEN"),
            "counts/framework-move.toml:7: `env`: `GH-TOKEN` is not a variable name\n",
        ),
        (
            "count-slug",
            "counts/Framework.toml",
            COUNT.to_owned(),
            "counts/Framework.toml: `Framework` is no runbook slug: name the file with lowercase letters, digits and hyphens, starting with a letter\n",
        ),
    ];
    for (name, file, text, expected) in cases {
        let outcome = check(&counted(name, file, &text));

        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, expected),
            "{name}"
        );
    }
}

#[test]
fn a_symlink_out_of_the_factory_is_refused_as_a_count_script() {
    let dir = counted(
        "count-symlink",
        "counts/framework-move.toml",
        &COUNT.replace("scripts/count", "scripts/link"),
    );
    std::os::unix::fs::symlink("/bin/true", dir.join("scripts/link")).unwrap();

    let outcome = check(&dir);

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            1,
            "counts/framework-move.toml:2: `argv`: scripts/link leaves the factory folder\n"
        )
    );
}
