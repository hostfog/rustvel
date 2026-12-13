//! Requests, responses, errors, sessions, cookies and CSRF protection.

pub mod context;
pub mod cookie;
pub mod csrf;
mod error;
mod request;
pub mod response;
pub mod session;
pub mod upload;

pub use axum::http::{HeaderMap, Method, StatusCode};
pub use cookie::Cookie;
pub use error::{abort, Error};
pub use request::{client_ip, Request};
pub use response::ResponseExt;
pub use session::Session;
pub use upload::{FileInfo, UploadedFile};

pub type Response = axum::response::Response;

/// What a handler returns: a response, or an [`Error`] that becomes one.
pub type Result<T = Response, E = Error> = std::result::Result<T, E>;
