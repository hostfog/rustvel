//! Feature tests run against a fresh in-memory database.

use rustvel::prelude::*;

async fn client() -> TestClient {
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("mail", "mailer = \"array\""),
        ("hashing", "rounds = 4"),
    ]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&__CRATE__::database::migrations::all()).await.unwrap();
    TestClient::new(__CRATE__::app())
}

#[tokio::test]
async fn register_sign_in_use_the_token_and_sign_out() {
    let mut app = client().await;
    app.get("/").await.assert_ok().assert_json("status", json_value!("ok"));

    let form = json_value!({
        "name": "Ann", "email": "ann@example.com", "password": "password1", "password_confirmation": "password1"
    });
    let res = app.json("POST", "/api/register", &form).await;
    let token = res.assert_ok().json()["token"].as_str().unwrap().to_string();
    assert!(mail::sent().iter().any(|m| m.text.as_deref().is_some_and(|t| t.contains("Thanks for joining"))));

    app.json("GET", "/api/user", &json_value!({})).await.assert_status(401);
    let mut api = app.with_header("authorization", &format!("Bearer {token}"));
    api.json("GET", "/api/user", &json_value!({}))
        .await
        .assert_ok()
        .assert_json("data.email", json_value!("ann@example.com"))
        .assert_dont_see("password");

    api.json("POST", "/api/register", &form).await.assert_invalid(&["email"]);
    let wrong = json_value!({ "email": "ann@example.com", "password": "nope", "device": "phone" });
    api.json("POST", "/api/tokens", &wrong).await.assert_invalid(&["email"]);
    let right = json_value!({ "email": "ann@example.com", "password": "password1", "device": "phone" });
    api.json("POST", "/api/tokens", &right).await.assert_ok();

    api.json("POST", "/api/logout", &json_value!({})).await.assert_ok();
    api.json("GET", "/api/user", &json_value!({})).await.assert_status(401);
}
