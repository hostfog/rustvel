//! Feature tests: send requests to the app without a server.
//!
//! ```ignore
//! #[tokio::test]
//! async fn posts_page_lists_posts() {
//!     let mut app = TestClient::new(app());
//!     app.get("/posts").await.assert_ok().assert_see("Hello");
//!     app.post("/posts", &[("title", "")]).await.assert_redirect("/posts/create").assert_session_has_errors(&["title"]);
//! }
//! ```
//!
//! CSRF checks are off in a test client, and cookies (the session included) carry from one request to the next.
//!
//! ```ignore
//! mail::fake();
//! queue::fake();
//! event::fake();
//!
//! let mut app = TestClient::new(app()).acting_as(&user);
//! app.post("/orders", &[("item", "book")]).await.assert_redirect("/orders/1");
//!
//! assert_database_has("orders", json!({ "user_id": user.id, "item": "book" })).await;
//! mail::assert_sent_to(&user.email);
//! queue::assert_pushed::<ShipOrder>();
//! event::assert_dispatched::<OrderPlaced>();
//! ```

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::Router;
use serde_json::Value;
use tower::ServiceExt;

use crate::App;

pub struct TestClient {
    router: Router,
    cookies: BTreeMap<String, String>,
    headers: Vec<(String, String)>,
    acting_as: Option<i64>,
}

impl TestClient {
    pub fn new(app: App) -> Self {
        rustvel_http::csrf::disable();
        Self { router: app.into_router(), cookies: BTreeMap::new(), headers: Vec::new(), acting_as: None }
    }

    /// Sends every request from now on as this user, without signing in.
    pub fn acting_as<U: rustvel_db::Model>(mut self, user: &U) -> Self {
        self.acting_as = serde_json::to_value(user).ok().and_then(|u| u[U::KEY].as_i64());
        self
    }

    /// A cookie the app has set, as the browser holds it.
    pub fn cookie(&self, name: &str) -> Option<String> {
        self.cookies.get(name).cloned()
    }

    /// Sends this header with every request from now on.
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub async fn get(&mut self, uri: &str) -> TestResponse {
        self.send("GET", uri, None, None).await
    }

    pub async fn delete(&mut self, uri: &str) -> TestResponse {
        self.send("DELETE", uri, None, None).await
    }

    /// Posts a form.
    pub async fn post(&mut self, uri: &str, form: &[(&str, &str)]) -> TestResponse {
        self.send_form("POST", uri, form).await
    }

    pub async fn put(&mut self, uri: &str, form: &[(&str, &str)]) -> TestResponse {
        self.send_form("PUT", uri, form).await
    }

    pub async fn patch(&mut self, uri: &str, form: &[(&str, &str)]) -> TestResponse {
        self.send_form("PATCH", uri, form).await
    }

