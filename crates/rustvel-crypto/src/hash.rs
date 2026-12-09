//! Password hashing with bcrypt.
//!
//! ```ignore
//! let stored = hash::make("secret")?;
//! assert!(hash::check("secret", &stored));
//! ```

/// The bcrypt cost: `hashing.rounds` in the config, 12 by default.
fn rounds() -> u32 {
    rustvel_core::config::get_or("hashing.rounds", 12u32).clamp(4, 31)
}

pub fn make(password: &str) -> Result<String, bcrypt::BcryptError> {
    bcrypt::hash(password, rounds())
}

/// Whether `password` matches `hashed`. A malformed hash never matches.
pub fn check(password: &str, hashed: &str) -> bool {
    bcrypt::verify(password, hashed).unwrap_or(false)
}

/// Whether `hashed` was made with a different cost than the current one, so it should be made again at sign-in.
pub fn needs_rehash(hashed: &str) -> bool {
    let cost = hashed.split('$').nth(2).and_then(|c| c.parse::<u32>().ok());
    cost != Some(rounds())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_checks() {
        let hashed = bcrypt::hash("secret", 4).unwrap();
        assert!(check("secret", &hashed));
        assert!(!check("Secret", &hashed));
        assert!(!check("secret", "not a hash"));
        assert!(needs_rehash(&hashed));
    }
}
