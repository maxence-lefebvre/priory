//! Reads the values of the secrets a run, a `run` action or a `record` command names from the
//! daemon's environment. An error names the variable, never a value.

use priory_factory::factory::Factory;
use priory_runtime::secrets::Value;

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
