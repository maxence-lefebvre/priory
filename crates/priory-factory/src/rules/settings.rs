//! The checks of `[sandboxes]`, `[kit]`, `[memories]` and the commands they name.

use std::path::Path;

/// What is wrong with `[sandboxes.<name>]`: a path that is not absolute or under `~/`, or is the
/// home itself, a variable that is no name, which the run's shell could not keep, or that holds
/// one of the factory's secrets, and a `network` entry that is no host name.
pub(super) fn sandbox_problems(
    name: &str,
    sandbox: &crate::factory::Sandbox,
    secrets: &[String],
) -> Vec<String> {
    let mut problems = Vec::new();
    for (field, paths) in [("read", &sandbox.read), ("write", &sandbox.write)] {
        for path in paths {
            let rooted = path.starts_with('/') || path.starts_with("~/");
            let trimmed = path.trim_end_matches('/');
            let why = if trimmed == "~" {
                "the home itself, which would undo the jail"
            } else if rooted && trimmed.is_empty() {
                "the whole file system, which would undo the jail"
            } else if !rooted {
                "not absolute or under `~/`"
            } else {
                continue;
            };
            problems.push(format!(
                "sandbox `{name}` has `{field}` path `{path}`, which is {why}"
            ));
        }
    }
    for variable in &sandbox.env {
        let named = variable
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && variable
                .chars()
                .all(|char| char.is_ascii_alphanumeric() || char == '_');
        if !named {
            problems.push(format!(
                "sandbox `{name}` keeps `{variable}` in `env`, which is not a variable name"
            ));
        } else if secrets.contains(variable) {
            problems.push(format!(
                "sandbox `{name}` keeps `{variable}` in `env`, which holds a secret of the factory"
            ));
        }
    }
    for entry in sandbox.network.iter().flatten() {
        if let Err(why) = priory_runtime::net::Rule::parse(entry) {
            problems.push(format!(
                "sandbox `{name}` has `network` entry `{entry}`, which is {why}"
            ));
        }
    }
    problems
}

/// What `priory check` refuses in `[kit]`: an empty repository or ref, one git would read as an
/// option, and a path that leaves the repository.
pub(super) fn kit_problems(kit: &crate::factory::Kit, memories: bool) -> Vec<String> {
    let mut problems = repo_problems("kit", &kit.repo, kit.reference.as_deref());
    problems.extend(path_problems("kit", "a kit path", &kit.paths()));
    if let Some(index) = kit.index.as_deref() {
        if memories {
            problems.push(
                "`[kit]` `index` is unused beside `[memories]`, where the pull request goes: set `[memories]` `index`".to_owned(),
            );
        }
        problems.extend(index_problems("kit", index, kit.paths()[2].1, Some(kit)));
    }
    problems
}

/// An `index` of `[table]` that leaves the repository, that sits in the memories folder `folder`
/// under any name but `MEMORY.md`, the one file that folder skips, or that is a file runs read from
/// `kit`, the kit in the same repository: its instructions file or a file under its skills folder.
fn index_problems(
    table: &str,
    index: &str,
    folder: &str,
    kit: Option<&crate::factory::Kit>,
) -> Vec<String> {
    let mut problems = path_problems(table, "an index path", &[("index", index)]);
    if !problems.is_empty() {
        return problems;
    }
    let path = std::path::Path::new(index);
    if let Some([(_, skills), (_, instructions), _]) = kit.map(|kit| kit.paths()) {
        if path == std::path::Path::new(instructions) {
            problems.push(format!(
                "`[{table}]` `index` is `{index}`, the kit's instructions file, which runs read: name another file"
            ));
        }
        if path.starts_with(skills) {
            problems.push(format!(
                "`[{table}]` `index` is `{index}`, in the kit's skills folder, which runs read: name a file outside it"
            ));
        }
    }
    let inside = path
        .parent()
        .is_some_and(|parent| parent == std::path::Path::new(folder.trim_end_matches('/')));
    if inside && path.file_name() != Some("MEMORY.md".as_ref()) {
        problems.push(format!(
            "`[{table}]` `index` is `{index}`, in the memories folder: name it `MEMORY.md`, the one file that folder skips"
        ));
    }
    problems
}

/// What `priory check` refuses in `[memories]`, as in `[kit]`.
pub(super) fn memories_problems(
    memories: &crate::factory::MemoriesRepo,
    kit: Option<&crate::factory::Kit>,
) -> Vec<String> {
    let mut problems = repo_problems("memories", &memories.repo, memories.reference.as_deref());
    problems.extend(path_problems(
        "memories",
        "a memories path",
        &[("path", memories.path())],
    ));
    if let Some(index) = memories.index.as_deref() {
        let kit = kit.filter(|kit| kit.repo == memories.repo);
        problems.extend(index_problems("memories", index, memories.path(), kit));
    }
    problems
}

/// An empty `repo` or `ref` of `[table]`, or one git would read as an option.
fn repo_problems(table: &str, repo: &str, reference: Option<&str>) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, value) in [("repo", Some(repo)), ("ref", reference)] {
        match value.map(str::trim) {
            Some("") => problems.push(format!("`[{table}]` `{key}` is empty")),
            Some(value) if value.starts_with('-') => problems.push(format!(
                "`[{table}]` `{key}` is `{value}`: it cannot start with `-`"
            )),
            _ => {}
        }
    }
    problems
}

/// Each path of `[table]` that is empty, absolute, or leaves the repository.
pub(super) fn path_problems(table: &str, what: &str, paths: &[(&str, &str)]) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, path) in paths {
        let inside = !path.is_empty()
            && std::path::Path::new(path)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)));
        if !inside {
            problems.push(format!(
                "`[{table}]` `{key}` is `{path}`: {what} is relative and stays inside the repository"
            ));
        }
    }
    problems
}

/// Why the command `named`, under the factory folder `dir`, is not an executable file, if it is not.
pub(super) fn not_executable(dir: &Path, named: &Path) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let shown = named.display();
    match std::fs::metadata(dir.join(named)) {
        Ok(file) if file.is_file() && file.permissions().mode() & 0o111 == 0 => {
            Some(format!("{shown} is not executable: chmod +x it"))
        }
        Ok(file) if file.is_file() => None,
        _ => Some(format!("{shown} is not a file in the factory folder")),
    }
}

/// Why the `record` command `record` is not an executable file inside the factory folder `dir`, as
/// through `..` or a symbolic link that leads out.
pub fn recorder(dir: &Path, record: &Path) -> Result<std::path::PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let shown = record.display();
    let folder = dir
        .canonicalize()
        .map_err(|why| format!("cannot read the factory folder: {why}"))?;
    let program = dir
        .join(record)
        .canonicalize()
        .map_err(|_| format!("{shown} is not a file in the factory folder"))?;
    if !program.starts_with(&folder) {
        return Err(format!("{shown} leads outside the factory folder"));
    }
    match std::fs::metadata(&program) {
        Ok(file) if file.is_file() && file.permissions().mode() & 0o111 == 0 => {
            Err(format!("{shown} is not executable: chmod +x it"))
        }
        Ok(file) if file.is_file() => Ok(program),
        _ => Err(format!("{shown} is not a file in the factory folder")),
    }
}
