use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::{header, Request as HttpReq, StatusCode};
use axum::Router;
use rustvel::prelude::*;
use tower::ServiceExt;

#[derive(Deserialize, Validate)]
#[messages(title_required = "Give your post a title.")]
struct StorePost {
    #[validate("required|max:20")]
    title: String,
    #[validate("nullable|integer|min:1")]
    pages: Option<u32>,
}

async fn form() -> Result {
    let errors = errors();
    let status: Option<String> = session().get("status");
    html(format!(
        "token={} title_error={} old_title={} status={}",
        csrf_token(),
        errors.first("title").unwrap_or("-"),
        old("title").unwrap_or_default(),
        status.unwrap_or_default()
    ))
}

async fn store(req: Request) -> Result {
    let post: StorePost = req.validate().await?;
    redirect("/form").with("status", format!("Saved {} ({} pages)", post.title, post.pages.unwrap_or(0)))
}

async fn count() -> Result {
    let n: u32 = session().get("n").unwrap_or(0) + 1;
    session().put("n", n);
    text(n.to_string())
}

async fn api_store(req: Request) -> Result {
    let data = req.validate_with(&[("email", "required|email")]).await?;
    json(data)
}

async fn set_theme() -> Result {
    cookie::queue(Cookie::new("theme", "dark").forever());
    cookie::queue(Cookie::new("cart", "42").encrypted());
    text("ok")
}

async fn read_theme(req: Request) -> Result {
    text(format!("{} {}", req.cookie("theme").unwrap_or_default(), req.encrypted_cookie("cart").unwrap_or_default()))
}

fn web() {
    route::get("/form", form);
    route::post("/posts", store);
    route::get("/count", count);
    route::get("/theme", set_theme);
    route::get("/theme/read", read_theme);
}

fn api() {
    route::post("/subscribe", api_store);
}

fn app() -> Router {
    rustvel::core::config::set(rustvel::core::Config::from_sections([("session", "driver = \"memory\"")]));
    App::bare().web(web).api(api).into_router()
}

/// A tiny browser: keeps cookies between requests.
struct Browser {
    app: Router,
    cookies: BTreeMap<String, String>,
}

impl Browser {
    fn new() -> Self {
        Self { app: app(), cookies: BTreeMap::new() }
    }

    async fn send(
        &mut self,
        method: &str,
        uri: &str,
        form: Option<&str>,
        extra: &[(&str, &str)],
    ) -> (StatusCode, String, String) {
        let cookie = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
        let mut req =
            HttpReq::builder().method(method).uri(uri).header(header::COOKIE, cookie).header(header::REFERER, "/form");
        if form.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        }
        for (k, v) in extra {
            req = req.header(*k, *v);
        }
        let res =
            self.app.clone().oneshot(req.body(Body::from(form.unwrap_or("").to_string())).unwrap()).await.unwrap();
        for value in res.headers().get_all(header::SET_COOKIE) {
            let (pair, _) = value.to_str().unwrap().split_once(';').unwrap();
            let (k, v) = pair.split_once('=').unwrap();
            self.cookies.insert(k.to_string(), v.to_string());
        }
        let status = res.status();
        let location = res.headers().get(header::LOCATION).map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, location, String::from_utf8_lossy(&body).into_owned())
    }

    async fn get(&mut self, uri: &str) -> String {
        self.send("GET", uri, None, &[]).await.2
    }

    async fn token(&mut self) -> String {
        let page = self.get("/form").await;
        page.split_whitespace().next().unwrap().trim_start_matches("token=").to_string()
    }
}

#[tokio::test]
async fn session_keeps_values_between_requests() {
    let mut b = Browser::new();
    assert_eq!(b.get("/count").await, "1");
    assert_eq!(b.get("/count").await, "2");
    let mut other = Browser::new();
    assert_eq!(other.get("/count").await, "1", "a new visitor gets a new session");
}

#[tokio::test]
async fn csrf_blocks_posts_without_the_token() {
    let mut b = Browser::new();
    let (status, _, body) = b.send("POST", "/posts", Some("title=Hi"), &[]).await;
    assert_eq!(status.as_u16(), 419);
    assert!(body.contains("Page Expired"));

    let token = b.token().await;
    let (status, _, _) = b.send("POST", "/posts", Some(&format!("title=Hi&_token={token}")), &[]).await;
    assert_eq!(status, StatusCode::FOUND);
    let (status, _, _) = b.send("POST", "/posts", Some("title=Hi"), &[("x-csrf-token", &token)]).await;
    assert_eq!(status, StatusCode::FOUND);
}

#[tokio::test]
async fn validation_goes_back_with_errors_and_old_input() {
    let mut b = Browser::new();
    let token = b.token().await;
    let (status, location, _) =
        b.send("POST", "/posts", Some(&format!("title=&pages=0&_token={token}&password=x")), &[]).await;
    assert_eq!((status, location.as_str()), (StatusCode::FOUND, "/form"));

    let page = b.get("/form").await;
    assert!(page.contains("title_error=Give your post a title."), "{page}");

    let (_, _, _) =
        b.send("POST", "/posts", Some(&format!("title=This+title+is+far+too+long&_token={token}")), &[]).await;
    let page = b.get("/form").await;
    assert!(page.contains("title_error=The title field must not be greater than 20 characters."), "{page}");
    assert!(page.contains("old_title=This title is far too long"), "{page}");

    let page = b.get("/form").await;
    assert!(page.contains("title_error=- old_title= "), "flash data lasts one request: {page}");
}

#[tokio::test]
async fn flash_message_after_redirect() {
    let mut b = Browser::new();
    let token = b.token().await;
    let (status, location, _) =
        b.send("POST", "/posts", Some(&format!("title=Hello&pages=12&_token={token}")), &[]).await;
    assert_eq!((status, location.as_str()), (StatusCode::FOUND, "/form"));
    assert!(b.get("/form").await.ends_with("status=Saved Hello (12 pages)"));
    assert!(b.get("/form").await.ends_with("status="));
}

#[tokio::test]
async fn api_routes_answer_json_without_csrf() {
    let mut b = Browser::new();
    let (status, _, body) =
        b.send("POST", "/api/subscribe", Some("email=nope"), &[("accept", "application/json")]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["errors"]["email"][0], "The email field must be a valid email address.");

    let (status, _, body) = b.send("POST", "/api/subscribe", Some("email=a@b.co"), &[]).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, r#"{"email":"a@b.co"}"#));
    assert!(!b.cookies.contains_key("rustvel_session"), "API routes don't start sessions");
}

#[tokio::test]
async fn cookies_plain_and_encrypted() {
    let mut b = Browser::new();
    b.get("/theme").await;
    assert_eq!(b.cookies["theme"], "dark");
    assert_ne!(b.cookies["cart"], "42", "encrypted on the wire");
    assert_eq!(b.get("/theme/read").await, "dark 42");
}

#[tokio::test]
async fn json_errors_for_api_clients() {
    let mut b = Browser::new();
    let (status, _, body) = b.send("GET", "/missing", None, &[("accept", "application/json")]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, r#"{"message":"Not Found"}"#);
}
