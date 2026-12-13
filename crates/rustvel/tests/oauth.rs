//! The OAuth 2 server: authorization codes (with and without PKCE), refresh tokens, client credentials, scopes.

use base64::Engine;
use rustvel::prelude::*;
use serde_json::json;
use sha2::Digest;

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
struct User {
    id: i64,
    email: String,
}

struct Users;

impl Migration for Users {
    fn name(&self) -> &'static str {
        "0001_users"
    }
    fn up(&self, s: &mut Schema) {
        s.create("users", |t| {
            t.id();
            t.string("email", 200);
        });
    }
    fn down(&self, _: &mut Schema) {}
}

fn api() {
    route::get("/me", || async {
        json(json!({ "user": auth::id(), "client": oauth::client_id(), "can_write": oauth::token_can("posts:write") }))
    })
    .middleware(oauth::guard())
    .middleware(oauth::needs("posts:read"));
}

fn web() {
    route::post("/login", || async {
        auth::login_id(1);
        auth::redirect_intended("/")
    });
}

fn boot() {
    oauth::scopes(&[("posts:read", "Read your posts"), ("posts:write", "Write posts for you")]);
}

fn form<'a>(pairs: &'a [(&'a str, String)]) -> Vec<(&'a str, &'a str)> {
    pairs.iter().map(|(k, v)| (*k, v.as_str())).collect()
}

fn query_param(url: &str, name: &str) -> String {
    url.split(['?', '&']).find_map(|p| p.strip_prefix(&format!("{name}="))).unwrap_or_default().to_string()
}

#[tokio::test]
async fn oauth_server() {
    rustvel::core::config::set(rustvel::core::Config::from_sections([("session", "driver = \"memory\"")]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&[Box::new(Users), Box::new(oauth::OAuthTables)]).await.unwrap();
    let ann = User::create(json!({ "email": "ann@example.com" })).await.unwrap();
    let (web_app, web_secret) = oauth::create_client("Web app", "https://client.test/cb", true, None).await.unwrap();
    let web_secret = web_secret.unwrap();
    let (mobile, none) = oauth::create_client("Phone app", "app://cb", false, None).await.unwrap();
    assert!(none.is_none());

    let app = || App::bare().web(web).api(api).boot(boot).oauth();
    let mut guest = TestClient::new(app());
    let authorize = format!("/oauth/authorize?response_type=code&client_id={web_app}&redirect_uri=https://client.test/cb&scope=posts:read&state=xyz");
    guest.get(&authorize).await.assert_redirect("/login");
    // signing in comes back to the approval page
    guest.post("/login", &[]).await.assert_redirect(&authorize);

    // the user approves; the code comes back with the state
    let mut browser = TestClient::new(app()).acting_as(&ann);
    let page = browser.get(&authorize).await.assert_ok().assert_see("Authorize Web app").assert_see("Read your posts");
    let request = request_id(&page.body);
    // a page for another client, loaded behind the user's back, doesn't change what they approve
    browser
        .get(&format!("/oauth/authorize?response_type=code&client_id={mobile}&redirect_uri=app://cb&code_challenge=x"))
        .await
        .assert_ok();
    browser.post("/oauth/authorize", &[]).await.assert_status(400);
    let res = browser.post("/oauth/authorize", &[("request", &request)]).await.assert_status(302);
    let back = res.location().to_string();
    assert!(back.starts_with("https://client.test/cb?code=") && back.ends_with("&state=xyz"), "{back}");
    let code = query_param(&back, "code");

    // the client trades it, once
    let mut server = TestClient::new(app());
    let trade = |code: &str| {
        vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", web_app.to_string()),
            ("client_secret", web_secret.clone()),
            ("redirect_uri", "https://client.test/cb".to_string()),
            ("code", code.to_string()),
        ]
    };
    let tokens = server.post("/oauth/token", &form(&trade(&code))).await.assert_ok().json();
    assert_eq!((tokens["token_type"].as_str(), tokens["scope"].as_str()), (Some("Bearer"), Some("posts:read")));
    server.post("/oauth/token", &form(&trade(&code))).await.assert_status(400);
    let mut wrong = trade("nope");
    wrong[2].1 = "wrong".into();
    server.post("/oauth/token", &form(&wrong)).await.assert_status(401);

    // the token works on the API, as Ann, with its scopes only
    let access = tokens["access_token"].as_str().unwrap().to_string();
    let mut api_client = TestClient::new(app()).with_header("authorization", &format!("Bearer {access}"));
    let me = api_client.get("/api/me").await.assert_ok().json();
    assert_eq!(
        (me["user"].as_i64(), me["client"].as_i64(), me["can_write"].as_bool()),
        (Some(ann.id), Some(web_app), Some(false))
    );
    TestClient::new(app()).get("/api/me").await.assert_status(401);

    // refresh: a new pair, and the old one stops working
    let refreshed = server
        .post(
            "/oauth/token",
            &[
                ("grant_type", "refresh_token"),
                ("client_id", &web_app.to_string()),
                ("client_secret", &web_secret),
                ("refresh_token", tokens["refresh_token"].as_str().unwrap()),
            ],
        )
        .await
        .assert_ok()
        .json();
    assert_ne!(refreshed["access_token"], tokens["access_token"]);
    api_client.get("/api/me").await.assert_status(401);

    // a public client needs PKCE
    let verifier = "a-long-random-verifier-string-for-the-test-1234567890";
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()));
    let base = format!(
        "/oauth/authorize?response_type=code&client_id={mobile}&redirect_uri=app://cb&scope=posts:read%20posts:write"
    );
    browser.get(&base).await.assert_status(400);
    let page = browser.get(&format!("{base}&code_challenge={challenge}&code_challenge_method=S256")).await.assert_ok();
    let code =
        query_param(browser.post("/oauth/authorize", &[("request", &request_id(&page.body))]).await.location(), "code");
    let pkce = |v: &str| {
        vec![
            ("grant_type", "authorization_code".to_string()),
            ("client_id", mobile.to_string()),
            ("redirect_uri", "app://cb".to_string()),
            ("code", code.clone()),
            ("code_verifier", v.to_string()),
        ]
    };
    server.post("/oauth/token", &form(&pkce("wrong-verifier"))).await.assert_status(400);
    let tokens = server.post("/oauth/token", &form(&pkce(verifier))).await.assert_ok().json();
    let mut phone = TestClient::new(app())
        .with_header("authorization", &format!("Bearer {}", tokens["access_token"].as_str().unwrap()));
    assert_eq!(phone.get("/api/me").await.assert_ok().json()["can_write"], true);

    // disconnecting the app stops its refresh token too
    oauth::revoke_client_for(ann.id, mobile).await.unwrap();
    phone.get("/api/me").await.assert_status(401);
    let refresh = [
        ("grant_type", "refresh_token".to_string()),
        ("client_id", mobile.to_string()),
        ("refresh_token", tokens["refresh_token"].as_str().unwrap().to_string()),
    ];
    server.post("/oauth/token", &form(&refresh)).await.assert_status(400);

    // denying sends the user back with an error
    let page = browser.get(&authorize).await;
    let res = browser.post("/oauth/authorize", &[("_method", "DELETE"), ("request", &request_id(&page.body))]).await;
    assert!(res.location().contains("error=access_denied"));

    // machine to machine: no user; scopes still apply
    let creds = server
        .post(
            "/oauth/token",
            &[
                ("grant_type", "client_credentials"),
                ("client_id", &web_app.to_string()),
                ("client_secret", &web_secret),
                ("scope", "posts:read"),
            ],
        )
        .await
        .assert_ok()
        .json();
    assert!(creds.get("refresh_token").is_none());
    let token = creds["access_token"].as_str().unwrap().to_string();
    let mut machine = TestClient::new(app()).with_header("authorization", &format!("Bearer {token}"));
    assert_eq!(machine.get("/api/me").await.assert_ok().json()["user"], serde_json::Value::Null);
    server
        .post("/oauth/token", &[("grant_type", "client_credentials"), ("client_id", &mobile.to_string())])
        .await
        .assert_status(400);

    // revoking
    server
        .post(
            "/oauth/revoke",
            &[("client_id", &web_app.to_string()), ("client_secret", &web_secret), ("token", &token)],
        )
        .await
        .assert_ok();
    machine.get("/api/me").await.assert_status(401);
}

/// The approval page's hidden `request` field.
fn request_id(body: &str) -> String {
    let start = body.find(r#"name="request" value=""#).expect("no request field") + r#"name="request" value=""#.len();
    body[start..].split('"').next().unwrap().to_string()
}
