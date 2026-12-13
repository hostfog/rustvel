//! CORS: which other sites' JavaScript may call this app.
//!
//! `config/cors.toml` (these are the defaults):
//!
//! ```toml
//! paths = ["/api/*"]
//! allowed_origins = ["*"]           # or ["https://app.example.com"]; "*.example.com" matches subdomains
//! allowed_methods = ["*"]
//! allowed_headers = ["*"]
//! exposed_headers = []
//! max_age = 0                       # seconds a browser may cache a preflight answer
//! supports_credentials = false      # true to allow cookies; then origins can't be "*"
//! ```

use axum::extract::Request;
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

fn list(key: &str, default: &[&str]) -> Vec<String> {
    rustvel_core::config::get(&format!("cors.{key}")).unwrap_or_else(|| default.iter().map(|s| s.to_string()).collect())
}

fn matches(pattern: &str, value: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => value.starts_with(prefix),
        None => match pattern.strip_prefix("*.") {
            Some(domain) => value.ends_with(&format!(".{domain}")) || value.ends_with(&format!("//{domain}")),
            None => pattern == value,
        },
    }
}

fn allowed_origin(origin: &str) -> Option<String> {
    let origins = list("allowed_origins", &["*"]);
    let credentials = rustvel_core::config::get_or("cors.supports_credentials", false);
    if origins.iter().any(|o| o == "*") {
        if !credentials {
            return Some("*".into());
        }
        // Echoing any origin with credentials would let every site read signed-in answers: "*" matches nothing here.
        static WARNED: std::sync::Once = std::sync::Once::new();
        WARNED.call_once(|| {
            tracing::warn!("cors: allowed_origins \"*\" is ignored while supports_credentials = true; list the sites")
        });
    }
    origins.iter().any(|o| o != "*" && matches(o, origin)).then(|| origin.to_string())
}

pub(crate) async fn middleware(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()).map(str::to_string) else {
        return next.run(req).await;
    };
    if !list("paths", &["/api/*"]).iter().any(|p| matches(p, &path)) {
        return next.run(req).await;
    }
    let Some(allow) = allowed_origin(&origin) else {
        // Not an allowed site: answer without CORS headers, so the browser blocks the read.
        return next.run(req).await;
    };
    let credentials = rustvel_core::config::get_or("cors.supports_credentials", false);
    let preflight =
        req.method() == Method::OPTIONS && req.headers().contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);

    let mut res = if preflight {
        let methods = list("allowed_methods", &["*"]);
        let wanted_method = req.headers().get(header::ACCESS_CONTROL_REQUEST_METHOD).cloned();
        let wanted_headers = req.headers().get(header::ACCESS_CONTROL_REQUEST_HEADERS).cloned();
        let mut res = StatusCode::NO_CONTENT.into_response();
        let h = res.headers_mut();
        let methods = if methods.iter().any(|m| m == "*") {
            wanted_method.unwrap_or(HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE"))
        } else {
            HeaderValue::from_str(&methods.join(", ")).unwrap_or(HeaderValue::from_static("GET"))
        };
        h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, methods);
        let headers = list("allowed_headers", &["*"]);
        let headers = if headers.iter().any(|x| x == "*") {
            wanted_headers
        } else {
            HeaderValue::from_str(&headers.join(", ")).ok()
        };
        if let Some(headers) = headers {
            h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, headers);
        }
        let max_age: u64 = rustvel_core::config::get_or("cors.max_age", 0);
        if max_age > 0 {
            h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from(max_age));
        }
        res
    } else {
        next.run(req).await
    };

    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&allow) {
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
    }
    if allow != "*" {
        h.append(header::VARY, HeaderValue::from_static("Origin"));
    }
    if credentials {
        h.insert(header::ACCESS_CONTROL_ALLOW_CREDENTIALS, HeaderValue::from_static("true"));
    }
    let exposed = list("exposed_headers", &[]);
    if !exposed.is_empty() {
        if let Ok(v) = HeaderValue::from_str(&exposed.join(", ")) {
            h.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, v);
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn patterns() {
        assert!(matches("/api/*", "/api/users"));
        assert!(!matches("/api/*", "/admin"));
        assert!(matches("*.example.com", "https://app.example.com"));
        assert!(!matches("*.example.com", "https://example.com.evil.net"));
        assert!(matches("https://app.example.com", "https://app.example.com"));
    }
}
