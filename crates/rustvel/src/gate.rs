//! Gates: who may do what, in one place.
//!
//! ```ignore
//! // at boot
//! gate::before(|user| async move { is_super_admin(user).await.then_some(true) });
//! gate::define("update-post", |user, post| async move { user.is_some() && post["user_id"].as_i64() == user });
//! gate::define("see-reports", |user, _| async move { has_role(user, "accountant").await });
//!
//! // in a handler
//! let post = req.model::<Post>().await?;
//! gate::authorize("update-post", &post).await?;              // 403 if not allowed
//! if gate::allows("see-reports", ()).await { ... }
//!
//! // on routes
//! route::get("/reports", reports).middleware(can("see-reports"));
//! ```
//!
//! The check gets the signed-in user's id (`None` for guests) and whatever you pass, as JSON (a model works).
//!
//! ## Policies
//!
//! A policy keeps the rules for one model together:
//!
//! ```ignore
//! pub struct PostPolicy;
//!
//! impl Policy<Post> for PostPolicy {
//!     async fn create(&self, user: Option<i64>) -> bool { user.is_some() }
//!     async fn update(&self, user: Option<i64>, post: &Post) -> bool { user == Some(post.user_id) }
//!     async fn delete(&self, user: Option<i64>, post: &Post) -> bool { user == Some(post.user_id) }
//! }
//!
//! // at boot
//! gate::policy::<Post, _>(PostPolicy);
//!
//! // in a handler: the policy is found from the model's type
//! gate::authorize("update", &post).await?;
//! gate::authorize_for::<Post>("create").await?;
//! ```
//!
//! In views: `{% if can("update-post", post) %}`. A policy's abilities are named `<ability>-<model>`.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use axum::extract::FromRequestParts;
use axum::extract::{RawPathParams, Request};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rustvel_http::Error;
use rustvel_routing::Middleware;
use serde::Serialize;
use serde_json::Value;

type Check = Arc<dyn Fn(Option<i64>, Value) -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;
type Before = Arc<dyn Fn(Option<i64>) -> Pin<Box<dyn Future<Output = Option<bool>> + Send>> + Send + Sync>;

static ABILITIES: RwLock<Option<HashMap<String, Check>>> = RwLock::new(None);
static BEFORE: RwLock<Vec<Before>> = RwLock::new(Vec::new());
/// Model type names with a policy, to their short name: `blog::models::Post` → `post`.
static POLICIES: RwLock<Option<HashMap<String, String>>> = RwLock::new(None);

/// The rules for one model. Every ability is denied unless the policy says otherwise.
pub trait Policy<M>: Send + Sync + 'static {
    /// Runs before the others: `Some(true)` allows, `Some(false)` denies, `None` asks the ability.
    fn before(&self, _user: Option<i64>, _ability: &str) -> impl Future<Output = Option<bool>> + Send {
        async { None }
    }

    fn view_any(&self, _user: Option<i64>) -> impl Future<Output = bool> + Send {
        async { false }
    }

    fn view(&self, _user: Option<i64>, _model: &M) -> impl Future<Output = bool> + Send {
        async { false }
    }

    fn create(&self, _user: Option<i64>) -> impl Future<Output = bool> + Send {
        async { false }
    }

    fn update(&self, _user: Option<i64>, _model: &M) -> impl Future<Output = bool> + Send {
        async { false }
    }

    fn delete(&self, _user: Option<i64>, _model: &M) -> impl Future<Output = bool> + Send {
        async { false }
    }

    fn restore(&self, _user: Option<i64>, _model: &M) -> impl Future<Output = bool> + Send {
        async { false }
    }

    fn force_delete(&self, _user: Option<i64>, _model: &M) -> impl Future<Output = bool> + Send {
        async { false }
    }

    /// Abilities of your own, such as `publish`: match on the name.
    fn other(&self, _ability: &str, _user: Option<i64>, _model: Option<&M>) -> impl Future<Output = bool> + Send {
        async { false }
    }
}

