//! An OAuth 2 server: let other apps sign in with your users' accounts and call your API.
//!
//! ```ignore
//! App::new().web(routes::web).api(routes::api).oauth()
//!
//! // which scopes exist (shown on the approval page)
//! oauth::scopes(&[("posts:read", "Read your posts"), ("posts:write", "Write posts for you")]);
//!
//! // protect API routes
//! route::get("/me", me).middleware(oauth::guard()).middleware(oauth::needs("posts:read"));
//! ```
//!
//! Make a client with `cargo run -- oauth:client "My app" https://app.example.com/callback`. It supports the
//! authorization code grant (with PKCE for apps that can't keep a secret), refresh tokens, client credentials for
//! machine-to-machine calls, and token revocation. Add `Box::new(oauth::OAuthTables)` to your migrations.
//!
//! | Route | What |
//! |---|---|
//! | `GET /oauth/authorize` | the approval page (signed-in users) |
//! | `POST /oauth/authorize`, `DELETE /oauth/authorize` | approve or deny |
//! | `POST /oauth/token` | trade a code, a refresh token or client credentials for an access token |
//! | `POST /oauth/revoke` | revoke a token |

use std::sync::RwLock;

use axum::extract::Request as AxumRequest;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine;
use rustvel_db::{table, Migration, Schema};
use rustvel_http::{response, session, Error, Request};
use rustvel_routing::{route, Middleware};
use serde_json::{json, Map, Value};
use sha2::Digest;

static SCOPES: RwLock<Vec<(String, String)>> = RwLock::new(Vec::new());

tokio::task_local! {
    static GRANTED: Granted;
}

#[derive(Clone)]
struct Granted {
    client: i64,
    scopes: Vec<String>,
}

/// The scopes clients may ask for, with what the user is told about each.
pub fn scopes(list: &[(&str, &str)]) {
    *SCOPES.write().unwrap_or_else(|e| e.into_inner()) =
        list.iter().map(|(n, d)| (n.to_string(), d.to_string())).collect();
}

fn known_scope(name: &str) -> Option<String> {
    SCOPES.read().unwrap_or_else(|e| e.into_inner()).iter().find(|(n, _)| n == name).map(|(_, d)| d.clone())
}

fn setting(key: &str, default: i64) -> i64 {
    rustvel_core::config::get_or(&format!("oauth.{key}"), default)
}

fn hash(token: &str) -> String {
    rustvel_crypto::sha256_hex(token)
}

fn later(seconds: i64) -> String {
    rustvel_core::time::DateTime::from_unix(rustvel_core::time::unix() + seconds).to_string()
}

fn now() -> String {
    rustvel_core::time::now()
}

/// Makes a client. `redirect` is one URL or several separated by commas; `confidential` clients get a secret
/// (returned once), public ones (mobile and single-page apps) must use PKCE.
pub async fn create_client(
    name: &str,
    redirect: &str,
    confidential: bool,
    user_id: Option<i64>,
) -> rustvel_db::Result<(i64, Option<String>)> {
    let secret = confidential.then(|| rustvel_crypto::random_string(40));
    let id = table("oauth_clients")
        .insert_get_id(json!({
            "name": name,
            "secret": secret.as_deref().map(hash),
            "redirect": redirect,
            "user_id": user_id,
            "revoked": false,
            "created_at": now(),
            "updated_at": now(),
        }))
        .await?;
    Ok((id, secret))
}

async fn client(id: &str) -> rustvel_db::Result<Option<Value>> {
    let Ok(id) = id.parse::<i64>() else { return Ok(None) };
    let row = table("oauth_clients").where_("id", id).where_("revoked", false).first().await?;
    Ok(row.map(Value::Object))
}

fn redirect_allowed(client: &Value, uri: &str) -> bool {
    client["redirect"].as_str().unwrap_or("").split(',').any(|r| r.trim() == uri)
}

