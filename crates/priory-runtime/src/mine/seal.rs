//! The sealed slice: a salted hash of each case's key puts a fixed share of the cases in a folder
//! outside every git work tree, which only the comparison reads.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Whether the case keyed `key` falls in the sealed `share` of cases under `salt`.
pub fn sealed(salt: &str, key: &str, share: f64) -> bool {
    let digest = Sha256::digest(format!("{salt}\n{key}").as_bytes());
    let head = u64::from_be_bytes(digest[..8].try_into().expect("a digest has 32 bytes"));
    (head as f64) < share * (u64::MAX as f64)
}

/// The nearest folder at or above `path` that holds a `.git`, if any.
fn work_tree(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Makes `sealed` a folder only its owner may open, outside every git work tree and outside
/// `bank`, and returns it in full.
pub fn folder(sealed: &Path, bank: &Path) -> Result<PathBuf, String> {
    let shown = sealed.display();
    fs::create_dir_all(sealed).map_err(|error| format!("{shown}: {error}"))?;
    let sealed = fs::canonicalize(sealed).map_err(|error| format!("{shown}: {error}"))?;
    let bank = fs::canonicalize(bank).map_err(|error| format!("{}: {error}", bank.display()))?;
    if sealed.starts_with(&bank) {
        return Err(format!("{shown} is inside the case bank"));
    }
    if let Some(tree) = work_tree(&sealed) {
        return Err(format!(
            "{shown} is inside the git work tree {}: seal it outside every checkout",
            tree.display()
        ));
    }
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("{shown}: {error}"))?;
    Ok(sealed)
}

/// The salt in `path`, made from 32 random bytes with mode 600 when the file is missing.
pub fn salt(path: &Path) -> Result<String, String> {
    let shown = path.display();
    if !path.exists() {
        let mut bytes = [0u8; 32];
        fs::File::open("/dev/urandom")
            .and_then(|mut random| random.read_exact(&mut bytes))
            .map_err(|error| format!("/dev/urandom: {error}"))?;
        let text: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(|error| format!("{shown}: {error}"))?;
        std::io::Write::write_all(&mut file, format!("{text}\n").as_bytes())
            .map_err(|error| format!("{shown}: {error}"))?;
    }
    let text = fs::read_to_string(path).map_err(|error| format!("{shown}: {error}"))?;
    let text = text.trim().to_owned();
    if text.len() < 32 {
        return Err(format!("{shown} holds a salt shorter than 32 characters"));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_salted_hash_seals_about_the_share_asked() {
        let salt = "0123456789abcdef0123456789abcdef";
        let count = (0..10_000)
            .filter(|n| sealed(salt, &format!("commit:{n}"), 0.3))
            .count();

        assert!((2_850..=3_150).contains(&count), "{count}");
        assert_ne!(
            (0..64)
                .map(|n| sealed(salt, &format!("commit:{n}"), 0.3))
                .collect::<Vec<_>>(),
            (0..64)
                .map(|n| sealed(
                    "another salt of thirty-two chars",
                    &format!("commit:{n}"),
                    0.3
                ))
                .collect::<Vec<_>>()
        );
    }
}