/// `viewAny`, `view_any` and `view-any` are the same ability.
fn kebab(ability: &str) -> String {
    let mut out = String::new();
    for c in ability.chars() {
        if c.is_ascii_uppercase() {
            if !out.is_empty() {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(if c == '_' { '-' } else { c });
        }
    }
    out
}

/// `&blog::models::Post` → `post`; `BlogPost` → `blog-post`.
fn model_name(type_name: &str) -> String {
    let bare = type_name.trim_start_matches('&').split('<').next().unwrap_or("");
    kebab(bare.rsplit("::").next().unwrap_or(bare))
}

/// Registers `policy` for the model `M`, as the gate abilities `view-any-post`, `view-post`, `create-post`,
/// `update-post`, `delete-post`, `restore-post` and `force-delete-post` (for a model named `Post`).
pub fn policy<M, P>(policy: P)
where
    M: serde::de::DeserializeOwned + Send + Sync + 'static,
    P: Policy<M>,
{
    let policy = Arc::new(policy);
    let name = model_name(std::any::type_name::<M>());
    POLICIES
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(std::any::type_name::<M>().to_string(), name.clone());

    for ability in ["view-any", "view", "create", "update", "delete", "restore", "force-delete"] {
        let policy = policy.clone();
        define(&format!("{ability}-{name}"), move |user, value| {
            let policy = policy.clone();
            async move { run_policy::<M, P>(&policy, ability, user, value).await }
        });
    }
}

async fn run_policy<M: serde::de::DeserializeOwned, P: Policy<M>>(
    policy: &P,
    ability: &str,
    user: Option<i64>,
    value: Value,
) -> bool {
    if let Some(answer) = policy.before(user, ability).await {
        return answer;
    }
    let model: Option<M> = serde_json::from_value(value).ok();
    match (ability, &model) {
        ("view-any", _) => policy.view_any(user).await,
        ("create", _) => policy.create(user).await,
        ("view", Some(m)) => policy.view(user, m).await,
        ("update", Some(m)) => policy.update(user, m).await,
        ("delete", Some(m)) => policy.delete(user, m).await,
        ("restore", Some(m)) => policy.restore(user, m).await,
        ("force-delete", Some(m)) => policy.force_delete(user, m).await,
        (other, model) => policy.other(other, user, model.as_ref()).await,
    }
}

/// Adds an ability of your own to a model's policy: `gate::policy_ability::<Post, _>("publish", PostPolicy)` makes
/// `publish-post` ask `PostPolicy::other("publish", ..)`.
pub fn policy_ability<M, P>(ability: &str, policy: P)
where
    M: serde::de::DeserializeOwned + Send + Sync + 'static,
    P: Policy<M>,
{
    let policy = Arc::new(policy);
    let name = format!("{}-{}", kebab(ability), model_name(std::any::type_name::<M>()));
    let ability = kebab(ability);
    define(&name, move |user, value| {
        let (policy, ability) = (policy.clone(), ability.clone());
        async move { run_policy::<M, P>(&policy, &ability, user, value).await }
    });
}

/// The ability to check: `update` with a `Post` that has a policy becomes `update-post`.
fn resolve<T>(ability: &str) -> String {
    let full = std::any::type_name::<T>().trim_start_matches('&').to_string();
    let policies = POLICIES.read().unwrap_or_else(|e| e.into_inner());
    match policies.as_ref().and_then(|p| p.get(&full)) {
        Some(model) => format!("{}-{model}", kebab(ability)),
        None => ability.to_string(),
    }
}

pub fn define<F, Fut>(ability: &str, check: F)
where
    F: Fn(Option<i64>, Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = bool> + Send + 'static,
{
    let check: Check = Arc::new(move |user, args| Box::pin(check(user, args)));
    ABILITIES
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(ability.to_string(), check);
}

/// Whether an ability (or a policy ability such as `update-post`) has been defined.
pub fn has(ability: &str) -> bool {
    ABILITIES.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|a| a.contains_key(ability))
}

/// Runs before every check: `Some(true)` allows, `Some(false)` denies, `None` lets the ability decide.
pub fn before<F, Fut>(check: F)
where
    F: Fn(Option<i64>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Option<bool>> + Send + 'static,
{
    BEFORE.write().unwrap_or_else(|e| e.into_inner()).push(Arc::new(move |user| Box::pin(check(user))));
}

/// Whether the signed-in user may do `ability`. An ability nobody defined is denied.
pub async fn allows<T: Serialize>(ability: &str, args: T) -> bool {
    let ability = resolve::<T>(ability);
    check(crate::auth::id(), &ability, serde_json::to_value(args).unwrap_or(Value::Null)).await
}

pub async fn denies<T: Serialize>(ability: &str, args: T) -> bool {
    !allows(ability, args).await
}

/// A policy ability that needs no model, such as `create`: `gate::allows_for::<Post>("create")`.
pub async fn allows_for<M>(ability: &str) -> bool {
    check(crate::auth::id(), &resolve::<M>(ability), Value::Null).await
}

pub async fn authorize_for<M>(ability: &str) -> Result<(), Error> {
    ensure(allows_for::<M>(ability).await)
}

/// Like [`allows`], answering 403 "This action is unauthorized." when not.
pub async fn authorize<T: Serialize>(ability: &str, args: T) -> Result<(), Error> {
    if allows(ability, args).await {
        Ok(())
    } else {
        Err(Error::new(403, "This action is unauthorized."))
    }
}

/// 403 unless `allowed`: for checks written as plain code, `ensure(post.user_id == me)?`.
pub fn ensure(allowed: bool) -> Result<(), Error> {
    if allowed {
        Ok(())
    } else {
        Err(Error::new(403, "This action is unauthorized."))
    }
}

/// Checks `ability` for any user id: for jobs and commands, where nobody is signed in.
pub async fn for_user<T: Serialize>(user: Option<i64>, ability: &str, args: T) -> bool {
    check(user, &resolve::<T>(ability), serde_json::to_value(args).unwrap_or(Value::Null)).await
}

/// The gate check for views, which can't wait: it blocks this worker thread until the check is done. Needs the
/// multi-threaded runtime (`App::start` uses it); elsewhere it denies.
pub(crate) fn allows_blocking(ability: &str, args: Value) -> bool {
    let Ok(handle) = tokio::runtime::Handle::try_current() else { return false };
    if handle.runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        tracing::warn!("`can()` in a view needs the multi-threaded runtime: denied");
        return false;
    }
    let user = crate::auth::id();
    let ability = ability.to_string();
    tokio::task::block_in_place(|| handle.block_on(check(user, &ability, args)))
}

async fn check(user: Option<i64>, ability: &str, args: Value) -> bool {
    let befores: Vec<Before> = BEFORE.read().unwrap_or_else(|e| e.into_inner()).clone();
    for before in befores {
        if let Some(answer) = before(user).await {
            return answer;
        }
    }
    let rule = ABILITIES.read().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|a| a.get(ability).cloned());
    match rule {
        Some(rule) => rule(user, args).await,
        None => {
            tracing::warn!("no gate named `{ability}`: denied");
            false
        }
    }
}

/// Middleware allowing the route only when the gate does. The check gets the route's parameters as JSON.
pub fn can(ability: &str) -> Can {
    Can { ability: ability.to_string() }
}

#[derive(Debug, Clone)]
pub struct Can {
    ability: String,
}

impl Middleware for Can {
    async fn handle(&self, req: Request, next: Next) -> Response {
        let (mut parts, body) = req.into_parts();
        let params: serde_json::Map<String, Value> = match RawPathParams::from_request_parts(&mut parts, &()).await {
            Ok(raw) => raw.iter().map(|(k, v)| (k.to_string(), Value::from(v))).collect(),
            Err(_) => serde_json::Map::new(),
        };
        if !allows(&self.ability, Value::Object(params)).await {
            return Error::new(403, "This action is unauthorized.").into_response();
        }
        next.run(Request::from_parts(parts, body)).await
    }

    fn name(&self) -> String {
        format!("can:{}", self.ability)
    }
}
