//! CSRF protection for routes added with `App::web`.
//!
//! A POST, PUT, PATCH or DELETE must carry the session's token: a `_token` form field (`@csrf` in a view), or an
//! `X-CSRF-TOKEN` or `X-XSRF-TOKEN` header. JavaScript can read the token from the `XSRF-TOKEN` cookie.
//! Paths in `session.csrf_except` (a trailing `*` matches the rest) are left alone, for webhooks.

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::cookie::Cookie;
use crate::{context, Error};

static DISABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turns the check off for this process. `TestClient` does this.
pub fn disable() {
    DISABLED.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub async fn middleware(req: Request, next: Next) -> Response {
    let Some(session) = context::current().and_then(|c| c.session) else {
        return next.run(req).await;
    };
    let token = session.token();
    let unsafe_method = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);

    let checked = unsafe_method && !DISABLED.load(std::sync::atomic::Ordering::Relaxed);
    let req = if checked && !excepted(req.uri().path()) {
        let (parts, body) = req.into_parts();
        let header_token = ["x-csrf-token", "x-xsrf-token"]
            .iter()
            .find_map(|h| parts.headers.get(*h).and_then(|v| v.to_str().ok()).map(str::to_string));
        let content_type =
            parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let is_form = content_type.starts_with("application/x-www-form-urlencoded");
        let is_multipart = content_type.starts_with("multipart/form-data");

        let (sent, body) = match header_token {
            Some(t) => (Some(t), body),
            None if is_form || is_multipart => {
                let Ok(bytes) = axum::body::to_bytes(body, crate::request::body_limit()).await else {
                    return Error::status(413).into_response();
                };
                let fields = if is_multipart {
                    crate::upload::parse(bytes.clone(), &content_type).await.0
                } else {
                    serde_urlencoded::from_bytes::<Vec<(String, String)>>(&bytes).unwrap_or_default()
                };
                let field = fields.into_iter().find(|(k, _)| k == "_token").map(|(_, v)| v);
                (field, Body::from(bytes))
            }
            None => (None, body),
        };
        if !sent.is_some_and(|s| rustvel_crypto::equals(&s, &token)) {
            return Error::new(419, "Page Expired").into_response();
        }
        Request::from_parts(parts, body)
    } else {
        req
    };

    let mut res = next.run(req).await;
    // Signing in or out changes the session's token during the request, so the cookie is set from what it is now.
    let cookie = Cookie::new("XSRF-TOKEN", session.token()).minutes(120).readable_by_scripts();
    if let Ok(v) = cookie.to_header().parse() {
        res.headers_mut().append(header::SET_COOKIE, v);
    }
    res
}

fn excepted(path: &str) -> bool {
    let except: Vec<String> = rustvel_core::config::get_or("session.csrf_except", Vec::new());
    except.iter().any(|p| match p.strip_suffix('*') {
        Some(prefix) => path.starts_with(prefix),
        None => path == p,
    })
}
