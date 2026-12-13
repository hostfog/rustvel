use rustvel::prelude::*;

/// Lets a request through only with `Authorization: Bearer <app.api_token>`.
pub async fn api_token(req: HttpRequest, next: Next) -> Result {
    let token = config::<String>("app.api_token");
    let sent = req.headers().get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if token.is_empty() || sent != format!("Bearer {token}") {
        abort!(401, "A valid API token is needed");
    }
    Ok(next.run(req).await)
}

/// Stops browsers and proxies keeping API answers.
pub async fn no_cache(req: HttpRequest, next: Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut().insert("cache-control", "no-store".parse().unwrap());
    res
}
