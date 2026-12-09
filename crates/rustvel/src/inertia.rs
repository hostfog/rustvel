//! Inertia: build the pages in React (or Vue, or Svelte) and keep routing, controllers and auth in Rust. The
//! React starter kit (`rustvel new app --react`) is set up this way.
//!
//! ```ignore
//! async fn index() -> Result {
//!     let posts = Post::query().latest("id").get().await?;
//!     inertia::render("Posts/Index", json_value!({ "posts": posts }))
//! }
//! ```
//!
//! The first visit gets `views/app.html` with the page in `{{ page }}`; after that the browser asks for JSON and
//! swaps pages without reloading. Every page also gets `errors`, `flash`, `auth` and whatever [`share`] adds.
//!
//! ## Server-side rendering
//!
//! With `inertia.ssr = true` the first visit is rendered to HTML by a small Node server (`npm run ssr`, see the
//! React kit's `resources/js/ssr.tsx`), so search engines and slow phones get content before any JavaScript runs.
//! If the Node server isn't there, the page falls back to rendering in the browser.
//!
//! ```toml
//! # config/inertia.toml
//! ssr = "${INERTIA_SSR:false}"
//! ssr_url = "${INERTIA_SSR_URL:http://127.0.0.1:13714}"
//! ```
//!
//! `views/app.html` shows what came back: `{{ ssr_head }}` in the `<head>` and `{{ ssr_body }}` in the `<body>`.

use std::sync::RwLock;

use axum::extract::Request as AxumRequest;
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rustvel_http::{session, Error};
use serde::Serialize;
use serde_json::{json, Map, Value};

tokio::task_local! {
    static VISIT: Visit;
}

#[derive(Clone)]
struct Visit {
    url: String,
    inertia: bool,
    partial: Option<(String, Vec<String>)>,
}

type Shared = Box<dyn Fn() -> Value + Send + Sync>;

static SHARED: RwLock<Vec<(String, Shared)>> = RwLock::new(Vec::new());

/// Adds a prop every page gets: `inertia::share("appName", || json!(config::<String>("app.name")))`.
pub fn share(name: &str, value: impl Fn() -> Value + Send + Sync + 'static) {
    SHARED.write().unwrap_or_else(|e| e.into_inner()).push((name.to_string(), Box::new(value)));
}

/// The asset version: when it changes, browsers do a full reload to pick up new JavaScript.
pub fn version() -> String {
    let manifest = rustvel_core::base_path().join("public/build/.vite/manifest.json");
    match std::fs::read(manifest) {
        Ok(bytes) => rustvel_crypto::sha256_hex(&String::from_utf8_lossy(&bytes))[..16].to_string(),
        Err(_) => String::new(),
    }
}

fn shared_props() -> Map<String, Value> {
    let mut props = Map::new();
    let errors = session::errors();
    let mut first = Map::new();
    for (field, messages) in errors.iter() {
        if let Some(message) = messages.first() {
            first.insert(field.to_string(), Value::String(message.clone()));
        }
    }
    props.insert("errors".into(), Value::Object(first));
    let status: Option<String> = rustvel_http::context::current().and_then(|c| c.session).and_then(|s| s.get("status"));
    props.insert("flash".into(), json!({ "status": status }));
    props.insert("auth".into(), json!({ "user": crate::auth::id().map(|id| json!({ "id": id })) }));
    for (name, value) in SHARED.read().unwrap_or_else(|e| e.into_inner()).iter() {
        props.insert(name.clone(), value());
    }
    props
}

