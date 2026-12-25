//! `views/<name>.toml`: the web view's layouts.

use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};

/// `views/<name>.toml` or `.yaml`: a layout of the web view, a tree whose leaves are panels.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "view")]
pub struct View {
    pub layout: Node,
}

/// A row or column splits its space between its children; tabs show one child at a time.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Node {
    Row(
        #[serde(deserialize_with = "children")]
        #[schemars(length(min = 1))]
        Vec<Node>,
    ),
    Column(
        #[serde(deserialize_with = "children")]
        #[schemars(length(min = 1))]
        Vec<Node>,
    ),
    Tabs(
        #[serde(deserialize_with = "children")]
        #[schemars(length(min = 1))]
        Vec<Node>,
    ),
    Panel(Panel),
}

fn children<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Node>, D::Error> {
    let nodes = Vec::<Node>::deserialize(input)?;
    if nodes.is_empty() {
        return Err(D::Error::custom(
            "a row, column or tabs needs at least one child",
        ));
    }
    Ok(nodes)
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Panel {
    Desk,
    Asks,
    Inbox,
    Queue,
    Tasks,
    Runs,
    Terminal,
    Workflow,
    Reports,
    Costs,
}

/// The views Priory ships, by name.
pub(super) const VIEWS: &[(&str, &str)] = &[("default", include_str!("../../views/default.toml"))];
