//! What every app gets for production: security headers, compression, asset caching, a health check, and a 500
//! (not a dropped connection) when a handler panics.

use rustvel::prelude::*;

fn web() {
    route::get("/", || async { "x".repeat(4096) });
    route::get("/framed", || async {
        let mut res = axum::response::IntoResponse::into_response("ok");
        res.headers_mut().insert("x-frame-options", "DENY".parse().unwrap());
        res
    });
    route::get("/boom", || async {
        if true {
            panic!("kaboom");
        }
        "never"
    });
}

#[tokio::test]
async fn production_defaults() {
    // a public folder with a built (fingerprinted) asset and a plain one
    let base = std::env::temp_dir().join(format!("rustvel-production-{}", std::process::id()));
    std::fs::create_dir_all(base.join("public/build/assets")).unwrap();
    std::fs::write(base.join("public/build/assets/app-3f9a1c.js"), "console.log(1)").unwrap();
    std::fs::write(base.join("public/robots.txt"), "User-agent: *").unwrap();
    std::env::set_var("RUSTVEL_BASE", &base);

    rustvel::core::config::set(rustvel::core::Config::from_sections([(
        "app",
        "env = \"production\"\nurl = \"https://example.com\"",
    )]));
    let mut app = TestClient::new(App::bare().routes(web));

    // security headers, and HSTS in production over HTTPS
    let res = app.get("/").await.assert_ok();
    assert_eq!(res.headers["x-content-type-options"], "nosniff");
    assert_eq!(res.headers["x-frame-options"], "SAMEORIGIN");
    assert_eq!(res.headers["referrer-policy"], "strict-origin-when-cross-origin");
    assert_eq!(res.headers["strict-transport-security"], "max-age=31536000");
    // a handler's own header wins
    assert_eq!(app.get("/framed").await.headers["x-frame-options"], "DENY");

    // compressed when the browser asks
    let res = app.request("GET", "/", &[("accept-encoding", "gzip")]).await;
    assert_eq!(res.headers["content-encoding"], "gzip");
    let res = app.request("GET", "/", &[("accept-encoding", "br")]).await;
    assert_eq!(res.headers["content-encoding"], "br");

    // a panic is a 500, and the app keeps serving
    app.get("/boom").await.assert_status(500);
    app.get("/").await.assert_ok();

    // health check: no database configured
    let up = app.get("/up").await.assert_ok();
    assert_eq!(up.json(), serde_json::json!({ "status": "ok", "database": "none" }));
    assert_eq!(up.headers["cache-control"], "no-store");

    // built assets cached for a year, other files briefly, pages not at all
    let js = app.get("/build/assets/app-3f9a1c.js").await.assert_ok();
    assert_eq!(js.headers["cache-control"], "public, max-age=31536000, immutable");
    let txt = app.get("/robots.txt").await.assert_ok();
    assert_eq!(txt.headers["cache-control"], "public, max-age=3600, must-revalidate");
    assert!(app.get("/").await.headers.get("cache-control").is_none());
    app.get("/nope.js").await.assert_not_found();

    // all of it can be turned off
    rustvel::core::config::set(rustvel::core::Config::from_sections([(
        "app",
        "security_headers = false\ncompression = false",
    )]));
    let mut plain = TestClient::new(App::bare().routes(web));
    let res = plain.request("GET", "/", &[("accept-encoding", "gzip")]).await;
    assert!(res.headers.get("x-frame-options").is_none() && res.headers.get("content-encoding").is_none());

    let _ = std::fs::remove_dir_all(base);
}