    /// Posts a `multipart/form-data` form with files: `(field, file name, content type, bytes)`.
    pub async fn upload(
        &mut self,
        uri: &str,
        fields: &[(&str, &str)],
        files: &[(&str, &str, &str, &[u8])],
    ) -> TestResponse {
        let boundary = "RustvelTestBoundary7MA4YWxkTrZu0gW";
        let mut body = Vec::new();
        for (name, value) in fields {
            body.extend(
                format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                    .as_bytes(),
            );
        }
        for (name, file, mime, bytes) in files {
            body.extend(
                format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{file}\"\r\nContent-Type: {mime}\r\n\r\n")
                    .as_bytes(),
            );
            body.extend_from_slice(bytes);
            body.extend(b"\r\n");
        }
        body.extend(format!("--{boundary}--\r\n").as_bytes());
        let content_type = format!("multipart/form-data; boundary={boundary}");
        self.send_bytes("POST", uri, Some((&content_type, body)), None).await
    }

    /// Sends JSON and asks for JSON back.
    pub async fn json(&mut self, method: &str, uri: &str, body: &Value) -> TestResponse {
        self.send(method, uri, Some(("application/json", body.to_string())), Some("application/json")).await
    }

    async fn send_form(&mut self, method: &str, uri: &str, form: &[(&str, &str)]) -> TestResponse {
        let body = serde_urlencoded::to_string(form).unwrap_or_default();
        self.send(method, uri, Some(("application/x-www-form-urlencoded", body)), None).await
    }

    async fn send(
        &mut self,
        method: &str,
        uri: &str,
        body: Option<(&str, String)>,
        accept: Option<&str>,
    ) -> TestResponse {
        self.send_bytes(method, uri, body.map(|(ct, b)| (ct, b.into_bytes())), accept).await
    }

    /// Sends any request, for what the helpers don't cover: an `OPTIONS` preflight, odd headers.
    pub async fn request(&mut self, method: &str, uri: &str, headers: &[(&str, &str)]) -> TestResponse {
        let saved = self.headers.clone();
        self.headers.extend(headers.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        let res = self.send_bytes(method, uri, None, None).await;
        self.headers = saved;
        res
    }

    async fn send_bytes(
        &mut self,
        method: &str,
        uri: &str,
        body: Option<(&str, Vec<u8>)>,
        accept: Option<&str>,
    ) -> TestResponse {
        let mut req = Request::builder().method(method).uri(uri);
        if !self.cookies.is_empty() {
            let jar = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ");
            req = req.header(header::COOKIE, jar);
        }
        for (k, v) in &self.headers {
            req = req.header(k, v);
        }
        if let Some(accept) = accept {
            req = req.header(header::ACCEPT, accept);
        }
        let (content_type, body) = body.unwrap_or(("", Vec::new()));
        if !content_type.is_empty() {
            req = req.header(header::CONTENT_TYPE, content_type);
        }
        let req = req.body(Body::from(body)).expect("a valid test request");
        let call = self.router.clone().oneshot(req);
        let res = match self.acting_as {
            Some(user) => crate::auth::acting_as(user, call).await,
            None => call.await,
        }
        .expect("the router never fails");

        for value in res.headers().get_all(header::SET_COOKIE) {
            let Some((pair, rest)) = value.to_str().ok().map(|v| v.split_once(';').unwrap_or((v, ""))) else {
                continue;
            };
            let Some((name, value)) = pair.split_once('=') else { continue };
            if rest.contains("Max-Age=0") {
                self.cookies.remove(name);
            } else {
                self.cookies.insert(name.to_string(), value.to_string());
            }
        }
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap_or_default();
        TestResponse { status, headers, body: String::from_utf8_lossy(&bytes).into_owned() }
    }
}

/// A response, with assertions that chain: `res.assert_ok().assert_see("Posts")`.
#[derive(Debug)]
pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: String,
}

impl TestResponse {
    #[track_caller]
    pub fn assert_status(self, code: u16) -> Self {
        assert_eq!(self.status.as_u16(), code, "unexpected status; body: {}", self.body);
        self
    }

    #[track_caller]
    pub fn assert_ok(self) -> Self {
        self.assert_status(200)
    }

    #[track_caller]
    pub fn assert_not_found(self) -> Self {
        self.assert_status(404)
    }

    #[track_caller]
    pub fn assert_redirect(self, to: &str) -> Self {
        assert!(self.status.is_redirection(), "expected a redirect, got {}", self.status);
        assert_eq!(self.location(), to);
        self
    }

    #[track_caller]
    pub fn assert_see(self, text: &str) -> Self {
        assert!(self.body.contains(text), "`{text}` isn't in the response: {}", self.body);
        self
    }

    #[track_caller]
    pub fn assert_dont_see(self, text: &str) -> Self {
        assert!(!self.body.contains(text), "`{text}` is in the response");
        self
    }

    /// Checks one value in a JSON response by a dotted path: `assert_json("data.0.title", json!("Hello"))`.
    #[track_caller]
    pub fn assert_json(self, path: &str, expected: Value) -> Self {
        let json = self.json();
        let mut current = &json;
        for part in path.split('.') {
            current = match current {
                Value::Array(items) => part.parse::<usize>().ok().and_then(|i| items.get(i)).unwrap_or(&Value::Null),
                other => other.get(part).unwrap_or(&Value::Null),
            };
        }
        assert_eq!(current, &expected, "at `{path}` in {json}");
        self
    }

