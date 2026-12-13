//! Signing in: sessions for browsers, tokens for APIs, and password resets.
//!
//! Works with any model that has `email` and `password` (a bcrypt hash) columns.
//!
//! ```ignore
//! // sign in
//! match auth::attempt::<User>(&email, &password).await? {
//!     Some(_) => auth::redirect_intended("/dashboard"),
//!     None => Err(Error::invalid("email", "These credentials do not match our records.")),
//! }
//!
//! // in a handler behind the `auth` middleware
//! let user: User = auth::user().await?.expect("signed in");
//! ```

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rustvel_db::{table, Migration, Model, Schema};
use rustvel_http::{context, response, session, Error};
use serde_json::{json, Value};

const SESSION_KEY: &str = "_auth_id";

tokio::task_local! {
    static TOKEN_USER: i64;
}

/// Runs `f` as if `user` were signed in. The test client's `acting_as` uses it.
pub(crate) async fn acting_as<F: std::future::Future>(user: i64, f: F) -> F::Output {
    TOKEN_USER.scope(user, f).await
}

/// The signed-in user's id: from an API token on this request, or the session.
pub fn id() -> Option<i64> {
    let id = TOKEN_USER.try_with(|id| *id).ok().or_else(|| {
        let ctx = context::current()?;
        ctx.session?.get::<i64>(SESSION_KEY)
    });
    if let Some(id) = id {
        crate::dashboards::note_user(id);
    }
    id
}

pub fn check() -> bool {
    id().is_some()
}

pub fn guest() -> bool {
    !check()
}

/// The signed-in user, loaded from the database.
pub async fn user<U: Model>() -> rustvel_db::Result<Option<U>> {
    match id() {
        Some(id) => U::find(id).await,
        None => Ok(None),
    }
}

/// Checks an email and password without signing anyone in: for logins that have another step, such as two-factor.
pub async fn check_credentials<U: Model>(email: &str, password: &str) -> rustvel_db::Result<Option<U>> {
    let Some(user) = U::query().where_("email", email).first().await? else {
        // Hash anyway, so a wrong email takes as long as a wrong password.
        let _ = rustvel_crypto::hash::check(password, "$2b$12$C6UzMDM.H6dfI/f/IKcEeO5u4YLfLPPmNqZQx0m0mFWw0sZQKWcAe");
        return Ok(None);
    };
    Ok(validate(&user, password).then_some(user))
}

/// Checks an email and password. On success the user is signed in (with a fresh session id) and returned.
pub async fn attempt<U: Model>(email: &str, password: &str) -> rustvel_db::Result<Option<U>> {
    let user = check_credentials::<U>(email, password).await?;
    if let Some(user) = &user {
        login(user);
    }
    Ok(user)
}

/// Whether `password` is this user's password.
pub fn validate<U: Model>(user: &U, password: &str) -> bool {
    let hashed =
        serde_json::to_value(user).ok().and_then(|v| v.get("password").and_then(Value::as_str).map(str::to_string));
    hashed.is_some_and(|h| rustvel_crypto::hash::check(password, &h))
}

/// Signs a user in for the rest of the session.
pub fn login<U: Model>(user: &U) {
    let session = session::session();
    session.regenerate();
    session.put(SESSION_KEY, user.key());
}

/// Signs out, forgets any "remember me" cookie and starts a clean session.
pub fn logout() {
    rustvel_http::cookie::forget(REMEMBER_COOKIE);
    session::session().invalidate();
}

/// After sign-in: back to the page that asked for it, or `default`.
pub fn redirect_intended(default: &str) -> rustvel_http::Result {
    let to: String =
        session::session().pull::<String>("_intended").filter(|to| is_local(to)).unwrap_or_else(|| default.to_string());
    response::redirect(to)
}

/// Whether a redirect target stays on this site. `//evil.com` and `/\evil.com` would leave it.
fn is_local(target: &str) -> bool {
    target.starts_with('/') && !target.starts_with("//") && !target.starts_with("/\\")
}

