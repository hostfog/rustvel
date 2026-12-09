use std::fmt;

use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use rustvel_validate::Errors;
use serde_json::{json, Map, Value};

use crate::context;

/// An error a handler returns. Any other error converts into a 500 with `?`.
pub enum Error {
    /// An HTTP status such as 404 or 403, with the message shown to the visitor.
    Status { code: StatusCode, message: String },
    /// Input that failed validation. A browser is sent back to the form with the errors and its old input; an API
    /// client gets a 422 with the errors as JSON.
    Validation { errors: Errors, input: Map<String, Value> },
    /// Anything else. The visitor sees "Server Error"; the details go to the log (and the page in debug mode).
    Internal(Box<dyn std::error::Error + Send + Sync>),
}

impl Error {
    pub fn status(code: u16) -> Self {
        let code = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let message = match code.as_u16() {
            419 => "Page Expired",
            _ => code.canonical_reason().unwrap_or("Error"),
        };
        Self::Status { code, message: message.to_string() }
    }

    pub fn new(code: u16, message: impl Into<String>) -> Self {
        let code = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        Self::Status { code, message: message.into() }
    }

    /// A validation error for one field, for checks the rules can't express.
    pub fn invalid(field: &str, message: impl Into<String>) -> Self {
        let mut errors = Errors::default();
        errors.add(field, message);
        Self::Validation { errors, input: Map::new() }
    }

    pub fn code(&self) -> StatusCode {
        match self {
            Self::Status { code, .. } => *code,
            Self::Validation { .. } => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

/// Stops the request with an HTTP status.
pub fn abort(code: u16) -> Error {
    Error::status(code)
}

impl<E> From<E> for Error
where
    E: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    fn from(err: E) -> Self {
        Self::Internal(err.into())
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status { code, message } => write!(f, "{} {message}", code.as_u16()),
            Self::Validation { errors, .. } => write!(f, "422 {errors}"),
            Self::Internal(err) => write!(f, "500 {err}"),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let ctx = context::current().unwrap_or_default();
        let this = match self {
            Self::Internal(err) if is_not_found(err.as_ref()) => Self::status(404),
            other => other,
        };
        let code = this.code();
        let message = match this {
            Self::Validation { errors, input } => return validation_response(errors, input, &ctx),
            Self::Status { message, .. } => message,
            Self::Internal(err) => {
                tracing::error!("{err}");
                if rustvel_core::debug() {
                    err.to_string()
                } else {
                    "Server Error".to_string()
                }
            }
        };
        if ctx.wants_json {
            (code, axum::Json(json!({ "message": message }))).into_response()
        } else {
            (code, Html(error_page(code, &message))).into_response()
        }
    }
}

/// Whether a "record not found" error is somewhere in the chain, as `find_or_fail` returns.
fn is_not_found(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(err);
    while let Some(e) = current {
        if e.is::<rustvel_core::NotFound>() {
            return true;
        }
        current = e.source();
    }
    false
}

fn validation_response(errors: Errors, mut input: Map<String, Value>, ctx: &context::Context) -> Response {
    let summary = {
        let first = errors.first_message().unwrap_or("The given data was invalid.").to_string();
        match errors.all().count() {
            0 | 1 => first,
            2 => format!("{first} (and 1 more error)"),
            n => format!("{first} (and {} more errors)", n - 1),
        }
    };
    match &ctx.session {
        Some(session) if !ctx.wants_json => {
            if input.is_empty() {
                input = ctx.input();
            }
            // Never send passwords back to the form.
            input.retain(|k, _| !k.contains("password") && k != "_token" && k != "_method");
            session.flash("errors", &errors);
            session.flash("_old_input", &input);
            (StatusCode::FOUND, [(header::LOCATION, ctx.back.clone())]).into_response()
        }
        _ => (StatusCode::UNPROCESSABLE_ENTITY, axum::Json(json!({ "message": summary, "errors": errors })))
            .into_response(),
    }
}

fn error_page(code: StatusCode, message: &str) -> String {
    let message = escape(message);
    format!(
        "<!doctype html><meta charset=utf-8><title>{message}</title>\
         <body style=\"font-family:system-ui,sans-serif;display:grid;place-items:center;height:90vh;color:#555\">\
         <p style=\"font-size:18px\">{} &nbsp;|&nbsp; {message}</p>",
        code.as_u16()
    )
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
