//! What runs around every request, before routing: method spoofing and the request log.

use std::time::Instant;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rustvel_http::Error;

/// HTML forms can only send GET and POST, so a POST may ask to be treated as PUT, PATCH or DELETE with a
/// `_method` form field (or the `X-HTTP-Method-Override` header).
pub(crate) async fn spoof_method(req: Request, next: Next) -> Response {
    if req.method() != Method::POST {
        return next.run(req).await;
    }
    let (mut parts, body) = req.into_parts();

    let mut wanted = parts.headers.get("x-http-method-override").and_then(|v| v.to_str().ok()).map(str::to_string);
    let content_type = parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let is_form = content_type.starts_with("application/x-www-form-urlencoded");
    let is_multipart = content_type.starts_with("multipart/form-data");

    let body = if is_form || is_multipart {
        let limit = rustvel_core::config::get_or("app.body_limit", 10 * 1024 * 1024);
        let Ok(bytes) = axum::body::to_bytes(body, limit).await else {
            return Error::status(413).into_response();
        };
        if wanted.is_none() {
            let fields = if is_multipart {
                rustvel_http::upload::parse(bytes.clone(), &content_type).await.0
            } else {
                serde_urlencoded::from_bytes::<Vec<(String, String)>>(&bytes).unwrap_or_default()
            };
            wanted = fields.into_iter().find(|(k, _)| k == "_method").map(|(_, v)| v);
        }
        Body::from(bytes)
    } else {
        body
    };

    if let Some(method) = wanted.map(|m| m.to_ascii_uppercase()) {
        if let m @ ("PUT" | "PATCH" | "DELETE") = method.as_str() {
            parts.method = Method::from_bytes(m.as_bytes()).expect("valid method");
        }
    }
    next.run(Request::from_parts(parts, body)).await
}

/// Logs one line per request: method, path, status and time taken.
pub(crate) async fn log_request(req: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let res = next.run(req).await;
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    tracing::info!("{method} {path} {} {ms:.1}ms", res.status().as_u16());
    res
}

pub(crate) async fn not_found() -> Error {
    Error::status(404)
}