/// Middleware: lets signed-in users through. Others get a 401 (API) or go to the `login` route, which sends them
/// back here after.
pub async fn authenticate(req: Request, next: Next) -> Response {
    if check() {
        return next.run(req).await;
    }
    let wants_json = context::current().is_some_and(|c| c.wants_json);
    if wants_json || !rustvel_routing::url::has("login") {
        return Error::new(401, "Unauthenticated.").into_response();
    }
    if req.method() == axum::http::Method::GET {
        session::session().put("_intended", req.uri().to_string());
    }
    response::redirect(rustvel_routing::url::route("login", ())).into_response()
}

/// Middleware: only for visitors not signed in (sign-in and register pages). Signed-in users go to `/`.
pub async fn guest_only(req: Request, next: Next) -> Response {
    if check() {
        return response::redirect("/").into_response();
    }
    next.run(req).await
}

/// Middleware for API routes: `Authorization: Bearer <token>` made by [`create_token`].
pub async fn token(req: Request, next: Next) -> Response {
    let sent = req.headers().get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    let Some(sent) = sent.map(str::to_string) else {
        return Error::new(401, "Unauthenticated.").into_response();
    };
    let user_id = match token_user(&sent).await {
        Ok(Some(id)) => id,
        Ok(None) => return Error::new(401, "Unauthenticated.").into_response(),
        Err(err) => return Error::from(err).into_response(),
    };
    TOKEN_USER.scope(user_id, next.run(req)).await
}

async fn token_user(sent: &str) -> rustvel_db::Result<Option<i64>> {
    let Some((id, secret)) = sent.split_once('|') else { return Ok(None) };
    let Ok(id) = id.parse::<i64>() else { return Ok(None) };
    let row = table("personal_access_tokens").where_("id", id).first().await?;
    let Some(row) = row else { return Ok(None) };
    let stored = row.get("token").and_then(Value::as_str).unwrap_or_default();
    if !rustvel_crypto::equals(stored, &rustvel_crypto::sha256_hex(secret)) {
        return Ok(None);
    }
    table("personal_access_tokens")
        .where_("id", id)
        .update(json!({ "last_used_at": rustvel_core::time::now() }))
        .await?;
    Ok(row.get("user_id").and_then(Value::as_i64))
}

/// Makes an API token for a user. The plain token is shown once; only its hash is stored.
pub async fn create_token(user_id: i64, name: &str) -> rustvel_db::Result<String> {
    let secret = rustvel_crypto::random_string(40);
    let id = table("personal_access_tokens")
        .insert_get_id(json!({
            "user_id": user_id,
            "name": name,
            "token": rustvel_crypto::sha256_hex(&secret),
            "created_at": rustvel_core::time::now(),
        }))
        .await?;
    Ok(format!("{id}|{secret}"))
}

/// A user's API tokens, newest first, without the secrets: `id`, `name`, `last_used_at`, `created_at`.
pub async fn tokens(user_id: i64) -> rustvel_db::Result<Vec<Value>> {
    let rows = table("personal_access_tokens").where_("user_id", user_id).latest("id").get().await?;
    Ok(rows
        .into_iter()
        .map(|r| json!({ "id": r["id"], "name": r["name"], "last_used_at": r["last_used_at"], "created_at": r["created_at"] }))
        .collect())
}

/// Revokes one of a user's tokens. Another user's token id does nothing.
pub async fn revoke_token(user_id: i64, id: i64) -> rustvel_db::Result<u64> {
    table("personal_access_tokens").where_("user_id", user_id).where_("id", id).delete().await
}

/// Signs in the user with this id, without loading the model. For the two-factor challenge.
pub fn login_id(id: i64) {
    let session = session::session();
    session.regenerate();
    session.put(SESSION_KEY, id);
}

/// Revokes every token a user has.
pub async fn revoke_tokens(user_id: i64) -> rustvel_db::Result<u64> {
    table("personal_access_tokens").where_("user_id", user_id).delete().await
}

/// Password reset tokens, valid for `auth.reset_minutes` (60 by default).
pub mod passwords {
    use super::*;

