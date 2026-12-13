//! Helpers that build a [`Result`] a handler can return as it is.

use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse};
use serde::Serialize;

use crate::cookie::Cookie;
use crate::{Response, Result};

pub fn json(value: impl Serialize) -> Result {
    Ok(axum::Json(value).into_response())
}

pub fn text(body: impl Into<String>) -> Result {
    Ok(body.into().into_response())
}

pub fn html(body: impl Into<String>) -> Result {
    Ok(Html(body.into()).into_response())
}

/// An empty response with just a status, such as 204.
pub fn status(code: u16) -> Result {
    let code = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
    Ok(code.into_response())
}

/// Sends the browser to `to` (302).
pub fn redirect(to: impl AsRef<str>) -> Result {
    Ok(redirect_response(to.as_ref()))
}

/// Sends the browser back where it came from, or to `/` when it didn't say.
pub fn back() -> Result {
    redirect(crate::context::current().map(|c| c.back).unwrap_or_else(|| "/".into()))
}

/// Chains onto a handler's result: `redirect(...).with("status", "Saved")`.
pub trait ResponseExt: Sized {
    /// Flashes a value to the session for the next request.
    fn with(self, key: &str, value: impl Serialize) -> Self;
    /// Flashes validation-style errors, for checks done by hand.
    fn with_errors(self, errors: &[(&str, &str)]) -> Self;
    fn with_cookie(self, cookie: Cookie) -> Self;
    fn with_header(self, name: &str, value: &str) -> Self;
    fn with_status(self, code: u16) -> Self;
}

impl ResponseExt for Result {
    fn with(self, key: &str, value: impl Serialize) -> Self {
        if self.is_ok() {
            crate::session::session().flash(key, value);
        }
        self
    }

    fn with_errors(self, errors: &[(&str, &str)]) -> Self {
        let mut all = rustvel_validate::Errors::default();
        for (field, message) in errors {
            all.add(field, *message);
        }
        self.with("errors", all)
    }

    fn with_cookie(self, cookie: Cookie) -> Self {
        self.with_header(header::SET_COOKIE.as_str(), &cookie.to_header())
    }

    fn with_header(self, name: &str, value: &str) -> Self {
        let mut res = self?;
        if let (Ok(name), Ok(value)) = (header::HeaderName::try_from(name), value.parse()) {
            res.headers_mut().append(name, value);
        }
        Ok(res)
    }

    fn with_status(self, code: u16) -> Self {
        let mut res = self?;
        *res.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
        Ok(res)
    }
}

fn redirect_response(to: &str) -> Response {
    // A redirect to another site must be asked for with a full URL; `//evil.example` is not a path.
    // Browsers read `\` as `/` and drop tabs and newlines, so `/\evil.example` and `/\t/evil.example` count too.
    let mut lead = to.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r'));
    let off_site = matches!((lead.next(), lead.next()), (Some('/' | '\\'), Some('/' | '\\')));
    let to = if off_site { "/" } else { to };
    (StatusCode::FOUND, [(header::LOCATION, to)]).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_sets_location() {
        let res = redirect("/posts/1").unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(res.headers()[header::LOCATION], "/posts/1");
    }

    #[test]
    fn redirect_refuses_protocol_relative_urls() {
        let res = redirect("//evil.example").unwrap();
        assert_eq!(res.headers()[header::LOCATION], "/");
        for to in ["/\\evil.example", "\\\\evil.example", "/\t/evil.example"] {
            assert_eq!(redirect(to).unwrap().headers()[header::LOCATION], "/", "{to:?}");
        }
        assert_eq!(redirect("/posts\\1").unwrap().headers()[header::LOCATION], "/posts\\1");
    }
}
