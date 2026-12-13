use std::fmt;

use rustvel_core::NotFound;

/// A database error. `NotFound` becomes a 404 when a handler returns it.
#[derive(Debug)]
pub enum Error {
    NotFound(NotFound),
    Sql(sqlx::Error),
    /// A row didn't fit the type it was read into.
    Decode(String),
    /// The connection couldn't be set up.
    Config(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(e) => e.fmt(f),
            Self::Sql(e) => write!(f, "database error: {e}"),
            Self::Decode(e) => write!(f, "couldn't read a row: {e}"),
            Self::Config(e) => write!(f, "database setup: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NotFound(e) => Some(e),
            Self::Sql(e) => Some(e),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for Error {
    fn from(err: sqlx::Error) -> Self {
        Self::Sql(err)
    }
}

impl From<serde_json::Error> for Error {
    fn from(err: serde_json::Error) -> Self {
        Self::Decode(err.to_string())
    }
}
