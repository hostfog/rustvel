//! Feature tests run against a fresh in-memory database, talking to the JSON the React app uses.

use rustvel::prelude::*;

/// The database, config and mail are global, so the tests take turns.
static SERIAL: rustvel::tokio::sync::Mutex<()> = rustvel::tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn sign_up_tokens_and_sign_out() {
    let _turn = SERIAL.lock().await;
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("hashing", "rounds = 4"),
    ]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&__CRATE__::database::migrations::all()).await.unwrap();
    let mut app = TestClient::new(__CRATE__::app());

    // every page of the app is the same shell; an unknown path is a 404
    for page in ["/", "/login", "/dashboard"] {
        app.get(page).await.assert_ok().assert_see(r#"<div id="app"></div>"#);
    }
    app.get("/nothing-here").await.assert_not_found();

    app.get("/auth/me").await.assert_ok().assert_json("user", json_value!(null));
    let form = json_value!({ "name": "Ann", "email": "ann@example.com", "password": "password1", "password_confirmation": "other" });
    app.json("POST", "/auth/register", &form).await.assert_invalid(&["password"]);
    let form = json_value!({ "name": "Ann", "email": "ann@example.com", "password": "password1", "password_confirmation": "password1" });
    app.json("POST", "/auth/register", &form).await.assert_ok().assert_json("user.email", json_value!("ann@example.com")).assert_dont_see("password");
    app.get("/auth/me").await.assert_ok().assert_json("user.name", json_value!("Ann"));

    app.json("POST", "/data/tokens", &json_value!({ "name": "CI" })).await.assert_ok();
    let list = app.get("/data/tokens").await.assert_ok().json();
    assert_eq!(list["data"][0]["name"], "CI");
    let id = list["data"][0]["id"].as_i64().unwrap();
    app.json("DELETE", &format!("/data/tokens/{id}"), &json_value!(null)).await.assert_ok();
    assert_eq!(app.get("/data/tokens").await.json()["data"].as_array().unwrap().len(), 0);

    app.json("POST", "/auth/logout", &json_value!(null)).await.assert_ok();
    app.get("/auth/me").await.assert_json("user", json_value!(null));
    app.get("/data/tokens").await.assert_status(401);
    app.json("POST", "/auth/login", &json_value!({ "email": "ann@example.com", "password": "wrong" })).await.assert_invalid(&["email"]);
    app.json("POST", "/auth/login", &json_value!({ "email": "ann@example.com", "password": "password1" })).await.assert_ok();
}
