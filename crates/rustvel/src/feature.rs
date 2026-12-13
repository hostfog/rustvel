//! Feature flags: turn features on for some users, roll them out slowly, switch them off.
//!
//! ```ignore
//! // at boot
//! feature::define("new-checkout", |user| async move { user.is_some_and(|id| id % 10 == 0) });   // 10% of users
//! feature::define("dark-mode", |_| async { true });
//!
//! // anywhere
//! if feature::active("new-checkout").await? { ... }
//! feature::for_scope("team:5").activate("beta-reports").await?;
//!
//! // routes and views
//! route::get("/checkout/new", new_checkout).middleware(feature::ensure("new-checkout"));
//! @feature("dark-mode") <link rel="stylesheet" href="/css/dark.css"> @endfeature
//! ```
//!
//! A flag's first answer for a user is stored in the `features` table (add `Box::new(feature::FeaturesTable)` to
//! your migrations), so it doesn't change under them. `feature.store = "array"` keeps answers in memory instead.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rustvel_db::{table, Migration, Schema};
use rustvel_http::Error;
use rustvel_routing::Middleware;
use serde_json::{json, Value};

type Resolver = Arc<dyn Fn(Option<i64>) -> Pin<Box<dyn Future<Output = Value> + Send>> + Send + Sync>;

static DEFINED: RwLock<Option<HashMap<String, Resolver>>> = RwLock::new(None);
static MEMORY: Mutex<Option<HashMap<(String, String), Value>>> = Mutex::new(None);

/// A flag that's on or off. The closure gets the user's id (`None` for guests).
pub fn define<F, Fut>(name: &str, resolve: F)
where
    F: Fn(Option<i64>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = bool> + Send + 'static,
{
    let resolve = Arc::new(resolve);
    define_value(name, move |user| {
        let resolve = resolve.clone();
        async move { Value::Bool(resolve(user).await) }
    });
}

/// A flag with a value: `define_value("button-colour", |_| async { json!("orange") })`. `false` and `null` count
/// as off.
pub fn define_value<F, Fut>(name: &str, resolve: F)
where
    F: Fn(Option<i64>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Value> + Send + 'static,
{
    let resolver: Resolver = Arc::new(move |user| Box::pin(resolve(user)));
    DEFINED
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(name.to_string(), resolver);
}

/// Who a flag is decided for: a user, a team, anything with a stable name.
pub struct Scope {
    key: String,
    user: Option<i64>,
}

/// The signed-in user (or `guest`).
pub fn scope() -> Scope {
    let user = crate::auth::id();
    Scope { key: user.map_or_else(|| "guest".into(), |id| format!("user:{id}")), user }
}

/// Another scope: `for_scope("team:5")`. Resolvers get `None` as the user.
pub fn for_scope(key: &str) -> Scope {
    Scope { key: key.to_string(), user: None }
}

/// A user other than the signed-in one.
pub fn for_user(id: i64) -> Scope {
    Scope { key: format!("user:{id}"), user: Some(id) }
}

pub async fn active(name: &str) -> rustvel_db::Result<bool> {
    scope().active(name).await
}

pub async fn inactive(name: &str) -> rustvel_db::Result<bool> {
    Ok(!active(name).await?)
}

pub async fn value(name: &str) -> rustvel_db::Result<Value> {
    scope().value(name).await
}

fn on(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false))
}

fn in_memory() -> bool {
    rustvel_core::config::get_or("feature.store", "database".to_string()) == "array"
}

async fn stored(name: &str, scope: &str) -> rustvel_db::Result<Option<Value>> {
    if in_memory() {
        let all = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
        return Ok(all.as_ref().and_then(|m| m.get(&(name.to_string(), scope.to_string())).cloned()));
    }
    let row = table("features").where_("name", name).where_("scope", scope).first().await?;
    Ok(row.and_then(|r| r["value"].as_str().and_then(|v| serde_json::from_str(v).ok())))
}

async fn store(name: &str, scope: &str, value: &Value) -> rustvel_db::Result<()> {
    if in_memory() {
        MEMORY
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert((name.into(), scope.into()), value.clone());
        return Ok(());
    }
    let now = rustvel_core::time::now();
    table("features")
        .upsert(
            vec![json!({ "name": name, "scope": scope, "value": value.to_string(), "created_at": now, "updated_at": now })],
            &["name", "scope"],
            &["value", "updated_at"],
        )
        .await?;
    Ok(())
}

