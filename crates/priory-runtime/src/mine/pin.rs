//! The workspace version, pinned in the miner's worktree for the build: a release commit changes
//! it, and a new version rebuilds every crate of the workspace. Neither the hidden patch nor a
//! case's `start` holds the pin.

use std::fs;
use std::path::Path;

/// The files the pin changes, from the worktree's root: the manifest, and the lock cargo updates.
pub const FILES: [&str; 2] = ["Cargo.toml", "Cargo.lock"];

/// The version at `[workspace.package]` of a root manifest.
fn version(manifest: &toml::Table) -> Option<&str> {
    manifest
        .get("workspace")?
        .get("package")?
        .get("version")?
        .as_str()
}

/// `manifest` with its workspace version set to `pin`, and the path dependencies that require the
/// old version too, or None when it holds no workspace version or already holds `pin`.
pub fn manifest(text: &str, pin: &str) -> Option<String> {
    let mut manifest: toml::Table = text.parse().ok()?;
    let old = version(&manifest)?.to_owned();
    if old == pin {
        return None;
    }
    let workspace = manifest.get_mut("workspace")?.as_table_mut()?;
    workspace
        .get_mut("package")?
        .as_table_mut()?
        .insert("version".to_owned(), pin.into());
    if let Some(dependencies) = workspace
        .get_mut("dependencies")
        .and_then(toml::Value::as_table_mut)
    {
        for (_, dependency) in dependencies.iter_mut() {
            let Some(dependency) = dependency.as_table_mut() else {
                continue;
            };
            if !dependency.contains_key("path") {
                continue;
            }
            if let Some(wanted) = dependency.get("version").and_then(toml::Value::as_str) {
                let wanted = wanted.replace(&old, pin);
                dependency.insert("version".to_owned(), wanted.into());
            }
        }
    }
    toml::to_string(&manifest).ok()
}

/// Pins the workspace version of the worktree `work` to the one `state` keeps, the first version
/// the miner built. A manifest that is a link is left as it is.
pub fn pin(work: &Path, state: &Path) -> Result<(), String> {
    let root = work.join(FILES[0]);
    if fs::symlink_metadata(&root).map_or(true, |meta| !meta.is_file()) {
        return Ok(());
    }
    let text = fs::read_to_string(&root).map_err(|error| format!("{}: {error}", root.display()))?;
    let Some(old) = text
        .parse::<toml::Table>()
        .ok()
        .and_then(|manifest| version(&manifest).map(str::to_owned))
    else {
        return Ok(());
    };
    let kept = state.join("pin");
    let pin = match fs::read_to_string(&kept) {
        Ok(pin) => pin.trim().to_owned(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            super::phases::replace(&kept, old.as_bytes())?;
            return Ok(());
        }
        Err(error) => return Err(format!("{}: {error}", kept.display())),
    };
    let Some(pinned) = manifest(&text, &pin) else {
        return Ok(());
    };
    // Cargo updates the lock of the workspace's own packages by itself.
    super::write(&root, pinned.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_sets_the_workspace_version_and_the_path_dependencies() {
        let text = "[workspace]\nmembers = [\"a\"]\n\n[workspace.package]\nversion = \"1.3.160\"\n\n[workspace.dependencies]\na = { path = \"a\", version = \"=1.3.160\" }\nserde = \"1\"\n";

        let pinned: toml::Table = manifest(text, "1.4.0").unwrap().parse().unwrap();

        assert_eq!(version(&pinned), Some("1.4.0"));
        assert_eq!(
            pinned["workspace"]["dependencies"]["a"]["version"].as_str(),
            Some("=1.4.0")
        );
        assert_eq!(
            pinned["workspace"]["dependencies"]["serde"].as_str(),
            Some("1")
        );
        assert_eq!(manifest(text, "1.3.160"), None);
        assert_eq!(manifest("[package]\nname = \"a\"\n", "1.4.0"), None);
    }
}