    /// Makes a reset token for an email, replacing any older one. Send it in a link.
    pub async fn create_token(email: &str) -> rustvel_db::Result<String> {
        let token = rustvel_crypto::random_string(64);
        table("password_reset_tokens").where_("email", email).delete().await?;
        table("password_reset_tokens")
            .insert(json!({
                "email": email,
                "token": rustvel_crypto::sha256_hex(&token),
                "created_at": rustvel_core::time::unix(),
            }))
            .await?;
        Ok(token)
    }

    /// Whether `token` is a live reset token for `email`.
    pub async fn check(email: &str, token: &str) -> rustvel_db::Result<bool> {
        let Some(row) = table("password_reset_tokens").where_("email", email).first().await? else { return Ok(false) };
        let minutes: i64 = rustvel_core::config::get_or("auth.reset_minutes", 60);
        let made = row.get("created_at").and_then(Value::as_i64).unwrap_or(0);
        let stored = row.get("token").and_then(Value::as_str).unwrap_or_default();
        Ok(made + minutes * 60 > rustvel_core::time::unix()
            && rustvel_crypto::equals(stored, &rustvel_crypto::sha256_hex(token)))
    }

    /// Sets a new password on `U` if the token is good, then uses up the token. Returns whether it reset.
    pub async fn reset<U: Model>(email: &str, token: &str, password: &str) -> rustvel_db::Result<bool> {
        if !check(email, token).await? {
            return Ok(false);
        }
        let hashed = rustvel_crypto::hash::make(password).map_err(|e| rustvel_db::Error::Decode(e.to_string()))?;
        U::query().where_("email", email).update(json!({ "password": hashed })).await?;
        table("password_reset_tokens").where_("email", email).delete().await?;
        Ok(true)
    }
}

/// The `password_reset_tokens` and `personal_access_tokens` tables. Add `Box::new(auth::AuthTables)` to migrations.
pub struct AuthTables;

impl Migration for AuthTables {
    fn name(&self) -> &'static str {
        "0001_01_01_000001_create_auth_tables"
    }

    fn up(&self, s: &mut Schema) {
        s.create("password_reset_tokens", |t| {
            t.string("email", 255);
            t.string("token", 64);
            t.big_integer("created_at");
            t.primary(&["email"]);
        });
        s.create("personal_access_tokens", |t| {
            t.id();
            t.big_integer("user_id");
            t.string("name", 255);
            t.string("token", 64).unique();
            t.datetime("last_used_at").nullable();
            t.datetime("created_at").nullable();
            t.index(&["user_id"]);
        });
    }

    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("personal_access_tokens");
        s.drop_if_exists("password_reset_tokens");
    }
}

// ---- "Remember me" ----

const REMEMBER_COOKIE: &str = "remember_token";

fn users_table() -> String {
    rustvel_core::config::get_or("auth.table", "users".to_string())
}

/// Keeps the user signed in after the session ends (five years), as a "Remember me" box does. Call it after a
/// successful [`attempt`]. Needs a `remember_token` column (`t.remember_token()`).
pub async fn remember<U: Model>(user: &U) -> rustvel_db::Result<()> {
    let token = rustvel_crypto::random_string(60);
    U::with_trashed()
        .where_(&format!("{}.{}", U::TABLE, U::KEY), user.key())
        .cast::<rustvel_db::Row>()
        .update(json!({ "remember_token": rustvel_crypto::sha256_hex(&token) }))
        .await?;
    let value = format!("{}|{}|{token}", U::TABLE, user.key());
    rustvel_http::cookie::queue(rustvel_http::Cookie::new(REMEMBER_COOKIE, value).forever().encrypted());
    Ok(())
}

