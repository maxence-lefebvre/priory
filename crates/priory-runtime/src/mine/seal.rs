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
pub(crate) fn work_tree(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Makes `sealed` a folder only its owner may open, outside every git work tree and outside
/// `bank`, and returns it in full. A refused folder is not made.
pub fn folder(sealed: &Path, bank: &Path) -> Result<PathBuf, String> {
    let shown = sealed.display();
    let whole = super::full(sealed)?;
    let bank = fs::canonicalize(bank).map_err(|error| format!("{}: {error}", bank.display()))?;
    if whole.starts_with(&bank) {
        return Err(format!("{shown} is inside the case bank"));
    }
    if let Some(tree) = work_tree(&whole) {
        return Err(format!(
            "{shown} is inside the git work tree {}: seal it outside every checkout",
            tree.display()
        ));
    }
    fs::create_dir_all(&whole).map_err(|error| format!("{shown}: {error}"))?;
    fs::set_permissions(&whole, fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("{shown}: {error}"))?;
    fs::canonicalize(&whole).map_err(|error| format!("{shown}: {error}"))
}

/// True when `sealed` holds a case folder.
fn holds_cases(sealed: &Path) -> bool {
    fs::read_dir(sealed).is_ok_and(|entries| {
        entries
            .filter_map(Result::ok)
            .any(|entry| entry.path().join("case.toml").is_file())
    })
}

/// The salt in `path`, made from 32 random bytes with mode 600 when the file is missing. It
/// refuses a salt inside `bank` or a git work tree, since the salt tells the sealed side of any
/// key, and it makes no new salt once `sealed` holds a case, since a new salt splits again.
pub fn salt(path: &Path, sealed: &Path, bank: &Path) -> Result<String, String> {
    let shown = path.display();
    let whole = super::full(path)?;
    let bank = fs::canonicalize(bank).map_err(|error| format!("{}: {error}", bank.display()))?;
    if whole.starts_with(&bank) {
        return Err(format!(
            "{shown} is inside the case bank: keep the salt outside it"
        ));
    }
    if let Some(tree) = whole.parent().and_then(work_tree) {
        return Err(format!(
            "{shown} is inside the git work tree {}: keep the salt outside every checkout",
            tree.display()
        ));
    }
    if !path.exists() {
        if holds_cases(sealed) {
            return Err(format!(
                "{shown} is missing, but {} already holds sealed cases: give the salt they were \
                 sealed with",
                sealed.display()
            ));
        }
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

    /// A new folder outside every git work tree, with a bank and a sealed folder that holds a case.
    fn sealed_bank(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("priory-seal-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (bank, sealed) = (dir.join("bank"), dir.join("sealed"));
        fs::create_dir_all(&bank).unwrap();
        fs::create_dir_all(sealed.join("case")).unwrap();
        fs::write(sealed.join("case/case.toml"), "").unwrap();
        (dir, bank, sealed)
    }

    #[test]
    fn a_lost_salt_is_not_made_again_once_cases_are_sealed() {
        let (dir, bank, sealed) = sealed_bank("lost");

        let made = salt(&dir.join("salt"), &sealed, &bank);

        assert!(
            made.as_ref()
                .is_err_and(|error| error.contains("already holds sealed cases")),
            "{made:?}"
        );
        assert!(!dir.join("salt").exists());
    }

    #[test]
    fn a_salt_in_the_bank_or_in_a_checkout_is_refused() {
        let (dir, bank, sealed) = sealed_bank("salt-place");
        fs::remove_dir_all(sealed.join("case")).unwrap();
        fs::create_dir_all(dir.join("checkout/.git")).unwrap();

        let in_bank = salt(&bank.join("salt"), &sealed, &bank);
        let in_checkout = salt(&dir.join("checkout/salt"), &sealed, &bank);

        assert!(
            in_bank
                .as_ref()
                .is_err_and(|error| error.contains("inside the case bank")),
            "{in_bank:?}"
        );
        assert!(
            in_checkout
                .as_ref()
                .is_err_and(|error| error.contains("git work tree")),
            "{in_checkout:?}"
        );
        assert!(!bank.join("salt").exists() && !dir.join("checkout/salt").exists());
        assert!(salt(&dir.join("salt"), &sealed, &bank).is_ok());
    }

    #[test]
    fn a_refused_sealed_folder_is_not_made() {
        let (_, bank, _) = sealed_bank("refused");

        let refused = folder(&bank.join("sealed"), &bank);

        assert!(refused.is_err());
        assert!(!bank.join("sealed").exists());
    }
}