fn requested_scopes(text: &str) -> Result<Vec<String>, Error> {
    let scopes: Vec<String> = text.split([' ', '+', ',']).filter(|s| !s.is_empty()).map(str::to_string).collect();
    match scopes.iter().find(|s| known_scope(s).is_none() && *s != "*") {
        Some(bad) => Err(Error::new(400, format!("The scope `{bad}` doesn't exist."))),
        None => Ok(scopes),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub(crate) fn web_routes() {
    route::get("/oauth/authorize", authorize).name("oauth.authorize");
    route::post("/oauth/authorize", approve).name("oauth.approve");
    route::delete("/oauth/authorize", deny).name("oauth.deny");
}

pub(crate) fn plain_routes() {
    route::post("/oauth/token", token).name("oauth.token");
    route::post("/oauth/revoke", revoke).name("oauth.revoke");
}

/// What the approval page is asking about, kept in the session between showing it and the answer.
const PENDING: &str = "_oauth_request";

async fn authorize(req: Request) -> rustvel_http::Result {
    if crate::auth::id().is_none() {
        // The key `auth::redirect_intended` reads, so signing in comes back here.
        session::session().put("_intended", req.uri().to_string());
        return response::redirect("/login");
    }
    let q = |name: &str| req.query(name).unwrap_or_default();
    if q("response_type") != "code" {
        return Err(Error::new(400, "Only response_type=code is supported."));
    }
    let client = client(&q("client_id")).await?.ok_or_else(|| Error::new(400, "Unknown client."))?;
    let redirect = q("redirect_uri");
    if !redirect_allowed(&client, &redirect) {
        return Err(Error::new(400, "That redirect URI isn't registered for this client."));
    }
    if client["secret"].is_null() && q("code_challenge").is_empty() {
        return Err(Error::new(400, "Public clients must use PKCE (code_challenge)."));
    }
    let scopes = requested_scopes(&q("scope"))?;
    let pending = json!({
        "client_id": client["id"],
        "redirect_uri": redirect,
        "scopes": scopes,
        "state": q("state"),
        "code_challenge": q("code_challenge"),
        "code_challenge_method": req.query("code_challenge_method").unwrap_or_else(|| "plain".into()),
    });
    // Each approval page gets its own id, so a second `GET /oauth/authorize` (another tab, or one a hostile page
    // loads behind the user's back) can't swap in a different client before they click Authorize.
    let request = rustvel_crypto::random_string(32);
    let mut all: Map<String, Value> = session::session().get(PENDING).unwrap_or_default();
    while all.len() >= 5 {
        let Some(extra) = all.keys().next().cloned() else { break }; // keep at most a few open pages
        all.remove(&extra);
    }
    all.insert(request.clone(), pending);
    session::session().put(PENDING, &all);

    if rustvel_view::exists("oauth/authorize") {
        return rustvel_view::view(
            "oauth/authorize",
            rustvel_view::context! { client, scopes => scope_list(&scopes), request },
        );
    }
    let token = session::csrf_token();
    let items: String = scope_list(&scopes).iter().map(|(_, d)| format!("<li>{}</li>", escape(d))).collect();
    response::html(format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Authorize {name}</title><link rel="stylesheet" href="/css/app.css"></head>
<body><main><div class="card"><h1>Authorize {name}</h1>
<p><strong>{name}</strong> is asking to use your account.</p>{list}
<form method="post" action="/oauth/authorize" style="display:inline"><input type="hidden" name="_token" value="{token}"><input type="hidden" name="request" value="{request}"><button>Authorize</button></form>
<form method="post" action="/oauth/authorize" style="display:inline"><input type="hidden" name="_token" value="{token}"><input type="hidden" name="_method" value="DELETE"><input type="hidden" name="request" value="{request}"><button class="link">Cancel</button></form>
</div></main></body></html>"#,
        name = escape(client["name"].as_str().unwrap_or("An app")),
        list = if items.is_empty() { String::new() } else { format!("<p>It will be able to:</p><ul>{items}</ul>") },
    ))
}

fn scope_list(scopes: &[String]) -> Vec<(String, String)> {
    scopes.iter().map(|s| (s.clone(), known_scope(s).unwrap_or_else(|| "Everything".into()))).collect()
}

fn back_to(uri: &str, params: &[(&str, &str)]) -> rustvel_http::Result {
    let query: Vec<String> = params
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}={}", rustvel_storage::aws_encode(v, false)))
        .collect();
    let join = if uri.contains('?') { '&' } else { '?' };
    response::redirect(format!("{uri}{join}{}", query.join("&")))
}

/// The request the user is answering, named by the page's hidden `request` field; it can be answered once.
fn take_pending(req: &Request) -> Option<Value> {
    let id = req.input("request")?;
    let mut all: Map<String, Value> = session::session().get(PENDING)?;
    let pending = all.remove(&id)?;
    session::session().put(PENDING, &all);
    Some(pending)
}