/// Renders an Inertia page: `component` is the page's path under `resources/js/Pages`.
pub fn render(component: &str, props: impl Serialize) -> rustvel_http::Result {
    let visit = VISIT.try_with(Clone::clone).unwrap_or(Visit { url: "/".into(), inertia: false, partial: None });
    let mut all = shared_props();
    match serde_json::to_value(props).map_err(|e| Error::Internal(e.into()))? {
        Value::Object(map) => all.extend(map),
        Value::Null => {}
        other => {
            all.insert("data".into(), other);
        }
    }
    // A partial reload asks for some props only.
    if let Some((partial_component, only)) = &visit.partial {
        if partial_component == component && !only.is_empty() {
            all.retain(|key, _| only.contains(key) || key == "errors");
        }
    }
    let page = json!({ "component": component, "props": all, "url": visit.url, "version": version() });

    if visit.inertia {
        let mut res = axum::Json(page).into_response();
        res.headers_mut().insert("x-inertia", HeaderValue::from_static("true"));
        res.headers_mut().insert(header::VARY, HeaderValue::from_static("X-Inertia"));
        return Ok(res);
    }
    let root: String = rustvel_core::config::get_or("inertia.root_view", "app".to_string());
    let page_json = page.to_string();
    let (head, body) = match server_render(&page_json) {
        Some((head, body)) => (head, body),
        None => (String::new(), String::new()),
    };
    rustvel_view::view(&root, rustvel_view::context! { page => page_json, ssr_head => head, ssr_body => body })
}

/// The Node server's HTML for a page: `(head tags, body)`. `None` when SSR is off or the server isn't answering.
fn server_render(page_json: &str) -> Option<(String, String)> {
    let on = rustvel_core::config::get_or("inertia.ssr", false);
    if !on {
        return None;
    }
    let url: String = rustvel_core::config::get_or("inertia.ssr_url", "http://127.0.0.1:13714".to_string());
    let multi = tokio::runtime::Handle::try_current()
        .is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread);
    if !multi {
        tracing::warn!("inertia: SSR needs the multi-threaded runtime; rendering in the browser");
        return None;
    }
    // A blocking call from a handler: it's local and quick, and capped at two seconds.
    let result = tokio::task::block_in_place(|| {
        let client = reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(2)).build().ok()?;
        let reply = client
            .post(format!("{}/render", url.trim_end_matches('/')))
            .header("content-type", "application/json")
            .body(page_json.to_string())
            .send()
            .ok()?;
        reply.json::<Value>().ok()
    });
    let Some(reply) = result else {
        tracing::warn!("inertia: the SSR server at {url} didn't answer; rendering in the browser");
        return None;
    };
    let head = reply["head"]
        .as_array()
        .map(|tags| tags.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    let body = reply["body"].as_str().unwrap_or_default().to_string();
    (!body.is_empty()).then_some((head, body))
}

/// Sends the browser somewhere outside the Inertia app (another site, a file download) with a full visit.
pub fn location(url: &str) -> rustvel_http::Result {
    let inertia = VISIT.try_with(|v| v.inertia).unwrap_or(false);
    if !inertia {
        return rustvel_http::response::redirect(url);
    }
    let mut res = StatusCode::CONFLICT.into_response();
    if let Ok(value) = HeaderValue::from_str(url) {
        res.headers_mut().insert("x-inertia-location", value);
    }
    Ok(res)
}

/// The middleware `App::inertia()` adds.
pub(crate) async fn middleware(req: AxumRequest, next: Next) -> Response {
    let headers = req.headers();
    let inertia = headers.contains_key("x-inertia");
    let url = req.uri().path_and_query().map(|p| p.to_string()).unwrap_or_else(|| "/".into());
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let partial = text("x-inertia-partial-component").map(|component| {
        let only = text("x-inertia-partial-data")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        (component, only)
    });

    // Old JavaScript in the browser: make it reload the page.
    if inertia && req.method() == Method::GET {
        let sent = text("x-inertia-version").unwrap_or_default();
        if sent != version() {
            let mut res = StatusCode::CONFLICT.into_response();
            if let Ok(value) = HeaderValue::from_str(&url) {
                res.headers_mut().insert("x-inertia-location", value);
            }
            return res;
        }
    }

    let method = req.method().clone();
    let mut res = VISIT.scope(Visit { url, inertia, partial }, next.run(req)).await;
    // After a PUT, PATCH or DELETE the browser must follow a redirect with GET.
    if inertia && res.status() == StatusCode::FOUND && matches!(method, Method::PUT | Method::PATCH | Method::DELETE) {
        *res.status_mut() = StatusCode::SEE_OTHER;
    }
    if inertia {
        res.headers_mut().insert(header::VARY, HeaderValue::from_static("X-Inertia"));
    }
    res
}
