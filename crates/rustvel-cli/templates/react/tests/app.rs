//! Feature tests run against a fresh in-memory database. Pages are checked as Inertia pages: which component, with
//! which props.

use rustvel::crypto::totp;
use rustvel::prelude::*;

/// The database, config and mail are global, so the tests take turns.
static SERIAL: rustvel::tokio::sync::Mutex<()> = rustvel::tokio::sync::Mutex::const_new(());
type Turn = rustvel::tokio::sync::MutexGuard<'static, ()>;

async fn client() -> (TestClient, Turn) {
    let turn = SERIAL.lock().await;
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("mail", "mailer = \"array\""),
        ("hashing", "rounds = 4"),
    ]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&__CRATE__::database::migrations::all()).await.unwrap();
    mail::clear_sent();
    (TestClient::new(__CRATE__::app()), turn)
}

/// The path of the link in the last mail.
fn link_in_last_mail() -> String {
    let text = mail::sent().iter().rev().filter_map(|m| m.text.clone()).find(|t| t.contains("/email/verify/")).unwrap();
    let start = text.find("/email/verify/").unwrap();
    text[start..].split_whitespace().next().unwrap().to_string()
}

const FORM: [(&str, &str); 4] =
    [("name", "Ann"), ("email", "ann@example.com"), ("password", "password1"), ("password_confirmation", "password1")];

/// Registers Ann, confirms her email and returns a client that makes requests the way the React app does.
async fn signed_in() -> (TestClient, Turn) {
    let (mut app, turn) = client().await;
    app.post("/register", &FORM).await.assert_redirect("/dashboard");
    app.get(&link_in_last_mail()).await.assert_redirect("/dashboard");
    (app.with_header("x-inertia", "true").with_header("x-inertia-version", &inertia::version()), turn)
}

#[tokio::test]
async fn register_verify_sign_out_and_back_in() {
    let (mut app, _turn) = client().await;
    app.get("/").await.assert_ok().assert_inertia("Welcome").assert_prop("auth.user", json_value!(null));
    app.get("/dashboard").await.assert_redirect("/login");

    // From here on, visits are made the way the React app makes them.
    let mut app = app.with_header("x-inertia", "true").with_header("x-inertia-version", &inertia::version());
    app.post("/register", &FORM).await.assert_redirect("/dashboard");
    app.get("/dashboard").await.assert_redirect("/email/verify");
    app.get("/email/verify").await.assert_inertia("Auth/VerifyEmail");
    app.get(&link_in_last_mail()).await.assert_redirect("/dashboard");
    app.get("/dashboard")
        .await
        .assert_inertia("Dashboard")
        .assert_prop("user.name", json_value!("Ann"))
        .assert_prop("stats.verified", json_value!(true))
        .assert_prop("flash.status", json_value!("Your email address is verified."))
        .assert_dont_see("password");

    app.post("/logout", &[]).await.assert_redirect("/");
    app.post("/register", &FORM).await;
    app.get("/register").await.assert_prop("errors.email", json_value!("The email has already been taken."));
    app.post("/login", &[("email", "ann@example.com"), ("password", "wrong")]).await;
    app.get("/login").await.assert_prop("errors.email", json_value!("These credentials do not match our records."));
    app.post("/login", &[("email", "ann@example.com"), ("password", "password1")]).await.assert_redirect("/dashboard");
}

#[tokio::test]
async fn profile_and_password() {
    let (mut app, _turn) = signed_in().await;
    app.get("/account/profile").await.assert_inertia("Account/Profile").assert_prop("user.email", json_value!("ann@example.com"));

    app.put("/account/profile", &[("name", "Ann Lee"), ("email", "ann@example.com")]).await.assert_redirect("/account/profile");
    assert_database_has("users", json_value!({ "name": "Ann Lee" })).await;

    // a new address has to be confirmed again
    app.put("/account/profile", &[("name", "Ann Lee"), ("email", "ann.lee@example.com")]).await.assert_redirect("/email/verify");
    mail::assert_sent_to("ann.lee@example.com");
    app.get(&link_in_last_mail()).await.assert_redirect("/dashboard");

    app.put("/account/password", &[("current_password", "nope"), ("password", "newpassword1"), ("password_confirmation", "newpassword1")]).await;
    app.get("/account/security").await.assert_prop("errors.current_password", json_value!("The password is incorrect."));
    app.put("/account/password", &[("current_password", "password1"), ("password", "newpassword1"), ("password_confirmation", "newpassword1")])
        .await
        .assert_redirect("/account/security");
    app.post("/logout", &[]).await;
    app.post("/login", &[("email", "ann.lee@example.com"), ("password", "newpassword1")]).await.assert_redirect("/dashboard");
}

