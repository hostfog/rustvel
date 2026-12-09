//! Sign in with X: PKCE, client credentials in the header, and profile fields under `data`.

use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use rustvel::prelude::*;
use serde_json::json;

async fn fake_x() -> String {
    let app = Router::new()
        .route(
            "/2/oauth2/token",
            post(|headers: HeaderMap, body: String| async move {
                let auth = headers["authorization"].to_str().unwrap().to_string();
                assert!(auth.starts_with("Basic "), "client id and secret go in the header");
                assert!(!body.contains("client_secret"), "{body}");
                let verifier = body.split('&').find_map(|p| p.strip_prefix("code_verifier=")).unwrap().to_string();
                Json(json!({ "access_token": format!("token-for-{verifier}") }))
            }),
        )
        .route(
            "/2/users/me",
            get(|| async { Json(json!({ "data": { "id": "42", "name": "Param", "username": "param", "profile_image_url": "https://p/x.png" } })) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn web() {
    route::get("/auth/x", || async { social::driver("x")?.redirect() });
    route::get("/auth/x/callback", |req: Request| async move {
        let user = social::driver("x")?.user(&req).await?;
        json(user)
    });
}

#[tokio::test]
async fn x_with_pkce() {
    let base = fake_x().await;
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        (
            "services",
            format!(
                "[x]\nclient_id = \"cid\"\nclient_secret = \"shh\"\nredirect = \"http://app.test/auth/x/callback\"\n\
                 token_url = \"{base}/2/oauth2/token\"\nuser_url = \"{base}/2/users/me\""
            )
            .as_str(),
        ),
    ]));
    let mut app = TestClient::new(App::bare().web(web));
    let res = app.get("/auth/x").await.assert_status(302);
    let location = res.location().to_string();
    assert!(location.starts_with("https://x.com/i/oauth2/authorize?"));
    assert!(location.contains("code_challenge_method=S256") && location.contains("code_challenge="));
    let state = location.split("state=").nth(1).unwrap().split('&').next().unwrap().to_string();
    let user = app.get(&format!("/auth/x/callback?code=c&state={state}")).await.assert_ok().json();
    assert_eq!((user["id"].as_str(), user["nickname"].as_str()), (Some("42"), Some("param")));
    assert_eq!(user["avatar"], "https://p/x.png");
    assert!(user["token"].as_str().unwrap().len() > 70, "the verifier went with the code");
}
