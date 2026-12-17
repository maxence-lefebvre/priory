//! `priory budget set`: today's ceiling of a usage cap, set by a person until the next budget day.
//! It is a file beside the kept readings, so it needs the daemon neither to set nor to read.

use jiff::Timestamp;
use priory_factory::usage::PlanWindow;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A ceiling a person set, and when it ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Override {
    pub ceiling: f64,
    pub until: Timestamp,
}

pub type Overrides = BTreeMap<PlanWindow, Override>;

// An account's file is `<account>.json`, whose name has no dot, so this name never collides.
fn path(home: &Path) -> PathBuf {
    home.join("usage").join("set.ceilings.json")
}

/// Every override in Priory's `home`, ended ones included. A missing or malformed file holds none.
pub fn read(home: &Path) -> Overrides {
    let Some(file) = std::fs::read_to_string(path(home))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return Overrides::new();
    };
    let Some(object) = file.as_object() else {
        return Overrides::new();
    };
    object
        .iter()
        .filter_map(|(name, set)| {
            let window = PlanWindow::named(name)?;
            let ceiling = set["ceiling"].as_f64()?;
            let until = set["until"].as_str()?.parse().ok()?;
            Some((window, Override { ceiling, until }))
        })
        .collect()
}

/// Sets `window`'s ceiling to `ceiling` until `until`, keeping the other windows' overrides.
pub fn set(home: &Path, window: PlanWindow, set: Override) -> Result<(), String> {
    let mut all = read(home);
    all.insert(window, set);
    let value: serde_json::Map<String, Value> = all
        .iter()
        .map(|(window, set)| {
            let until = set.until.to_string();
            (
                window.name().to_owned(),
                json!({ "ceiling": set.ceiling, "until": until }),
            )
        })
        .collect();
    let file = path(home);
    let folder = file.parent().expect("the file is in a folder");
    let written = std::fs::create_dir_all(folder).and_then(|()| {
        let partial = folder.join(format!(".set.ceilings.{}", std::process::id()));
        std::fs::write(&partial, Value::Object(value).to_string())?;
        std::fs::rename(&partial, &file)
    });
    written.map_err(|error| format!("{}: {error}", file.display()))
}