/// Web middleware: signs in a visitor whose session ended but who has a good "remember me" cookie.
pub(crate) async fn recall(req: Request, next: Next) -> Response {
    if check() {
        return next.run(req).await;
    }
    let cookie = req
        .headers()
        .get(axum::http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|h| h.split(';').filter_map(|p| p.trim().split_once('=')).find(|(n, _)| *n == REMEMBER_COOKIE))
        .and_then(|(_, v)| rustvel_crypto::decrypt_string(v));
    if let Some(value) = cookie {
        let parts: Vec<&str> = value.splitn(3, '|').collect();
        if let [table, id, token] = parts[..] {
            if let Ok(id) = id.parse::<i64>() {
                let row = table_row(table, id).await;
                let stored =
                    row.as_ref().and_then(|r| r.get("remember_token")).and_then(Value::as_str).unwrap_or_default();
                if !stored.is_empty() && rustvel_crypto::equals(stored, &rustvel_crypto::sha256_hex(token)) {
                    let session = session::session();
                    session.regenerate();
                    session.put(SESSION_KEY, id);
                } else {
                    rustvel_http::cookie::forget(REMEMBER_COOKIE);
                }
            }
        }
    }
    next.run(req).await
}

async fn table_row(table: &str, id: i64) -> Option<rustvel_db::Row> {
    // Only the configured users table, so a cookie can't point at another one.
    if table != users_table() {
        return None;
    }
    table_query(table).where_("id", id).first().await.ok().flatten()
}

fn table_query(table: &str) -> rustvel_db::Query<rustvel_db::Row> {
    rustvel_db::table(table)
}

/// Signs out and also clears the stored "remember me" token, so a cookie copied from any device stops working.
pub async fn logout_everywhere() -> rustvel_db::Result<()> {
    if let Some(id) = id() {
        rustvel_db::table(&users_table()).where_("id", id).update(json!({ "remember_token": Value::Null })).await?;
    }
    logout();
    Ok(())
}

// ---- Email verification ----

/// The link that verifies a user's email: a signed URL to the `verification.verify` route
/// (`/email/verify/{id}/{hash}`), valid for `auth.verify_minutes` (60).
pub fn verification_url(id: i64, email: &str) -> String {
    let minutes: i64 = rustvel_core::config::get_or("auth.verify_minutes", 60);
    let hash = rustvel_crypto::sha256_hex(&email.to_lowercase());
    crate::signed::signed_route("verification.verify", [id.to_string(), hash], Some(minutes * 60))
}

/// Whether the signed-in user's email is verified (`email_verified_at` is set).
pub async fn verified() -> rustvel_db::Result<bool> {
    let Some(id) = id() else { return Ok(false) };
    let row = rustvel_db::table(&users_table()).where_("id", id).first().await?;
    Ok(row.and_then(|r| r.get("email_verified_at").cloned()).is_some_and(|v| !v.is_null()))
}

/// Marks a user's email verified if `hash` matches it. Returns whether it did.
pub async fn verify_email(id: i64, hash: &str) -> rustvel_db::Result<bool> {
    let Some(row) = rustvel_db::table(&users_table()).where_("id", id).first().await? else { return Ok(false) };
    let email = row.get("email").and_then(Value::as_str).unwrap_or_default().to_lowercase();
    if !rustvel_crypto::equals(&rustvel_crypto::sha256_hex(&email), hash) {
        return Ok(false);
    }
    if row.get("email_verified_at").is_none_or(Value::is_null) {
        rustvel_db::table(&users_table())
            .where_("id", id)
            .update(json!({ "email_verified_at": rustvel_core::time::now() }))
            .await?;
    }
    Ok(true)
}

/// Middleware: signed-in users with a verified email only. Others go to the `verification.notice` route (or get a
/// 409 for JSON).
pub async fn ensure_verified(req: Request, next: Next) -> Response {
    match verified().await {
        Ok(true) => next.run(req).await,
        Ok(false) => {
            let wants_json = context::current().is_some_and(|c| c.wants_json);
            if wants_json || !rustvel_routing::url::has("verification.notice") {
                Error::new(409, "Your email address is not verified.").into_response()
            } else {
                response::redirect(rustvel_routing::url::route("verification.notice", ())).into_response()
            }
        }
        Err(err) => Error::from(err).into_response(),
    }
}

#[cfg(test)]
mod redirect_tests {
    use super::is_local;

    #[test]
    fn only_paths_on_this_site_are_followed() {
        assert!(is_local("/dashboard?tab=1"));
        assert!(!is_local("//evil.com/"));
        assert!(!is_local("/\\evil.com"));
        assert!(!is_local("https://evil.com"));
        assert!(!is_local(""));
    }
}
