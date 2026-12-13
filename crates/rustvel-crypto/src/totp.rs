//! Time-based one-time codes (RFC 6238): the six digits an authenticator app shows.
//!
//! ```ignore
//! let secret = totp::secret();                                   // keep it encrypted; show it once as a QR code
//! let uri = totp::uri("My App", "ann@example.com", &secret);     // what the QR code holds
//! if totp::verify(&secret, "123456") { /* signed in */ }
//! ```

use hmac::{Hmac, Mac};
use rand::RngCore;
use sha1::Sha1;

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const STEP: u64 = 30;
const DIGITS: u32 = 6;

/// A new secret: 20 random bytes, in base32 as authenticator apps expect.
pub fn secret() -> String {
    let mut bytes = [0u8; 20];
    rand::thread_rng().fill_bytes(&mut bytes);
    base32(&bytes)
}

fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let (mut buffer, mut bits) = (0u32, 0);
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            out.push(ALPHABET[((buffer >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn unbase32(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buffer, mut bits) = (0u32, 0);
    for c in text.bytes().filter(|c| *c != b' ' && *c != b'=') {
        let value = ALPHABET.iter().position(|a| *a == c.to_ascii_uppercase())? as u32;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            out.push((buffer >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

/// The code for a secret at a unix time.
pub fn code_at(secret: &str, unix: u64) -> Option<String> {
    let key = unbase32(secret)?;
    let mut mac = Hmac::<Sha1>::new_from_slice(&key).ok()?;
    mac.update(&(unix / STEP).to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[19] & 0x0f) as usize;
    let number =
        u32::from_be_bytes([digest[offset] & 0x7f, digest[offset + 1], digest[offset + 2], digest[offset + 3]]);
    Some(format!("{:0width$}", number % 10u32.pow(DIGITS), width = DIGITS as usize))
}

/// Whether `code` is right now, or one step either side (clocks drift). Works once per code per call site: store
/// the last used step if replays matter to you.
pub fn verify(secret: &str, code: &str) -> bool {
    verify_at(secret, code, rustvel_now())
}

fn rustvel_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn verify_at(secret: &str, code: &str, unix: u64) -> bool {
    let code: String = code.chars().filter(char::is_ascii_digit).collect();
    if code.len() != DIGITS as usize {
        return false;
    }
    [unix.saturating_sub(STEP), unix, unix + STEP]
        .iter()
        .filter_map(|t| code_at(secret, *t))
        .fold(false, |found, expected| found | crate::equals(&expected, &code))
}

/// The `otpauth://` link an authenticator app reads from a QR code.
pub fn uri(issuer: &str, account: &str, secret: &str) -> String {
    let encode = |text: &str| -> String {
        text.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    format!(
        "otpauth://totp/{}:{}?secret={secret}&issuer={}&algorithm=SHA1&digits={DIGITS}&period={STEP}",
        encode(issuer),
        encode(account),
        encode(issuer)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238, appendix B: the SHA-1 secret "12345678901234567890", six digits (the RFC lists eight).
    #[test]
    fn rfc_vectors() {
        let secret = base32(b"12345678901234567890");
        for (time, expected) in
            [(59, "287082"), (1_111_111_109, "081804"), (1_234_567_890, "005924"), (2_000_000_000, "279037")]
        {
            assert_eq!(code_at(&secret, time).unwrap(), expected, "at {time}");
        }
    }

    #[test]
    fn verifies_with_drift_and_rejects_others() {
        let secret = secret();
        let now = 1_700_000_000;
        let code = code_at(&secret, now).unwrap();
        assert!(verify_at(&secret, &code, now));
        assert!(verify_at(&secret, &code, now + 30), "one step late");
        assert!(verify_at(&secret, &format!("{} {}", &code[..3], &code[3..]), now), "spaces are fine");
        assert!(!verify_at(&secret, &code, now + 120));
        assert!(!verify_at(&secret, "12345", now));
        assert_eq!(unbase32(&base32(b"hello")).unwrap(), b"hello");
        assert!(uri("My App", "a@b.c", "ABC").starts_with("otpauth://totp/My%20App:a%40b.c?secret=ABC&issuer=My%20App"));
    }
}