async fn approve(req: Request) -> rustvel_http::Result {
    let user = crate::auth::id().ok_or_else(|| Error::status(401))?;
    let pending = take_pending(&req).ok_or_else(|| Error::new(400, "Nothing to approve."))?;
    let code = rustvel_crypto::random_string(40);
    table("oauth_auth_codes")
        .insert(json!({
            "id": hash(&code),
            "client_id": pending["client_id"],
            "user_id": user,
            "scopes": pending["scopes"].to_string(),
            "redirect_uri": pending["redirect_uri"],
            "code_challenge": pending["code_challenge"],
            "code_challenge_method": pending["code_challenge_method"],
            "revoked": false,
            "expires_at": later(600),
        }))
        .await?;
    let uri = pending["redirect_uri"].as_str().unwrap_or_default();
    back_to(uri, &[("code", &code), ("state", pending["state"].as_str().unwrap_or(""))])
}

async fn deny(req: Request) -> rustvel_http::Result {
    let pending = take_pending(&req).ok_or_else(|| Error::new(400, "Nothing to deny."))?;
    let uri = pending["redirect_uri"].as_str().unwrap_or_default();
    back_to(uri, &[("error", "access_denied"), ("state", pending["state"].as_str().unwrap_or(""))])
}

fn oauth_error(status: u16, error: &str, description: &str) -> rustvel_http::Result {
    let mut res = response::json(json!({ "error": error, "error_description": description }))?;
    *res.status_mut() = axum::http::StatusCode::from_u16(status).unwrap_or(axum::http::StatusCode::BAD_REQUEST);
    Ok(res)
}

/// The client, checked by secret (from the form or HTTP Basic auth). Public clients have none to check.
async fn authenticated_client(
    req: &Request,
    form: &serde_json::Map<String, Value>,
) -> rustvel_db::Result<Option<Value>> {
    let field = |k: &str| form.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let (mut id, mut secret) = (field("client_id"), field("client_secret"));
    if let Some(basic) = req.header("authorization").and_then(|h| h.strip_prefix("Basic ")) {
        let decoded = base64::engine::general_purpose::STANDARD.decode(basic.trim()).unwrap_or_default();
        if let Some((i, s)) = String::from_utf8_lossy(&decoded).split_once(':') {
            (id, secret) = (i.to_string(), s.to_string());
        }
    }
    let Some(client) = client(&id).await? else { return Ok(None) };
    match client["secret"].as_str() {
        Some(stored) if !rustvel_crypto::equals(stored, &hash(&secret)) => Ok(None),
        _ => Ok(Some(client)),
    }
}

async fn issue(client: i64, user: Option<i64>, scopes: &Value, refresh: bool) -> rustvel_http::Result {
    let ttl = setting("token_minutes", 60) * 60;
    let access = rustvel_crypto::random_string(60);
    table("oauth_access_tokens")
        .insert(json!({
            "id": hash(&access),
            "client_id": client,
            "user_id": user,
            "scopes": scopes.to_string(),
            "revoked": false,
            "created_at": now(),
            "expires_at": later(ttl),
        }))
        .await?;
    let mut body = json!({
        "token_type": "Bearer",
        "expires_in": ttl,
        "access_token": access,
        "scope": scopes.as_array().map(|s| s.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default(),
    });
    if refresh {
        let token = rustvel_crypto::random_string(60);
        table("oauth_refresh_tokens")
            .insert(json!({
                "id": hash(&token),
                "access_token_id": hash(&access),
                "revoked": false,
                "expires_at": later(setting("refresh_days", 30) * 86_400),
            }))
            .await?;
        body["refresh_token"] = token.into();
    }
    let mut res = response::json(body)?;
    res.headers_mut().insert("cache-control", "no-store".parse().unwrap());
    Ok(res)
}

fn pkce_ok(row: &Value, verifier: &str) -> bool {
    let challenge = row["code_challenge"].as_str().unwrap_or("");
    if challenge.is_empty() {
        return true;
    }
    let expected = match row["code_challenge_method"].as_str() {
        Some("S256") => {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()))
        }
        _ => verifier.to_string(),
    };
    !verifier.is_empty() && rustvel_crypto::equals(challenge, &expected)
}

