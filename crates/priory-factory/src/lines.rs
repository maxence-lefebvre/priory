use serde::Deserialize;
use serde::de::IgnoredAny;
use std::collections::BTreeMap;

/// Where each top-level field and each step of a trigger or workflow file starts, and where each
/// key of a `keep-busy.toml` pool starts.
#[derive(Debug, Default, Clone)]
pub struct Lines {
    fields: BTreeMap<String, usize>,
    steps: Vec<usize>,
    pools: Vec<BTreeMap<String, usize>>,
}

impl Lines {
    pub fn field(&self, name: &str) -> Option<usize> {
        self.fields.get(name).copied()
    }

    pub fn step(&self, index: usize) -> Option<usize> {
        self.steps.get(index).copied()
    }

    /// The line of `name` in the pool at `index` of `pools`.
    pub fn pool_field(&self, index: usize, name: &str) -> Option<usize> {
        self.pools.get(index)?.get(name).copied()
    }
}

#[derive(Deserialize)]
struct Steps<S> {
    // The rules of a lanes file are indexed the same way as the steps of a workflow.
    #[serde(default = "Vec::new", alias = "rules")]
    steps: Vec<S>,
}

#[derive(Deserialize)]
struct Pools<S> {
    pools: Vec<BTreeMap<String, S>>,
}

pub fn toml(text: &str, first_line: usize) -> Option<Lines> {
    type Value = toml::Spanned<IgnoredAny>;
    let line =
        |value: &Value| crate::factory::line_column(text, value.span().start).0 + first_line - 1;
    let fields: BTreeMap<String, Value> = toml::from_str(text).ok()?;
    let steps: Steps<Value> = toml::from_str(text).ok()?;
    // Only `keep-busy.toml` has `pools`: any other file leaves them empty.
    let pools = toml::from_str::<Pools<Value>>(text).map_or_else(
        |_| Vec::new(),
        |pools| {
            pools
                .pools
                .iter()
                .map(|pool| {
                    pool.iter()
                        .map(|(name, at)| (name.clone(), line(at)))
                        .collect()
                })
                .collect()
        },
    );
    Some(Lines {
        fields: fields
            .iter()
            .map(|(name, at)| (name.clone(), line(at)))
            .collect(),
        steps: steps.steps.iter().map(line).collect(),
        pools,
    })
}

pub fn yaml(text: &str, first_line: usize) -> Option<Lines> {
    type Value = serde_saphyr::Spanned<IgnoredAny>;
    let line = |value: &Value| value.referenced.line() as usize + first_line - 1;
    let fields: BTreeMap<String, Value> = serde_saphyr::from_str(text).ok()?;
    let steps: Steps<Value> = serde_saphyr::from_str(text).ok()?;
    Some(Lines {
        fields: fields
            .iter()
            .map(|(name, at)| (name.clone(), line(at)))
            .collect(),
        steps: steps.steps.iter().map(line).collect(),
        pools: Vec::new(),
    })
}
