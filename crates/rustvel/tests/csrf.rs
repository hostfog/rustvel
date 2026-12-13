//! The XSRF-TOKEN cookie follows the session: after signing out (which starts a clean session) it holds the new
//! token, so a script can keep posting without reloading the page. (TestClient turns the check off, so this talks to the router itself.)

use axum::body::Body;
use axum::http::{header, Request};
use rustvel::prelude::*;
use tower::ServiceExt;

fn web() {
    route::get("/", || async { "home" });
    route::post("/sign-in", || async {
        let session = session();
        session.regenerate();
        session.put("_auth_id", 1);
        text("in")
    });
    route::post("/sign-out", || async {
        auth::logout();
        text("out")
    });
}

/// The value of one cookie from a response's Set-Cookie headers.
fn cookie(res: &axum::response::Response, name: &str) -> Option<String> {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|c| c.strip_prefix(&format!("{name}=")).map(|rest| rest.split(';').next().unwrap_or("").to_string()))
}

async fn send(
    router: &axum::Router,
    method: &str,
    path: &str,
    cookies: &str,
    token: Option<&str>,
) -> axum::response::Response {
    let mut req = Request::builder().method(method).uri(path).header(header::COOKIE, cookies);
    if let Some(token) = token {
        req = req.header("x-xsrf-token", token);
    }
    router.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap()
}

#[tokio::test]
async fn cookie_follows_the_session() {
    rustvel::core::config::set(rustvel::core::Config::from_sections([("session", "driver = \"memory\"")]));
    let router = App::bare().web(web).into_router();

    let first = send(&router, "GET", "/", "", None).await;
    let (mut xsrf, mut session_id) = (cookie(&first, "XSRF-TOKEN").unwrap(), String::new());
    for name in ["rustvel_session", "app_session", "session"] {
        if let Some(v) = cookie(&first, name) {
            session_id = format!("{name}={v}");
        }
    }
    if session_id.is_empty() {
        let raw =
            first.headers().get_all(header::SET_COOKIE).iter().filter_map(|v| v.to_str().ok()).collect::<Vec<_>>();
        session_id = raw
            .iter()
            .find(|c| c.contains("_session="))
            .map(|c| c.split(';').next().unwrap().to_string())
            .expect("a session cookie");
    }

    for path in ["/sign-in", "/sign-out", "/sign-in"] {
        let res = send(&router, "POST", path, &format!("XSRF-TOKEN={xsrf}; {session_id}"), Some(&xsrf)).await;
        assert_eq!(res.status(), 200, "{path} with the cookie's token");
        let fresh = cookie(&res, "XSRF-TOKEN").expect("the cookie is sent again");
        if path == "/sign-out" {
            assert_ne!(fresh, xsrf, "signing out starts a clean session, so the token changes");
        } else {
            assert_eq!(fresh, xsrf, "signing in keeps the session's token");
        }
        xsrf = fresh;
        if let Some(raw) = res
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|c| c.contains("_session="))
        {
            session_id = raw.split(';').next().unwrap().to_string();
        }
    }
    let stale =
        send(&router, "POST", "/sign-in", &format!("XSRF-TOKEN={xsrf}; {session_id}"), Some("not-the-token")).await;
    assert_eq!(stale.status(), 419);
}