async fn token(req: Request) -> rustvel_http::Result {
    let form = req.all();
    let field = |k: &str| form.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let Some(client) = authenticated_client(&req, &form).await? else {
        return oauth_error(401, "invalid_client", "Client authentication failed.");
    };
    let client_id = client["id"].as_i64().unwrap_or(0);
    match field("grant_type").as_str() {
        "authorization_code" => {
            let row = table("oauth_auth_codes").where_("id", hash(&field("code"))).first().await?.map(Value::Object);
            let Some(row) =
                row.filter(|r| r["revoked"] != true && r["revoked"] != 1 && r["client_id"].as_i64() == Some(client_id))
            else {
                return oauth_error(400, "invalid_grant", "The code is invalid or was already used.");
            };
            if row["expires_at"].as_str().unwrap_or("") < now().as_str()
                || row["redirect_uri"].as_str() != Some(&field("redirect_uri"))
            {
                return oauth_error(400, "invalid_grant", "The code expired or the redirect URI doesn't match.");
            }
            if !pkce_ok(&row, &field("code_verifier")) {
                return oauth_error(400, "invalid_grant", "The code verifier doesn't match.");
            }
            // A code works once, even when two requests race for it.
            let used = table("oauth_auth_codes")
                .where_("id", row["id"].clone())
                .where_("revoked", false)
                .update(json!({ "revoked": true }))
                .await?;
            if used == 0 {
                return oauth_error(400, "invalid_grant", "The code is invalid or was already used.");
            }
            let scopes: Value = serde_json::from_str(row["scopes"].as_str().unwrap_or("[]")).unwrap_or_default();
            issue(client_id, row["user_id"].as_i64(), &scopes, true).await
        }
        "refresh_token" => {
            let row = table("oauth_refresh_tokens")
                .where_("id", hash(&field("refresh_token")))
                .first()
                .await?
                .map(Value::Object);
            let Some(row) = row.filter(|r| r["revoked"] != true && r["revoked"] != 1) else {
                return oauth_error(400, "invalid_grant", "The refresh token is invalid.");
            };
            let access = table("oauth_access_tokens")
                .where_("id", row["access_token_id"].clone())
                .first()
                .await?
                .map(Value::Object);
            let Some(access) = access.filter(|a| a["client_id"].as_i64() == Some(client_id)) else {
                return oauth_error(400, "invalid_grant", "The refresh token belongs to another client.");
            };
            // A revoked access token (revoke_client_for, or rotation) takes its refresh token with it.
            if access["revoked"] == true || access["revoked"] == 1 {
                return oauth_error(400, "invalid_grant", "The refresh token is invalid.");
            }
            if row["expires_at"].as_str().unwrap_or("") < now().as_str() {
                return oauth_error(400, "invalid_grant", "The refresh token expired.");
            }
            // Rotate: the old pair stops working.
            let rotated = table("oauth_refresh_tokens")
                .where_("id", row["id"].clone())
                .where_("revoked", false)
                .update(json!({ "revoked": true }))
                .await?;
            if rotated == 0 {
                return oauth_error(400, "invalid_grant", "The refresh token is invalid.");
            }
            table("oauth_access_tokens").where_("id", access["id"].clone()).update(json!({ "revoked": true })).await?;
            let scopes: Value = serde_json::from_str(access["scopes"].as_str().unwrap_or("[]")).unwrap_or_default();
            issue(client_id, access["user_id"].as_i64(), &scopes, true).await
        }
        "client_credentials" => {
            if client["secret"].is_null() {
                return oauth_error(400, "unauthorized_client", "Public clients can't use client credentials.");
            }
            let scopes = match requested_scopes(&field("scope")) {
                Ok(s) => s,
                Err(_) => return oauth_error(400, "invalid_scope", "Unknown scope."),
            };
            issue(client_id, None, &json!(scopes), false).await
        }
        _ => oauth_error(400, "unsupported_grant_type", "Use authorization_code, refresh_token or client_credentials."),
    }
}

async fn revoke(req: Request) -> rustvel_http::Result {
    let form = req.all();
    if authenticated_client(&req, &form).await?.is_none() {
        return oauth_error(401, "invalid_client", "Client authentication failed.");
    }
    let id = hash(form.get("token").and_then(Value::as_str).unwrap_or(""));
    table("oauth_access_tokens").where_("id", id.clone()).update(json!({ "revoked": true })).await?;
    table("oauth_refresh_tokens").where_("id", id.clone()).update(json!({ "revoked": true })).await?;
    table("oauth_refresh_tokens").where_("access_token_id", id).update(json!({ "revoked": true })).await?;
    response::json(json!({}))
}

/// Revokes every token a user gave to a client: "disconnect this app".
pub async fn revoke_client_for(user_id: i64, client_id: i64) -> rustvel_db::Result<u64> {
    table("oauth_access_tokens")
        .where_("user_id", user_id)
        .where_("client_id", client_id)
        .update(json!({ "revoked": true }))
        .await
}