    /// Checks a 422 JSON response named these fields.
    #[track_caller]
    pub fn assert_invalid(self, fields: &[&str]) -> Self {
        let json = self.json();
        for field in fields {
            assert!(json["errors"].get(field).is_some(), "no error for `{field}` in {json}");
        }
        self.assert_status(422)
    }

    /// The Inertia page in the response: the JSON of an Inertia visit, or the `data-page` of a first visit.
    pub fn inertia_page(&self) -> Value {
        if let Ok(page) = serde_json::from_str::<Value>(&self.body) {
            return page;
        }
        let start = self.body.find("data-page=\"").map(|i| i + 11).expect("an Inertia page in the response");
        let end = self.body[start..].find('"').map(|e| start + e).unwrap_or(self.body.len());
        let attr = self.body[start..end]
            .replace("&quot;", "\"")
            .replace("&#x2f;", "/")
            .replace("&#x27;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        serde_json::from_str(&attr).expect("the data-page JSON")
    }

    /// Asserts the response is the Inertia page `component`.
    #[track_caller]
    pub fn assert_inertia(self, component: &str) -> Self {
        let page = self.inertia_page();
        assert_eq!(page["component"].as_str(), Some(component), "unexpected page: {page}");
        self
    }

    /// Asserts an Inertia prop by dotted path: `.assert_prop("user.name", json!("Ann"))`.
    #[track_caller]
    pub fn assert_prop(self, path: &str, expected: Value) -> Self {
        let page = self.inertia_page();
        let mut current = &page["props"];
        for part in path.split('.') {
            current = match part.parse::<usize>() {
                Ok(i) => &current[i],
                Err(_) => &current[part],
            };
        }
        assert_eq!(current, &expected, "prop `{path}` in {page}");
        self
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    pub fn location(&self) -> &str {
        self.headers.get(header::LOCATION).and_then(|v| v.to_str().ok()).unwrap_or("")
    }
}

fn matching(table: &str, data: &Value) -> rustvel_db::Query {
    let mut query = rustvel_db::table(table);
    if let Some(fields) = data.as_object() {
        for (column, value) in fields {
            query = if value.is_null() { query.where_null(column) } else { query.where_(column, value.clone()) };
        }
    }
    query
}

/// Asserts a row in `table` has these values: `assert_database_has("users", json!({"email": "a@b.c"})).await`.
#[track_caller]
pub fn assert_database_has(table: &str, data: Value) -> impl std::future::Future<Output = ()> + '_ {
    let caller = std::panic::Location::caller();
    async move {
        let count = matching(table, &data).count().await.unwrap_or(0);
        assert!(count > 0, "no row in `{table}` matches {data} ({caller})");
    }
}

#[track_caller]
pub fn assert_database_missing(table: &str, data: Value) -> impl std::future::Future<Output = ()> + '_ {
    let caller = std::panic::Location::caller();
    async move {
        let count = matching(table, &data).count().await.unwrap_or(0);
        assert_eq!(count, 0, "{count} rows in `{table}` match {data} ({caller})");
    }
}

#[track_caller]
pub fn assert_database_count(table: &str, expected: i64) -> impl std::future::Future<Output = ()> + '_ {
    let caller = std::panic::Location::caller();
    async move {
        let count = rustvel_db::table(table).count().await.unwrap_or(-1);
        assert_eq!(count, expected, "rows in `{table}` ({caller})");
    }
}

/// The app on a real port, for browser tests and HTTP clients: `TestServer::start(app()).await.url("/login")`.
pub struct TestServer {
    addr: std::net::SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl TestServer {
    pub async fn start(app: App) -> Self {
        let router = app.into_router();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let addr = listener.local_addr().expect("an address");
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        Self { addr, task }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
