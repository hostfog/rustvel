//! Encryption, signing, password hashing and random strings, all keyed by the app's `APP_KEY`.
//!
//! The key lives in `config/app.toml` as `key = "${APP_KEY}"`, written `base64:...`.
//! `rustvel key:generate` makes one.

use std::sync::RwLock;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::distributions::Alphanumeric;
use rand::{Rng, RngCore};
use sha2::Sha256;

pub mod hash;
pub mod totp;

static KEY: RwLock<Option<[u8; 32]>> = RwLock::new(None);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    Missing,
    Invalid,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => write!(f, "No app key is set. Run `rustvel key:generate`, or set APP_KEY in .env."),
            Self::Invalid => write!(f, "APP_KEY must be 32 bytes, written base64:... (run `rustvel key:generate`)."),
        }
    }
}

impl std::error::Error for KeyError {}

/// A new random key, written the way `.env` stores it.
pub fn generate_key() -> String {
    let mut key = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut key);
    format!("base64:{}", STANDARD.encode(key))
}

/// Reads `base64:...` (or 32 plain bytes) into a key.
pub fn parse_key(text: &str) -> Result<[u8; 32], KeyError> {
    if text.is_empty() {
        return Err(KeyError::Missing);
    }
    let bytes = match text.strip_prefix("base64:") {
        Some(b64) => STANDARD.decode(b64).map_err(|_| KeyError::Invalid)?,
        None => text.as_bytes().to_vec(),
    };
    bytes.try_into().map_err(|_| KeyError::Invalid)
}

/// Loads the key from `app.key`. `App::new` calls this and stops when it fails.
pub fn load_key() -> Result<(), KeyError> {
    let text: String = rustvel_core::config::get_or("app.key", String::new());
    set_key(parse_key(&text)?);
    Ok(())
}

pub fn set_key(key: [u8; 32]) {
    *KEY.write().unwrap_or_else(|e| e.into_inner()) = Some(key);
}

fn key() -> [u8; 32] {
    if let Some(key) = *KEY.read().unwrap_or_else(|e| e.into_inner()) {
        return key;
    }
    // Only reached in tests and tools that never loaded a key: use a random one for this process. Made under the
    // write lock, so two threads arriving together end up with the same key.
    *KEY.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| {
        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        key
    })
}

/// Encrypts with AES-256-GCM. The result is URL- and cookie-safe text.
pub fn encrypt(plain: &[u8]) -> String {
    let cipher = Aes256Gcm::new(&key().into());
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce);
    let sealed = cipher.encrypt(Nonce::from_slice(&nonce), plain).expect("AES-GCM encryption never fails");
    URL_SAFE_NO_PAD.encode([nonce.as_slice(), &sealed].concat())
}

/// The plain bytes, or `None` when the text was changed, made with another key, or isn't ours at all.
pub fn decrypt(text: &str) -> Option<Vec<u8>> {
    let raw = URL_SAFE_NO_PAD.decode(text).ok()?;
    if raw.len() < 12 + 16 {
        return None;
    }
    let (nonce, sealed) = raw.split_at(12);
    Aes256Gcm::new(&key().into()).decrypt(Nonce::from_slice(nonce), sealed).ok()
}

pub fn encrypt_string(plain: &str) -> String {
    encrypt(plain.as_bytes())
}

pub fn decrypt_string(text: &str) -> Option<String> {
    String::from_utf8(decrypt(text)?).ok()
}

/// An HMAC-SHA256 signature of `data`, as URL-safe text.
pub fn sign(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(mac(data).finalize().into_bytes())
}

/// Whether `signature` was made by [`sign`] for `data`. Takes the same time whatever the answer.
pub fn verify(data: &[u8], signature: &str) -> bool {
    let Ok(sig) = URL_SAFE_NO_PAD.decode(signature) else { return false };
    mac(data).verify_slice(&sig).is_ok()
}

fn mac(data: &[u8]) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&key()).expect("HMAC takes any key length");
    mac.update(data);
    mac
}

/// The SHA-256 of `data` as lowercase hex, for storing tokens so a leaked table can't be used.
pub fn sha256_hex(data: &str) -> String {
    use sha2::Digest;
    Sha256::digest(data.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Random letters and digits, from the system's secure random source.
pub fn random_string(len: usize) -> String {
    rand::thread_rng().sample_iter(&Alphanumeric).take(len).map(char::from).collect()
}

/// Compares two strings in constant time, for tokens.
pub fn equals(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        let key = generate_key();
        assert!(key.starts_with("base64:"));
        assert_eq!(parse_key(&key).unwrap().len(), 32);
        assert_eq!(parse_key(""), Err(KeyError::Missing));
        assert_eq!(parse_key("base64:c2hvcnQ="), Err(KeyError::Invalid));
    }

    #[test]
    fn encrypts_and_detects_tampering() {
        let sealed = encrypt_string("secret");
        assert_ne!(sealed, encrypt_string("secret"), "a fresh nonce each time");
        assert_eq!(decrypt_string(&sealed).as_deref(), Some("secret"));

        let mut bytes = URL_SAFE_NO_PAD.decode(&sealed).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        assert_eq!(decrypt(&URL_SAFE_NO_PAD.encode(bytes)), None);
        assert_eq!(decrypt("not ours"), None);
    }

    #[test]
    fn signs() {
        let sig = sign(b"user=1");
        assert!(verify(b"user=1", &sig));
        assert!(!verify(b"user=2", &sig));
        assert!(!verify(b"user=1", "nope"));
    }

    #[test]
    fn random_and_equals() {
        let a = random_string(40);
        assert_eq!(a.len(), 40);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric()));
        assert!(equals(&a, &a.clone()));
        assert!(!equals(&a, &random_string(40)));
        assert!(!equals("a", "ab"));
    }
}
