//! What the framework knows about the request being handled, reachable from anywhere inside it.
//!
//! This is what lets `session()`, `old("title")` and a validation error's redirect work without passing the request
//! around.

use std::future::Future;
use std::sync::{Arc, Mutex};

use axum::extract::Request;
use axum::http::{header, HeaderMap};
use axum::middleware::Next;
use axum::response::Response;

use crate::cookie::Cookie;
use crate::session::Session;

#[derive(Clone, Default)]
pub struct Context {
    /// The client asked for JSON (an API call, or `fetch` with `Accept: application/json`).
    pub wants_json: bool,
    /// Where "back" is: the `Referer`, or `/`.
    pub back: String,
    /// The session, on routes added with `App::web`.
    pub session: Option<Session>,
    cookies: Arc<Mutex<Vec<Cookie>>>,
    input: Arc<Mutex<serde_json::Map<String, serde_json::Value>>>,
}

impl Context {
    /// The request's input, as read by the handler: refills a form after a failed check.
    pub fn input(&self) -> serde_json::Map<String, serde_json::Value> {
        self.input.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn remember_input(&self, input: serde_json::Map<String, serde_json::Value>) {
        *self.input.lock().unwrap_or_else(|e| e.into_inner()) = input;
    }
}

tokio::task_local! {
    static CONTEXT: Context;
}

/// The current request's context, or `None` outside a request (in a test or a queued job).
pub fn current() -> Option<Context> {
    CONTEXT.try_with(Context::clone).ok()
}

pub async fn scope<F: Future>(ctx: Context, f: F) -> F::Output {
    CONTEXT.scope(ctx, f).await
}

/// Sends a cookie with the response to the current request.
pub fn queue_cookie(cookie: Cookie) {
    if let Some(ctx) = current() {
        ctx.cookies.lock().unwrap_or_else(|e| e.into_inner()).push(cookie);
    } else {
        tracing::warn!("cookie `{}` queued outside a request was dropped", cookie.name());
    }
}

/// Wraps every request: works out the context, then adds any queued cookies to the response.
pub async fn middleware(req: Request, next: Next) -> Response {
    let ctx = from_headers(req.headers());
    let cookies = ctx.cookies.clone();

    let mut res = scope(ctx, next.run(req)).await;
    for cookie in cookies.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
        if let Ok(value) = cookie.to_header().parse() {
            res.headers_mut().append(header::SET_COOKIE, value);
        }
    }
    res
}

fn from_headers(headers: &HeaderMap) -> Context {
    let text = |name: header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    // Inertia's requests are XHRs that want redirects and pages, not JSON errors.
    let inertia = headers.contains_key("x-inertia");
    let wants_json = !inertia
        && (text(header::ACCEPT).contains("json")
            || headers.get("x-requested-with").is_some_and(|v| v == "XMLHttpRequest"));
    let back = Some(text(header::REFERER)).filter(|r| !r.is_empty()).unwrap_or_else(|| "/".into());
    Context { wants_json, back, session: None, cookies: Arc::default(), input: Arc::default() }
}
