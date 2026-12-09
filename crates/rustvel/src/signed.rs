//! Signed URLs: links that prove the app made them and, optionally, stop working after a while.
//!
//! ```ignore
//! let link = signed_route("unsubscribe", user.id, Some(7 * 24 * 3600));   // a week
//! route::get("/unsubscribe/{user}", unsubscribe).name("unsubscribe").middleware(signed);
//! ```

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rustvel_http::Error;
use rustvel_routing::url::RouteParams;

/// A named route's path with `expires` (unix time, when given) and a `signature` that covers both.
pub fn signed_route(name: &str, params: impl RouteParams, lifetime_seconds: Option<i64>) -> String {
    let path = rustvel_routing::url::route(name, params);
    sign(&path, lifetime_seconds)
}

/// Signs any path: `sign("/download/7", Some(300))`.
pub fn sign(path: &str, lifetime_seconds: Option<i64>) -> String {
    let unsigned = match lifetime_seconds {
        Some(secs) => {
            let joiner = if path.contains('?') { '&' } else { '?' };
            format!("{path}{joiner}expires={}", rustvel_core::time::unix() + secs)
        }
        None => path.to_string(),
    };
    let joiner = if unsigned.contains('?') { '&' } else { '?' };
    format!("{unsigned}{joiner}signature={}", rustvel_crypto::sign(unsigned.as_bytes()))
}

/// Whether a path with its query string carries a good signature and hasn't expired.
pub fn valid(path_and_query: &str) -> bool {
    let Some((unsigned, signature)) = path_and_query.rsplit_once("signature=") else { return false };
    let unsigned = unsigned.trim_end_matches(['&', '?']);
    if signature.contains('&') || !rustvel_crypto::verify(unsigned.as_bytes(), signature) {
        return false;
    }
    let expires =
        unsigned.split(['?', '&']).find_map(|p| p.strip_prefix("expires=")).map(|e| e.parse::<i64>().unwrap_or(0));
    expires.is_none_or(|e| e > rustvel_core::time::unix())
}

/// Middleware: 403 "Invalid signature." unless the URL was signed by this app and is still in date.
pub async fn signed(req: Request, next: Next) -> Response {
    let target = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_default();
    if !valid(&target) {
        return Error::new(403, "Invalid signature.").into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_and_checks() {
        let link = sign("/files/7", Some(60));
        assert!(valid(&link));
        assert!(!valid(&link.replace("/files/7", "/files/8")));
        assert!(!valid(&sign("/files/7", Some(-1))), "expired");
        assert!(valid(&sign("/files/7?x=1", None)));
        assert!(!valid("/files/7"));
    }
}
