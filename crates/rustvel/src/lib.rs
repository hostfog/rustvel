//! Rustvel: a batteries-included web framework for Rust.
//!
//! ```ignore
//! use rustvel::prelude::*;
//!
//! fn web() {
//!     route::get("/", rustvel::welcome).name("home");
//!     route::get("/hello/{name}", hello);
//! }
//!
//! async fn hello(req: Request) -> Result {
//!     text(format!("Hello, {}!", req.param("name").unwrap_or("world")))
//! }
//!
//! fn main() -> std::io::Result<()> {
//!     App::new().routes(web).start()
//! }
//! ```

extern crate self as rustvel;

pub mod admin;
mod app;
pub mod auth;
mod console;
mod cors;
pub mod dashboards;
pub mod feature;
pub mod gate;
pub mod inertia;
mod kernel;
pub mod live;
pub mod oauth;
mod resource;
mod signed;
mod support;
pub mod testing;
pub mod two_factor;
mod welcome;

pub use app::App;
pub use resource::Resource;
pub use signed::{sign, signed, signed_route};
pub use support::{lang, throttle, trans_choice, __};
pub use welcome::welcome;
pub use {
    rustvel_billing as billing, rustvel_broadcast as broadcast, rustvel_cache as cache, rustvel_core as core,
    rustvel_crypto as crypto, rustvel_db as db, rustvel_events as event, rustvel_http as http, rustvel_mail as mail,
    rustvel_queue as queue, rustvel_redis as redis, rustvel_routing as routing, rustvel_schedule as schedule,
    rustvel_search as search, rustvel_social as social, rustvel_storage as storage, rustvel_validate as validate,
    rustvel_view as view, serde, serde_json, tokio, tracing as log,
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A config value: `config::<String>("app.name")`. Missing or the wrong type gives `T`'s default.
pub fn config<T: serde::de::DeserializeOwned + Default>(key: &str) -> T {
    rustvel_core::config::get(key).unwrap_or_default()
}

/// An environment variable, or `default` when it isn't set.
pub fn env(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

/// Stops the handler with an HTTP status: `abort!(404)` or `abort!(403, "Not your post")`.
#[macro_export]
macro_rules! abort {
    ($code:expr) => {
        return Err($crate::http::Error::status($code).into())
    };
    ($code:expr, $message:expr) => {
        return Err($crate::http::Error::new($code, $message).into())
    };
}

/// Stops the handler with an HTTP status when the condition holds: `abort_if!(post.is_none(), 404)`.
#[macro_export]
macro_rules! abort_if {
    ($cond:expr, $($rest:tt)+) => {
        if $cond {
            $crate::abort!($($rest)+);
        }
    };
}

/// Everything a routes file or controller usually needs.
pub mod prelude {
    pub use crate::feature;
    pub use crate::gate::{self, can, Policy};
    pub use crate::inertia;
    pub use crate::live;
    pub use crate::oauth;
    pub use crate::testing::{
        assert_database_count, assert_database_has, assert_database_missing, TestClient, TestServer,
    };
    pub use crate::two_factor;
    pub use crate::{abort, abort_if, auth, config, env, log, storage, throttle, trans_choice, App, __};
    pub use crate::{signed, signed_route, Resource};
    pub use rustvel_billing as billing;
    pub use rustvel_broadcast::{self as broadcast, Socket, WebSocketUpgrade, WsMessage};
    pub use rustvel_cache as cache;
    pub use rustvel_core::fake;
    pub use rustvel_core::time::DateTime;
    pub use rustvel_crypto::hash;
    pub use rustvel_db::casts;
    pub use rustvel_db::{factory, EagerLoad, Factory};
    pub use rustvel_db::{migrate::Migration, Model, Page, Schema, DB};
    pub use rustvel_db::{Events, Query};
    pub use rustvel_events as event;
    pub use rustvel_http::abort;
    pub use rustvel_http::cookie::{self, Cookie};
    pub use rustvel_http::response::{back, html, json, redirect, status, text};
    pub use rustvel_http::session::{csrf_token, errors, old, session};
    pub use rustvel_http::{Error, Request, Response, ResponseExt, Result, StatusCode};
    pub use rustvel_http::{FileInfo, UploadedFile};
    pub use rustvel_macros::{Model, Validate};
    pub use rustvel_mail::{self as mail, Mailable, Message};
    pub use rustvel_queue::{self as queue, Batch, Chain, Dispatch, Job, JobResult};
    pub use rustvel_routing::route;
    pub use rustvel_routing::url::route;
    pub use rustvel_routing::{Controller, Next};
    pub use rustvel_schedule as schedule;
    pub use rustvel_search::{self as search, Searchable};
    pub use rustvel_social as social;
    pub use rustvel_validate::Validate;
    pub use rustvel_view::{context, view};
    pub use serde::{Deserialize, Serialize};
    pub use serde_json::{json as json_value, Map, Value};

    /// The raw request a middleware receives.
    pub type HttpRequest = axum::extract::Request;
}