/// Middleware: a valid access token (`Authorization: Bearer ...`). The token's user becomes the signed-in user.
pub fn guard() -> Guard {
    Guard
}

#[derive(Debug, Clone)]
pub struct Guard;

impl Middleware for Guard {
    async fn handle(&self, req: AxumRequest, next: Next) -> Response {
        let unauthorized = || {
            let mut res = Error::new(401, "Unauthenticated.").into_response();
            res.headers_mut().insert("www-authenticate", "Bearer".parse().unwrap());
            res
        };
        let Some(token) =
            req.headers().get("authorization").and_then(|h| h.to_str().ok()).and_then(|h| h.strip_prefix("Bearer "))
        else {
            return unauthorized();
        };
        let row = match table("oauth_access_tokens").where_("id", hash(token.trim())).first().await {
            Ok(row) => row,
            Err(err) => return Error::Internal(err.into()).into_response(),
        };
        let Some(row) = row.filter(|r| {
            r["revoked"] != true && r["revoked"] != 1 && r["expires_at"].as_str().unwrap_or("") > now().as_str()
        }) else {
            return unauthorized();
        };
        let granted = Granted {
            client: row["client_id"].as_i64().unwrap_or(0),
            scopes: serde_json::from_str(row["scopes"].as_str().unwrap_or("[]")).unwrap_or_default(),
        };
        let run = GRANTED.scope(granted, next.run(req));
        match row["user_id"].as_i64() {
            Some(user) => crate::auth::acting_as(user, run).await,
            None => run.await,
        }
    }

    fn name(&self) -> String {
        "oauth".into()
    }
}

/// Middleware after [`guard`]: 403 unless the token has every one of these scopes (`*` has them all).
pub fn needs(scopes: &str) -> Needs {
    Needs { scopes: scopes.split([',', ' ']).filter(|s| !s.is_empty()).map(str::to_string).collect() }
}

#[derive(Debug, Clone)]
pub struct Needs {
    scopes: Vec<String>,
}

impl Middleware for Needs {
    async fn handle(&self, req: AxumRequest, next: Next) -> Response {
        if self.scopes.iter().all(|s| token_can(s)) {
            next.run(req).await
        } else {
            Error::new(403, "The token doesn't have the scope for this.").into_response()
        }
    }

    fn name(&self) -> String {
        format!("scopes:{}", self.scopes.join(","))
    }
}

/// Whether the current request's token has a scope.
pub fn token_can(scope: &str) -> bool {
    GRANTED.try_with(|g| g.scopes.iter().any(|s| s == scope || s == "*")).unwrap_or(false)
}

/// The client behind the current request's token.
pub fn client_id() -> Option<i64> {
    GRANTED.try_with(|g| g.client).ok()
}

/// The `oauth_*` tables.
pub struct OAuthTables;

impl Migration for OAuthTables {
    fn name(&self) -> &'static str {
        "0001_01_01_000007_create_oauth_tables"
    }

    fn up(&self, s: &mut Schema) {
        s.create("oauth_clients", |t| {
            t.id();
            t.big_integer("user_id").nullable();
            t.string("name", 255);
            t.string("secret", 100).nullable();
            t.text("redirect");
            t.boolean("revoked").default(false);
            t.timestamps();
        });
        s.create("oauth_auth_codes", |t| {
            t.string("id", 100);
            t.big_integer("client_id");
            t.big_integer("user_id");
            t.text("scopes");
            t.text("redirect_uri");
            t.string("code_challenge", 128).nullable();
            t.string("code_challenge_method", 10).nullable();
            t.boolean("revoked").default(false);
            t.datetime("expires_at");
            t.primary(&["id"]);
        });
        s.create("oauth_access_tokens", |t| {
            t.string("id", 100);
            t.big_integer("client_id");
            t.big_integer("user_id").nullable();
            t.text("scopes");
            t.boolean("revoked").default(false);
            t.datetime("created_at");
            t.datetime("expires_at");
            t.primary(&["id"]);
            t.index(&["user_id"]);
        });
        s.create("oauth_refresh_tokens", |t| {
            t.string("id", 100);
            t.string("access_token_id", 100);
            t.boolean("revoked").default(false);
            t.datetime("expires_at");
            t.primary(&["id"]);
            t.index(&["access_token_id"]);
        });
    }

    fn down(&self, s: &mut Schema) {
        for name in ["oauth_refresh_tokens", "oauth_access_tokens", "oauth_auth_codes", "oauth_clients"] {
            s.drop_if_exists(name);
        }
    }
}
