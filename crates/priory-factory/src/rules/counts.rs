use super::{inside, owner_name, problem, variable};
use crate::factory::{Count, Factory, Problem};

/// Whether `slug` can key a standalone runbook: lowercase letters, digits and hyphens, starting
/// with a letter, at most 64 bytes.
fn runbook_slug(slug: &str) -> bool {
    slug.len() <= 64
        && slug.starts_with(|char: char| char.is_ascii_lowercase())
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Each `counts/<slug>.toml` names a runbook slug, a repository, an executable file inside the
/// factory folder, a unit of at most 32 bytes, and `every`, `timeout` and `env` in their bounds.
pub(super) fn check_counts(factory: &Factory, problems: &mut Vec<Problem>) {
    for (slug, count) in &factory.counts {
        if !runbook_slug(slug) {
            problems.push(problem(
                count,
                None,
                format!(
                    "`{slug}` is no runbook slug: name the file with lowercase letters, digits and \
                     hyphens, starting with a letter"
                ),
            ));
        }
        let mut report = |field: &str, message: String| {
            let line = count.lines.field(field);
            problems.push(problem(count, line, message));
        };
        let value = &count.value;
        if !owner_name(&value.repo) {
            report("repo", "`repo` needs `owner/name`".into());
        }
        match value.argv.first() {
            None => report("argv", "`argv` needs a program".into()),
            Some(program) => {
                if let Some(refused) = inside(&factory.dir, program) {
                    report("argv", format!("`argv`: {refused}"));
                }
            }
        }
        for (field, unit) in [("unit", &value.unit), ("units", &value.units)] {
            if unit.trim().is_empty() || unit.len() > Count::LONGEST_UNIT {
                report(field, format!("`{field}` needs 1 to 32 bytes"));
            }
        }
        if !(Count::MIN_EVERY..=Count::MAX_EVERY).contains(&value.every()) {
            report("every", "`every` runs from 5m to 24h".into());
        }
        if value.timeout() > Count::MAX_TIMEOUT {
            report(
                "timeout",
                format!(
                    "`timeout` is {}s: a count runs at most 10m",
                    value.timeout().as_secs()
                ),
            );
        }
        for name in value.env.iter().filter(|name| !variable(name)) {
            report("env", format!("`env`: `{name}` is not a variable name"));
        }
    }
}
