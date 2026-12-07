//! Reads the values of the secrets a run, a `run` action or a `record` command names from the
//! daemon's environment. An error names the variable, never a value.

use priory_factory::factory::Factory;
use priory_runtime::script::Env;
use priory_runtime::secrets::Value;
use std::ffi::OsString;
use std::path::Path;

/// What a process starts with: the daemon's variables it loses, and each secret's variable and
/// value.
#[derive(Debug, Default)]
pub struct Resolved {
    pub unset: Vec<String>,
    pub given: Vec<(String, Value)>,
}

/// What `who`, such as `agent reviewer`, starts with when it names `named`, for a task in `repo`.
pub fn resolve(
    factory: &Factory,
    who: &str,
    named: Option<&[String]>,
    repo: Option<&str>,
) -> Result<Resolved, String> {
    let scrub = factory.scrub(named, repo);
    let mut given = Vec::new();
    for (name, secret) in scrub.given {
        let value = std::env::var(&secret.env)
            .ok()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{who}: secret {name}: {} is not set", secret.env))?;
        given.push((secret.to.clone(), Value::new(value)));
    }
    Ok(Resolved {
        unset: scrub.unset,
        given,
    })
}

/// The environment of a command the daemon runs for `task`, `who` naming it in an error: it loses
/// every secret variable of the factory, gets back each secret `named` gives for `repo`, and gets
/// the task, Priory home, the state file and the factory folder, each absolute.
pub(crate) fn command_env(
    home: &Path,
    factory: &Factory,
    task: i64,
    who: &str,
    named: Option<&[String]>,
    repo: Option<&str>,
) -> Result<Env, String> {
    let resolved = resolve(factory, who, named, repo)?;
    let absolute = |path: &Path| {
        std::path::absolute(path)
            .map(OsString::from)
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    let state_file = std::env::var_os("PRIORY_DB").unwrap_or_default();
    let mut set = vec![
        ("PRIORY_TASK".to_owned(), OsString::from(task.to_string())),
        ("PRIORY_HOME".to_owned(), absolute(home)?),
        ("PRIORY_DB".to_owned(), absolute(Path::new(&state_file))?),
        ("PRIORY_FACTORY".to_owned(), absolute(&factory.dir)?),
    ];
    set.extend(
        resolved
            .given
            .into_iter()
            .map(|(name, value)| (name, OsString::from(value.expose()))),
    );
    Ok(Env {
        remove: resolved.unset,
        set,
    })
}