impl Scope {
    pub async fn active(&self, name: &str) -> rustvel_db::Result<bool> {
        Ok(on(&self.value(name).await?))
    }

    /// The flag's value for this scope: stored, or worked out now and stored. An undefined flag is off.
    pub async fn value(&self, name: &str) -> rustvel_db::Result<Value> {
        if let Some(value) = stored(name, &self.key).await? {
            return Ok(value);
        }
        if let Some(value) = stored(name, "*").await? {
            return Ok(value);
        }
        let resolver = DEFINED.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|d| d.get(name).cloned());
        let Some(resolve) = resolver else { return Ok(Value::Bool(false)) };
        let value = resolve(self.user).await;
        store(name, &self.key, &value).await?;
        Ok(value)
    }

    pub async fn activate(&self, name: &str) -> rustvel_db::Result<()> {
        store(name, &self.key, &Value::Bool(true)).await
    }

    /// Turns it on with a value.
    pub async fn activate_with(&self, name: &str, value: Value) -> rustvel_db::Result<()> {
        store(name, &self.key, &value).await
    }

    pub async fn deactivate(&self, name: &str) -> rustvel_db::Result<()> {
        store(name, &self.key, &Value::Bool(false)).await
    }

    /// Forgets the stored answer, so the flag is worked out again next time.
    pub async fn forget(&self, name: &str) -> rustvel_db::Result<()> {
        forget_where(name, Some(&self.key)).await
    }
}

async fn forget_where(name: &str, scope: Option<&str>) -> rustvel_db::Result<()> {
    if in_memory() {
        if let Some(all) = MEMORY.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            all.retain(|(n, s), _| !(n == name && scope.is_none_or(|sc| sc == s)));
        }
        return Ok(());
    }
    table("features").where_("name", name).when(scope.is_some(), |q| q.where_("scope", scope)).delete().await?;
    Ok(())
}

/// On for everyone, whatever was stored before.
pub async fn activate_for_everyone(name: &str) -> rustvel_db::Result<()> {
    purge(name).await?;
    store(name, "*", &Value::Bool(true)).await
}

pub async fn deactivate_for_everyone(name: &str) -> rustvel_db::Result<()> {
    purge(name).await?;
    store(name, "*", &Value::Bool(false)).await
}

/// Forgets every stored answer for the flag.
pub async fn purge(name: &str) -> rustvel_db::Result<()> {
    forget_where(name, None).await
}

/// For views, which can't wait (see `can()`).
pub(crate) fn active_blocking(name: &str) -> bool {
    let Ok(handle) = tokio::runtime::Handle::try_current() else { return false };
    if handle.runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        tracing::warn!("`feature()` in a view needs the multi-threaded runtime: off");
        return false;
    }
    let scope = scope();
    let name = name.to_string();
    tokio::task::block_in_place(|| handle.block_on(scope.active(&name))).unwrap_or(false)
}

/// Middleware: a 404 unless the flag is on for the visitor.
pub fn ensure(name: &str) -> EnsureFeature {
    EnsureFeature { name: name.to_string() }
}

#[derive(Debug, Clone)]
pub struct EnsureFeature {
    name: String,
}

impl Middleware for EnsureFeature {
    async fn handle(&self, req: Request, next: Next) -> Response {
        match active(&self.name).await {
            Ok(true) => next.run(req).await,
            Ok(false) => Error::status(404).into_response(),
            Err(err) => Error::Internal(err.into()).into_response(),
        }
    }

    fn name(&self) -> String {
        format!("feature:{}", self.name)
    }
}

/// The `features` table.
pub struct FeaturesTable;

impl Migration for FeaturesTable {
    fn name(&self) -> &'static str {
        "0001_01_01_000005_create_features_table"
    }

    fn up(&self, s: &mut Schema) {
        s.create("features", |t| {
            t.id();
            t.string("name", 150);
            t.string("scope", 150);
            t.text("value");
            t.timestamps();
            t.unique(&["name", "scope"]);
        });
    }

    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("features");
    }
}
