//! Feature tests run against a fresh in-memory database. Pages are checked as Inertia pages: which component, with
//! which props.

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

/// The path of the link in the last mail.
fn link_in_last_mail() -> String {
    let text = mail::sent().iter().rev().filter_map(|m| m.text.clone()).find(|t| t.contains("/email/verify/")).unwrap();
    let start = text.find("/email/verify/").unwrap();
    text[start..].split_whitespace().next().unwrap().to_string()
}

#[tokio::test]
async fn register_verify_sign_out_and_back_in() {
    let mut app = client().await;
    app.get("/").await.assert_ok().assert_inertia("Welcome").assert_prop("auth.user", json_value!(null));
    app.get("/dashboard").await.assert_redirect("/login");

    // From here on, visits are made the way the React app makes them.
    let mut app = app.with_header("x-inertia", "true").with_header("x-inertia-version", &inertia::version());
    let form = [("name", "Ann"), ("email", "ann@example.com"), ("password", "password1"), ("password_confirmation", "password1")];
    app.post("/register", &form).await.assert_redirect("/dashboard");
    app.get("/dashboard").await.assert_redirect("/email/verify");
    app.get("/email/verify").await.assert_inertia("Auth/VerifyEmail");
    app.get(&link_in_last_mail()).await.assert_redirect("/dashboard");
    app.get("/dashboard")
        .await
        .assert_inertia("Dashboard")
        .assert_prop("user.name", json_value!("Ann"))
        .assert_prop("flash.status", json_value!("Your email address is verified."))
        .assert_dont_see("password");

    app.post("/logout", &[]).await.assert_redirect("/");
    app.post("/register", &form).await;
    app.get("/register").await.assert_prop("errors.email", json_value!("The email has already been taken."));
    app.post("/login", &[("email", "ann@example.com"), ("password", "wrong")]).await;
    app.get("/login").await.assert_prop("errors.email", json_value!("These credentials do not match our records."));
    app.post("/login", &[("email", "ann@example.com"), ("password", "password1")]).await.assert_redirect("/dashboard");
}