#[tokio::test]
async fn two_factor_sign_in() {
    let (mut app, _turn) = signed_in().await;
    app.get("/account/security").await.assert_inertia("Account/Security").assert_prop("two_factor.enabled", json_value!(false));

    app.post("/account/two-factor", &[]).await;
    let page = app.get("/account/security").await.inertia_page();
    let secret = page["props"]["two_factor"]["setup"]["secret"].as_str().expect("a secret to scan").to_string();
    let now = rustvel::core::time::unix() as u64;

    app.post("/account/two-factor/confirm", &[("code", "000000")]).await;
    app.get("/account/security").await.assert_prop("errors.code", json_value!("That code didn't work."));
    app.post("/account/two-factor/confirm", &[("code", &totp::code_at(&secret, now).unwrap())]).await;
    let page = app.get("/account/security").await.assert_prop("two_factor.enabled", json_value!(true)).inertia_page();
    let codes = page["props"]["recovery_codes"].as_array().unwrap().clone();
    assert_eq!(codes.len(), 8, "the recovery codes are shown once");

    // the next sign in asks for a code
    app.post("/logout", &[]).await;
    app.post("/login", &[("email", "ann@example.com"), ("password", "password1")]).await.assert_redirect("/two-factor-challenge");
    app.get("/dashboard").await.assert_redirect("/login");
    app.get("/two-factor-challenge").await.assert_inertia("Auth/TwoFactorChallenge");
    app.post("/two-factor-challenge", &[("code", "123456")]).await;
    app.get("/two-factor-challenge").await.assert_prop("errors.code", json_value!("That code didn't work."));
    app.post("/two-factor-challenge", &[("code", codes[0].as_str().unwrap())]).await.assert_redirect("/dashboard");
    app.get("/dashboard").await.assert_inertia("Dashboard").assert_prop("stats.two_factor", json_value!(true));

    // turning it off takes the password
    app.delete("/account/two-factor").await;
    app.get("/account/security").await.assert_prop("two_factor.enabled", json_value!(true));
}

#[tokio::test]
async fn api_tokens_and_the_users_table() {
    let (mut app, _turn) = signed_in().await;
    app.post("/account/tokens", &[("name", "CI")]).await;
    let page = app.get("/account/tokens").await.assert_inertia("Account/Tokens").inertia_page();
    let token = page["props"]["new_token"].as_str().expect("the new token, once").to_string();
    assert_eq!(app.get("/account/tokens").await.inertia_page()["props"]["new_token"], json_value!(null));

    let mut api = TestClient::new(__CRATE__::app()).with_header("authorization", &format!("Bearer {token}"));
    api.get("/api/user").await.assert_ok().assert_json("data.email", json_value!("ann@example.com")).assert_dont_see("password");
    let id = page["props"]["tokens"][0]["id"].as_i64().unwrap();
    app.delete(&format!("/account/tokens/{id}")).await;
    api.get("/api/user").await.assert_status(401);

    // the first account may see the users table, as JSON for the page
    app.get("/users").await.assert_inertia("Users/Index");
    let rows = app.get("/data/users?search=ann&sort=name&direction=desc").await.assert_ok().json();
    assert_eq!(rows["data"][0]["email"], "ann@example.com");
    assert_eq!(rows["meta"]["total"], 1);
    assert!(rows["data"][0].get("password").is_none());
}

#[tokio::test]
async fn billing_page_without_stripe() {
    let (mut app, _turn) = signed_in().await;
    app.get("/billing")
        .await
        .assert_inertia("Billing/Index")
        .assert_prop("configured", json_value!(false))
        .assert_prop("plans.0.available", json_value!(false));
    app.post("/billing/checkout", &[("plan", "team")]).await;
    app.get("/billing").await.assert_prop("flash.status", json_value!("Stripe isn't set up for that plan yet."));
}
