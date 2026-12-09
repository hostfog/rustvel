//! Casts: how a field is stored, for what the column type alone doesn't say.
//!
//! Most casts are just field types here: `bool` for `boolean`, `DateTime` for `datetime`, `f64` for
//! `decimal`, and any `Serialize` struct, `Vec` or `HashMap` for `array`/`json`/`collection` (stored as JSON
//! text). Enums are serde enums. What's left are casts that change the stored value:
//!
//! ```ignore
//! #[derive(Model, Serialize, Deserialize)]
//! struct User {
//!     id: i64,
//!     #[serde(with = "casts::encrypted")]
//!     phone: String,                                  // encrypted with APP_KEY in the database
//!     #[serde(with = "casts::encrypted_option", default)]
//!     two_factor_secret: Option<String>,
//!     #[serde(with = "casts::comma_list", default)]
//!     tags: Vec<String>,                              // "rust,web" in the database
//! }
//! ```
//!
//! Encrypted fields can't be searched with `where_`; look rows up by another column.

use serde::{de::Error as _, Deserialize, Deserializer, Serializer};

/// A string kept encrypted in the database.
pub mod encrypted {
    use super::*;

    pub fn serialize<S: Serializer>(value: &str, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&rustvel_crypto::encrypt_string(value))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        let stored = String::deserialize(d)?;
        rustvel_crypto::decrypt_string(&stored)
            .ok_or_else(|| D::Error::custom("an encrypted field couldn't be decrypted"))
    }
}

/// An optional string kept encrypted in the database; `None` stays `NULL`.
pub mod encrypted_option {
    use super::*;

    pub fn serialize<S: Serializer>(value: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(v) => s.serialize_some(&rustvel_crypto::encrypt_string(v)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
        match Option::<String>::deserialize(d)? {
            Some(stored) => rustvel_crypto::decrypt_string(&stored)
                .map(Some)
                .ok_or_else(|| D::Error::custom("an encrypted field couldn't be decrypted")),
            None => Ok(None),
        }
    }
}

/// A list stored as comma-separated text.
pub mod comma_list {
    use super::*;

    pub fn serialize<S: Serializer>(value: &[String], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&value.join(","))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
        let stored = Option::<String>::deserialize(d)?.unwrap_or_default();
        Ok(stored.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect())
    }
}
