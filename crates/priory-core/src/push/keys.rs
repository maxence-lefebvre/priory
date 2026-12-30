//! The VAPID key pair, its JWT, and the RFC 8291 encryption of a notification.

use aes_gcm::Aes128Gcm;
use aes_gcm::aead::{Aead, KeyInit};
use base64ct::{Base64UrlUnpadded, Encoding};
use hkdf::Hkdf;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::Generate;
use p256::{PublicKey, SecretKey};
use sha2::Sha256;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The folder under Priory's home that holds the key pair and the requests in flight.
pub(super) fn folder(home: &Path) -> PathBuf {
    home.join("push")
}

/// Makes the VAPID key pair under `home` once: `push/vapid.key`, the private scalar, readable by
/// its owner only, and `push/vapid.pub`, the public key the browser subscribes with.
pub(crate) fn keys(home: &Path) -> Result<(), String> {
    let folder = folder(home);
    let at = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .map_err(|error| at(&folder, error))?;
    let private = folder.join("vapid.key");
    // Written whole beside it, then linked into place, so a crash never leaves a half key.
    let draft = folder.join(format!("vapid.key.{}", std::process::id()));
    let _ = fs::remove_file(&draft);
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&draft)
        .and_then(|mut file| {
            file.write_all(
                Base64UrlUnpadded::encode_string(&SecretKey::generate().to_bytes()).as_bytes(),
            )?;
            file.sync_all()
        })
        .map_err(|error| at(&draft, error))?;
    let linked = fs::hard_link(&draft, &private);
    let _ = fs::remove_file(&draft);
    match linked {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(at(&private, error)),
    }
    let key = private_key(home)?;
    let public = folder.join("vapid.pub");
    fs::write(&public, public_text(&key.public_key())).map_err(|error| at(&public, error))
}

/// The private key `keys` made. An error names the file, never its bytes.
pub(super) fn private_key(home: &Path) -> Result<SecretKey, String> {
    let private = folder(home).join("vapid.key");
    let text =
        fs::read_to_string(&private).map_err(|error| format!("{}: {error}", private.display()))?;
    Base64UrlUnpadded::decode_vec(text.trim())
        .ok()
        .and_then(|bytes| SecretKey::from_slice(&bytes).ok())
        .ok_or_else(|| format!("{} does not hold a P-256 key", private.display()))
}

pub(super) fn public_text(key: &PublicKey) -> String {
    Base64UrlUnpadded::encode_string(&key.to_sec1_bytes())
}

/// `GET /api/push/key`'s public key, or `None` until a daemon made the pair.
pub fn public_key(home: &Path) -> Option<String> {
    fs::read_to_string(folder(home).join("vapid.pub"))
        .ok()
        .map(|text| text.trim().to_owned())
}

/// The VAPID `sub` claim: who runs the sender. Apple refuses some `mailto:` forms, so a URL.
const SUBJECT: &str = "https://github.com/maxence-lefebvre/priory";

/// The VAPID JWT (RFC 8292) for the push service at `origin`, signed with ES256, for 12 hours.
pub(super) fn token(key: &SecretKey, origin: &str) -> Result<String, String> {
    let exp = priory_runtime::clock::wall().as_second() + 12 * 3600;
    let encode =
        |json: serde_json::Value| Base64UrlUnpadded::encode_string(json.to_string().as_bytes());
    let input = format!(
        "{}.{}",
        encode(serde_json::json!({ "typ": "JWT", "alg": "ES256" })),
        encode(serde_json::json!({ "aud": origin, "exp": exp, "sub": SUBJECT })),
    );
    let signature: Signature = SigningKey::from(key).sign(input.as_bytes());
    Ok(format!(
        "{input}.{}",
        Base64UrlUnpadded::encode_string(&signature.to_bytes())
    ))
}

/// The body RFC 8291 sends: the aes128gcm header, with `from`'s public key, then `message`
/// encrypted for the subscription's key `to` and its `auth` secret.
pub(super) fn encrypt(
    to: &PublicKey,
    auth: &[u8],
    from: &SecretKey,
    salt: &[u8; 16],
    message: &[u8],
) -> Result<Vec<u8>, String> {
    let shared = p256::ecdh::diffie_hellman(from.to_nonzero_scalar(), to.as_affine());
    let (to, from) = (to.to_sec1_bytes(), from.public_key().to_sec1_bytes());
    let info = [b"WebPush: info\0".as_slice(), &to, &from].concat();
    let ikm: [u8; 32] = expand(auth, shared.raw_secret_bytes(), &info)?;
    let key: [u8; 16] = expand(salt, &ikm, b"Content-Encoding: aes128gcm\0")?;
    let nonce: [u8; 12] = expand(salt, &ikm, b"Content-Encoding: nonce\0")?;
    // One record, so the padding delimiter is 2, the last record's.
    let record = [message, &[2]].concat();
    let sealed = Aes128Gcm::new(&key.into())
        .encrypt(&nonce.into(), record.as_slice())
        .map_err(|_| "the push message could not be encrypted".to_owned())?;
    let size = u32::try_from(RECORD).expect("the record size fits");
    let length = u8::try_from(from.len()).expect("a SEC1 key is under 256 bytes");
    Ok([
        salt.as_slice(),
        &size.to_be_bytes(),
        &[length],
        &from,
        &sealed,
    ]
    .concat())
}

/// The record size the aes128gcm header names; a push message fits in one record.
const RECORD: usize = 4096;

/// HKDF-SHA-256 of `secret` with `salt`, expanded with `info` to `N` bytes.
fn expand<const N: usize>(salt: &[u8], secret: &[u8], info: &[u8]) -> Result<[u8; N], String> {
    let mut out = [0; N];
    Hkdf::<Sha256>::new(Some(salt), secret)
        .expand(info, &mut out)
        .map_err(|error| error.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(text: &str) -> Vec<u8> {
        Base64UrlUnpadded::decode_vec(&text.replace(' ', "")).unwrap()
    }

    #[test]
    fn encryption_matches_the_rfc_8291_example() {
        let to = PublicKey::from_sec1_bytes(&bytes(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        ))
        .unwrap();
        let from =
            SecretKey::from_slice(&bytes("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        let salt: [u8; 16] = bytes("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();

        let body = encrypt(
            &to,
            &bytes("BTBZMqHH6r4Tts7J_aSIgg"),
            &from,
            &salt,
            b"When I grow up, I want to be a watermelon",
        )
        .unwrap();

        let mut expected = bytes(
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml \
             mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        );
        expected.extend(bytes(
            "8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEs bI_0LpXMuGvnzQ",
        ));
        assert_eq!(body, expected);
    }
}
