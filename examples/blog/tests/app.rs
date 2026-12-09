//! Feature tests run against a fresh in-memory database.

use rustvel::prelude::*;

async fn client() -> TestClient {
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("mail", "mailer = \"array\""),
        ("hashing", "rounds = 4"),
    ]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&blog::database::migrations::all()).await.unwrap();
    TestClient::new(blog::app())
}

/// The path of the link in the last mail.
fn link_in_last_mail() -> String {
    let text = mail::sent().iter().rev().filter_map(|m| m.text.clone()).find(|t| t.contains("/email/verify/")).unwrap();
    let start = text.find("/email/verify/").unwrap();
    text[start..].split_whitespace().next().unwrap().to_string()
}

#[tokio::test]
async fn register_verify_sign_out_and_back_in() {
    let mut app = client().await;
    app.get("/").await.assert_ok().assert_see("Sign in");
    app.get("/dashboard").await.assert_redirect("/login");

    let form = [
        ("name", "Ann"),
        ("email", "ann@example.com"),
        ("password", "password1"),
        ("password_confirmation", "password1"),
    ];
    app.post("/register", &form).await.assert_redirect("/dashboard");
    app.get("/dashboard").await.assert_redirect("/email/verify");
    app.get(&link_in_last_mail()).await.assert_redirect("/dashboard");
    app.get("/dashboard").await.assert_ok().assert_see("Welcome, Ann").assert_see("Your email address is verified.");

    app.post("/logout", &[]).await.assert_redirect("/");
    app.post("/register", &form).await;
    app.get("/register").await.assert_see("The email has already been taken.");
    app.post("/login", &[("email", "ann@example.com"), ("password", "wrong")]).await.assert_redirect("/");
    app.get("/login").await.assert_see("These credentials do not match our records.");
    app.post("/login", &[("email", "ann@example.com"), ("password", "password1"), ("remember", "on")])
        .await
        .assert_redirect("/dashboard");

    let res = app
        .json(
            "POST",
            "/api/tokens",
            &json_value!({"email": "ann@example.com", "password": "password1", "device": "test"}),
        )
        .await;
    let token = res.assert_ok().json()["token"].as_str().unwrap().to_string();
    let mut api = app.with_header("authorization", &format!("Bearer {token}"));
    api.json("GET", "/api/user", &json_value!({}))
        .await
        .assert_ok()
        .assert_json("data.email", json_value!("ann@example.com"))
        .assert_dont_see("password");
    api.json("POST", "/api/tokens", &json_value!({"email": "nobody@example.com", "password": "x", "device": "t"}))
        .await
        .assert_invalid(&["email"]);
}
