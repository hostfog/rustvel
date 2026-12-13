//! Two-factor login with an authenticator app and recovery codes, and listing API tokens.

use rustvel::crypto::totp;
use rustvel::prelude::*;
use serde_json::json;

struct Users;

impl Migration for Users {
    fn name(&self) -> &'static str {
        "0001_users"
    }
    fn up(&self, s: &mut Schema) {
        s.create("users", |t| {
            t.id();
            t.string("email", 200);
            t.text("two_factor_secret").nullable();
            t.text("two_factor_recovery_codes").nullable();
            t.datetime("two_factor_confirmed_at").nullable();
        });
    }
    fn down(&self, _: &mut Schema) {}
}

async fn start() -> Result {
    two_factor::begin(1, false);
    text("pending")
}

async fn challenge(req: Request) -> Result {
    match two_factor::attempt(&req.input("code").unwrap_or_default()).await? {
        Some(id) => {
            auth::login_id(id);
            text("signed in")
        }
        None => Err(Error::new(422, "That code didn't work.")),
    }
}

async fn me() -> Result {
    text(format!("{:?}", auth::id()))
}

fn web() {
    route::get("/start", start);
    route::post("/challenge", challenge);
    route::get("/me", me);
}

#[tokio::test]
async fn two_factor_and_tokens() {
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("app", "name = \"Shop\""),
    ]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&[Box::new(Users), Box::new(auth::AuthTables)]).await.unwrap();
    DB::table("users").insert(json!({ "email": "ann@example.com" })).await.unwrap();

    assert!(!two_factor::enabled(1).await.unwrap());
    let setup = two_factor::enable(1).await.unwrap();
    assert!(setup.uri.starts_with("otpauth://totp/Shop:ann%40example.com?secret="), "{}", setup.uri);
    assert!(!two_factor::enabled(1).await.unwrap(), "off until confirmed");
    assert!(two_factor::confirm(1, "000000").await.unwrap().is_none());
    let now = rustvel::core::time::unix() as u64;
    let codes =
        two_factor::confirm(1, &totp::code_at(&setup.secret, now).unwrap()).await.unwrap().expect("recovery codes");
    assert_eq!(codes.len(), 8);
    assert!(two_factor::enabled(1).await.unwrap());
    let stored: String = DB::table("users").value("two_factor_secret").await.unwrap().unwrap().as_str().unwrap().into();
    assert_ne!(stored, setup.secret, "the secret is stored encrypted");

    // password was right: now the challenge
    let mut app = TestClient::new(App::bare().web(web));
    app.get("/start").await.assert_ok();
    app.post("/challenge", &[("code", "123456")]).await.assert_status(422);
    app.get("/me").await.assert_see("None");
    app.post("/challenge", &[("code", &totp::code_at(&setup.secret, now).unwrap())])
        .await
        .assert_ok()
        .assert_see("signed in");
    app.get("/me").await.assert_see("Some(1)");

    // the same app code can't be used a second time
    let mut replay = TestClient::new(App::bare().web(web));
    replay.get("/start").await;
    replay.post("/challenge", &[("code", &totp::code_at(&setup.secret, now).unwrap())]).await.assert_status(422);

    // a recovery code works once
    let mut other = TestClient::new(App::bare().web(web));
    other.get("/start").await;
    other.post("/challenge", &[("code", &codes[0])]).await.assert_ok();
    assert_eq!(two_factor::recovery_codes_left(1).await.unwrap(), 7);
    let mut again = TestClient::new(App::bare().web(web));
    again.get("/start").await;
    again.post("/challenge", &[("code", &codes[0])]).await.assert_status(422);

    let fresh = two_factor::regenerate_recovery_codes(1).await.unwrap();
    assert_eq!(fresh.len(), 8);
    two_factor::disable(1).await.unwrap();
    assert!(!two_factor::enabled(1).await.unwrap());

    // tokens: listed without secrets, revoked only by their owner
    let token = auth::create_token(1, "CI").await.unwrap();
    auth::create_token(2, "someone else's").await.unwrap();
    let list = auth::tokens(1).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["name"], "CI");
    assert!(!list[0].to_string().contains(token.split('|').nth(1).unwrap()));
    assert_eq!(auth::revoke_token(1, 2).await.unwrap(), 0, "not theirs");
    assert_eq!(auth::revoke_token(1, list[0]["id"].as_i64().unwrap()).await.unwrap(), 1);
}
