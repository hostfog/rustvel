//! Live components: interactive parts of a page written in Rust, with no JavaScript of your own.
//!
//! ```ignore
//! #[derive(Default, Serialize, Deserialize)]
//! pub struct Counter {
//!     pub count: i64,
//! }
//!
//! impl live::Component for Counter {
//!     const NAME: &'static str = "counter";
//!     const VIEW: &'static str = "live/counter";
//!
//!     async fn action(&mut self, name: &str, _args: Value) -> Result<()> {
//!         if name == "increment" {
//!             self.count += 1;
//!         }
//!         Ok(())
//!     }
//! }
//!
//! // at boot
//! live::register::<Counter>();
//! ```
//!
//! ```html
//! <!-- views/live/counter.html -->
//! <div><span>{{ count }}</span> <button live:click="increment">+</button></div>
//!
//! <!-- any page; the layout loads /js/rustvel-live.js -->
//! {{ live("counter", {"count": 5}) }}
//! ```
//!
//! `live:click="save"`, `live:click="remove(3)"`, `live:submit="save"` on a form and `live:model="title"` on an input
//! all work. The component's state travels with the page, signed with the app key, so it can't be tampered with.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use rustvel_http::{response, Error, Request};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Map, Value};

pub trait Component: Serialize + DeserializeOwned + Default + Send + Sync + 'static {
    /// The name used in views: `live("counter")`.
    const NAME: &'static str;
    /// Its template, as for `view()`.
    const VIEW: &'static str;

    /// Runs once, when the component first appears, after the props are set.
    fn mount(&mut self) -> impl Future<Output = rustvel_http::Result<()>> + Send {
        async { Ok(()) }
    }

    /// Runs for `live:click` and `live:submit`. Changes to `self` show up on the page.
    fn action(&mut self, name: &str, args: Value) -> impl Future<Output = rustvel_http::Result<()>> + Send;

    /// Field names the browser may set with `live:model`. Defaults to all of them.
    fn bindable() -> &'static [&'static str] {
        &["*"]
    }
}

type Render = Pin<Box<dyn Future<Output = rustvel_http::Result<(String, Value)>> + Send>>;
type Handler = Arc<dyn Fn(Value, Map<String, Value>, Option<(String, Value)>, bool) -> Render + Send + Sync>;

static REGISTRY: RwLock<Option<HashMap<&'static str, Handler>>> = RwLock::new(None);

/// Makes a component usable in views. Call it at boot for each one.
pub fn register<C: Component>() {
    let handler: Handler = Arc::new(|state, updates, action, mounting| {
        Box::pin(async move {
            // Start from the defaults, so props and updates only need the fields they change.
            let mut merged = match serde_json::to_value(C::default()) {
                Ok(Value::Object(map)) => map,
                _ => Map::new(),
            };
            if let Value::Object(map) = state {
                merged.extend(map);
            }
            let bindable = C::bindable();
            for (field, value) in updates {
                // Props given in the view are the app's own; later updates come from the browser.
                if mounting || bindable.contains(&"*") || bindable.contains(&field.as_str()) {
                    merged.insert(field, value);
                }
            }
            let mut component: C = serde_json::from_value(Value::Object(merged))
                .map_err(|e| Error::new(422, format!("The component couldn't take that value: {e}")))?;
            if mounting {
                component.mount().await?;
            }
            if let Some((name, args)) = action {
                component.action(&name, args).await?;
            }
            let state = serde_json::to_value(&component).map_err(|e| Error::Internal(e.into()))?;
            let html = rustvel_view::render(C::VIEW, rustvel_view::ViewValue::from_serialize(&state))
                .map_err(|e| Error::Internal(e.into()))?;
            Ok((html, state))
        })
    });
    REGISTRY.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(C::NAME, handler);
}

fn handler(name: &str) -> Option<Handler> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(name).cloned()
}

fn signature(name: &str, state: &str) -> String {
    rustvel_crypto::sign(format!("{name}|{state}").as_bytes())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

fn wrap(name: &str, html: &str, state: &Value) -> String {
    let state = state.to_string();
    format!(
        r#"<div data-live="{}" data-state="{}" data-signature="{}">{html}</div>"#,
        escape(name),
        escape(&state),
        signature(name, &state)
    )
}

/// The first render, for the `live()` view function. Blocks the worker thread like `can()`.
pub(crate) fn render_blocking(name: &str, props: Value) -> String {
    let Some(handler) = handler(name) else {
        tracing::warn!("no live component named `{name}`; call live::register at boot");
        return String::new();
    };
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return String::new() };
    if runtime.runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        tracing::warn!("`live()` in a view needs the multi-threaded runtime");
        return String::new();
    }
    let props = match props {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    let result = tokio::task::block_in_place(|| runtime.block_on(handler(Value::Null, props, None, true)));
    match result {
        Ok((html, state)) => wrap(name, &html, &state),
        Err(err) => {
            tracing::error!("live component `{name}`: {err}");
            String::new()
        }
    }
}

/// `POST /live`: runs an action and sends back the new HTML and state.
pub(crate) async fn update(req: Request) -> rustvel_http::Result {
    let body: Value = serde_json::from_slice(req.body()).map_err(|_| Error::status(400))?;
    let name = body["component"].as_str().unwrap_or_default().to_string();
    let state_text = body["state"].as_str().unwrap_or("null");
    if !rustvel_crypto::verify(format!("{name}|{state_text}").as_bytes(), body["signature"].as_str().unwrap_or("")) {
        return Err(Error::new(403, "The component's state was changed in the browser."));
    }
    let handler = handler(&name).ok_or_else(|| Error::status(404))?;
    let state: Value = serde_json::from_str(state_text).unwrap_or(Value::Null);
    let updates = body["updates"].as_object().cloned().unwrap_or_default();
    let action = body["action"].as_str().filter(|a| !a.is_empty()).map(|a| (a.to_string(), body["args"].clone()));
    let (html, state) = handler(state, updates, action, false).await?;
    let state_text = state.to_string();
    response::json(json!({ "html": html, "state": state_text, "signature": signature(&name, &state_text) }))
}
