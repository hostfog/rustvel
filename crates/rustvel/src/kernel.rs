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

/// Headers that close off common attacks, on every response that doesn't set its own: no MIME sniffing, no
/// framing by other sites, no full URLs leaked in `Referer`. In production over HTTPS, browsers are also told to
/// keep using HTTPS (HSTS). Turn it all off with `app.security_headers = false`.
pub(crate) async fn security_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    if !rustvel_core::config::get_or("app.security_headers", true) {
        return res;
    }
    let headers = res.headers_mut();
    let defaults = [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
        (header::REFERRER_POLICY, "strict-origin-when-cross-origin"),
    ];
    for (name, value) in defaults {
        if !headers.contains_key(&name) {
            headers.insert(name, header::HeaderValue::from_static(value));
        }
    }
    let production = rustvel_core::config::get_or("app.env", "production".to_string()) == "production";
    let https = rustvel_core::config::get_or("app.url", String::new()).starts_with("https://");
    if production && https && !headers.contains_key(header::STRICT_TRANSPORT_SECURITY) {
        headers.insert(header::STRICT_TRANSPORT_SECURITY, header::HeaderValue::from_static("max-age=31536000"));
    }
    res
}

/// Vite names built files by their contents (`/build/assets/app-3f9a1c.js`), so a browser may keep them for a year:
/// a new build has new names. Everything else in `public/` gets a short cache that's checked again.
pub(crate) async fn cache_assets(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let mut res = next.run(req).await;
    if !res.status().is_success() || res.headers().contains_key(header::CACHE_CONTROL) {
        return res;
    }
    let value = if path.starts_with("/build/assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=3600, must-revalidate"
    };
    res.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static(value));
    res
}

/// `GET /up`: 200 while the app can answer, and can reach its database when it has one; 503 otherwise. For load
/// balancers, uptime monitors and deploy scripts.
pub(crate) async fn health() -> Response {
    let database = if rustvel_core::config::get::<String>("database.url").is_some_and(|u| !u.is_empty()) {
        match rustvel_db::select("SELECT 1", &[]).await {
            Ok(_) => "ok",
            Err(err) => {
                tracing::error!("health check: database: {err}");
                "down"
            }
        }
    } else {
        "none"
    };
    let status = if database == "down" { 503 } else { 200 };
    let body = serde_json::json!({ "status": if status == 200 { "ok" } else { "down" }, "database": database });
    let mut res = axum::Json(body).into_response();
    *res.status_mut() = axum::http::StatusCode::from_u16(status).unwrap_or(axum::http::StatusCode::OK);
    res.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    res
}

/// What a panicking handler answers: a plain 500, with the panic logged (and shown only in debug mode).
pub(crate) fn panicked(err: Box<dyn std::any::Any + Send + 'static>) -> Response {
    let message = err
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "a handler panicked".into());
    tracing::error!("panic while handling a request: {message}");
    Error::Internal(message.into()).into_response()
}
