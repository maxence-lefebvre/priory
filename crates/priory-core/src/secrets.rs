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

/// The value of `secret` in this process's environment, or `None` when its variable is unset or
/// empty.
pub fn value(secret: &priory_factory::secrets::Secret) -> Option<Value> {
    std::env::var(&secret.env)
        .ok()
        .filter(|value| !value.is_empty())
        .map(Value::new)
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
        let value = value(secret)
            .ok_or_else(|| format!("{who}: secret {name}: {} is not set", secret.env))?;
        given.push((secret.to.clone(), value));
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
    let env = Env::scrubbed(resolved.unset)
        .set("PRIORY_TASK", task.to_string())
        .set("PRIORY_HOME", absolute(home)?)
        .set("PRIORY_DB", absolute(Path::new(&state_file))?)
        .set("PRIORY_FACTORY", absolute(&factory.dir)?);
    Ok(resolved
        .given
        .into_iter()
        .fold(env, |env, (name, value)| env.set(name, value.expose())))
}

/// The environment of a command the daemon runs for itself rather than for a step, such as a sweep
/// script, a delivery, the attach command, the embedder or a `claude -p` call: the daemon's, without
/// the factory's own secret variables and the `env` of each declared secret. It names no secret, so
/// it keeps the daemon's `as` variables, as a run of an agent without `secrets` does.
pub(crate) fn daemon_env(factory: &Factory) -> Env {
    Env::scrubbed(factory.scrub(None, None).unset)
}
