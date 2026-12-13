//! Paddle Billing: Paddle is the merchant of record, so it handles sales tax and VAT for you.
//!
//! ```toml
//! # config/services.toml
//! [paddle]
//! api_key = "${PADDLE_API_KEY:}"
//! webhook_secret = "${PADDLE_WEBHOOK_SECRET:}"
//! sandbox = true
//! ```
//!
//! ```ignore
//! let url = paddle::checkout("default", "pri_01abc").for_user(user.id, &user.email).create().await?;
//! redirect(url)
//!
//! route::post("/paddle/webhook", paddle::webhook);      // in App::routes, without CSRF
//!
//! paddle::subscribed(user.id, "default").await?;
//! paddle::cancel(user.id, "default").await?;
//! ```
//!
//! Add `Box::new(billing::paddle::PaddleSubscriptionsTable)` to your migrations.

use std::sync::OnceLock;

use hmac::{Hmac, Mac};
use rustvel_db::{table, Migration, Schema};
use rustvel_http::{Error, Request};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;

use crate::Result;

fn setting(key: &str, default: &str) -> String {
    rustvel_core::config::get_or(&format!("services.paddle.{key}"), default.to_string())
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

fn failed(message: impl std::fmt::Display) -> Error {
    tracing::error!("paddle: {message}");
    Error::new(502, "The payment service didn't answer. Please try again.")
}

/// Calls the Paddle API; returns its `data`.
pub async fn paddle(method: &str, path: &str, body: Option<Value>) -> Result<Value> {
    let sandbox: bool = rustvel_core::config::get_or("services.paddle.sandbox", false);
    let default = if sandbox { "https://sandbox-api.paddle.com" } else { "https://api.paddle.com" };
    let url = format!("{}{path}", setting("base", default));
    let mut request = match method {
        "GET" => client().get(url),
        "PATCH" => client().patch(url),
        _ => client().post(url),
    };
    request = request.bearer_auth(setting("api_key", ""));
    if let Some(body) = body {
        request = request.header("content-type", "application/json").body(body.to_string());
    }
    let res = request.send().await.map_err(failed)?;
    let status = res.status();
    let reply: Value = res.json().await.map_err(failed)?;
    if !status.is_success() {
        return Err(failed(format!("{path} answered {status}: {}", reply["error"]["detail"])));
    }
    Ok(reply["data"].clone())
}

/// A Paddle checkout for a subscription called `name`.
pub fn checkout(name: &str, price: &str) -> Checkout {
    Checkout { name: name.to_string(), items: vec![(price.to_string(), 1)], user: None, email: None }
}

pub struct Checkout {
    name: String,
    items: Vec<(String, u32)>,
    user: Option<i64>,
    email: Option<String>,
}

impl Checkout {
    pub fn quantity(mut self, quantity: u32) -> Self {
        if let Some(item) = self.items.first_mut() {
            item.1 = quantity;
        }
        self
    }

    pub fn for_user(mut self, user_id: i64, email: &str) -> Self {
        self.user = Some(user_id);
        self.email = Some(email.to_string());
        self
    }

    /// Makes the transaction and returns the checkout URL (your default payment link in Paddle).
    pub async fn create(self) -> Result<String> {
        let items: Vec<Value> =
            self.items.iter().map(|(price, qty)| json!({ "price_id": price, "quantity": qty })).collect();
        let mut body = json!({ "items": items, "custom_data": { "user_id": self.user, "name": self.name } });
        if let Some(email) = &self.email {
            let customer = paddle("POST", "/customers", Some(json!({ "email": email }))).await;
            if let Ok(customer) = customer {
                body["customer_id"] = customer["id"].clone();
            }
        }
        let transaction = paddle("POST", "/transactions", Some(body)).await?;
        transaction["checkout"]["url"].as_str().map(str::to_string).ok_or_else(|| failed("no checkout url"))
    }
}

/// A row of the `paddle_subscriptions` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaddleSubscription {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    pub paddle_id: String,
    pub customer_id: String,
    pub status: String,
    pub price_id: Option<String>,
    pub quantity: Option<i64>,
    pub trial_ends_at: Option<String>,
    pub ends_at: Option<String>,
}

impl PaddleSubscription {
    pub fn valid(&self) -> bool {
        matches!(self.status.as_str(), "active" | "trialing" | "past_due") || self.on_grace_period()
    }

    pub fn on_trial(&self) -> bool {
        self.status == "trialing"
    }

    pub fn cancelled(&self) -> bool {
        self.ends_at.is_some()
    }

    pub fn on_grace_period(&self) -> bool {
        self.status != "canceled" && self.ends_at.as_deref().is_some_and(|end| end > rustvel_core::time::now().as_str())
    }
}

pub async fn subscription(user_id: i64, name: &str) -> Result<Option<PaddleSubscription>> {
    let row =
        table("paddle_subscriptions").where_("user_id", user_id).where_("name", name).latest("id").first().await?;
    Ok(row.and_then(|r| rustvel_db::from_row(r).ok()))
}

pub async fn subscribed(user_id: i64, name: &str) -> Result<bool> {
    Ok(subscription(user_id, name).await?.is_some_and(|s| s.valid()))
}

async fn existing(user_id: i64, name: &str) -> Result<PaddleSubscription> {
    subscription(user_id, name).await?.ok_or_else(|| Error::status(404))
}

/// Cancels at the end of the billing period.
pub async fn cancel(user_id: i64, name: &str) -> Result<()> {
    let sub = existing(user_id, name).await?;
    let reply = paddle(
        "POST",
        &format!("/subscriptions/{}/cancel", sub.paddle_id),
        Some(json!({ "effective_from": "next_billing_period" })),
    )
    .await?;
    sync(&reply).await
}

pub async fn cancel_now(user_id: i64, name: &str) -> Result<()> {
    let sub = existing(user_id, name).await?;
    let reply = paddle(
        "POST",
        &format!("/subscriptions/{}/cancel", sub.paddle_id),
        Some(json!({ "effective_from": "immediately" })),
    )
    .await?;
    sync(&reply).await
}

/// Takes back a cancellation that hasn't happened yet.
pub async fn resume(user_id: i64, name: &str) -> Result<()> {
    let sub = existing(user_id, name).await?;
    let reply =
        paddle("PATCH", &format!("/subscriptions/{}", sub.paddle_id), Some(json!({ "scheduled_change": null })))
            .await?;
    sync(&reply).await
}

pub async fn swap(user_id: i64, name: &str, price: &str) -> Result<()> {
    let sub = existing(user_id, name).await?;
    let reply = paddle(
        "PATCH",
        &format!("/subscriptions/{}", sub.paddle_id),
        Some(json!({
            "items": [{ "price_id": price, "quantity": sub.quantity.unwrap_or(1) }],
            "proration_billing_mode": "prorated_immediately",
        })),
    )
    .await?;
    sync(&reply).await
}

/// Paddle's times are RFC 3339: `2026-12-31T10:00:00.000Z` → `2026-12-31 10:00:00`.
fn stamp(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    Some(text.get(..19)?.replace('T', " "))
}

async fn sync(sub: &Value) -> Result<()> {
    let ends_at = if sub["status"] == "canceled" {
        stamp(&sub["canceled_at"]).or_else(|| Some(rustvel_core::time::now()))
    } else if sub["scheduled_change"]["action"] == "cancel" {
        stamp(&sub["scheduled_change"]["effective_at"])
    } else {
        None
    };
    let trial = sub["items"][0]["trial_dates"]["ends_at"].clone();
    table("paddle_subscriptions")
        .where_("paddle_id", sub["id"].as_str().unwrap_or_default())
        .update(json!({
            "status": sub["status"],
            "price_id": sub["items"][0]["price"]["id"],
            "quantity": sub["items"][0]["quantity"],
            "trial_ends_at": stamp(&trial),
            "ends_at": ends_at,
            "updated_at": rustvel_core::time::now(),
        }))
        .await?;
    Ok(())
}

/// Every Paddle webhook, after the signature checks out.
#[derive(Debug, Clone)]
pub struct PaddleWebhookReceived(pub Value);

/// Checks a `Paddle-Signature` header: `ts=<time>;h1=<hmac>`, signed over `"<time>:<body>"`, at most 5 minutes old.
pub fn verify_signature(body: &[u8], header: &str, secret: &str) -> bool {
    let mut time = None;
    let mut signatures = Vec::new();
    for part in header.split(';') {
        match part.split_once('=') {
            Some(("ts", t)) => time = t.parse::<i64>().ok(),
            Some(("h1", s)) => signatures.push(s),
            _ => {}
        }
    }
    let Some(time) = time else { return false };
    if (rustvel_core::time::unix() - time).abs() > 300 {
        return false;
    }
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else { return false };
    mac.update(format!("{time}:").as_bytes());
    mac.update(body);
    let expected: String = mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect();
    signatures.iter().any(|s| crate::constant_eq(s, &expected))
}

/// The webhook route: `route::post("/paddle/webhook", billing::paddle::webhook)`.
pub async fn webhook(req: Request) -> rustvel_http::Result {
    let secret = setting("webhook_secret", "");
    // Without a secret anyone could post a webhook, so refuse them all until one is set.
    if secret.is_empty() {
        tracing::error!("paddle: webhook refused: `services.paddle.webhook_secret` isn't set");
        return Err(Error::new(400, "Invalid signature."));
    }
    if !verify_signature(req.body(), req.header("paddle-signature").unwrap_or(""), &secret) {
        return Err(Error::new(400, "Invalid signature."));
    }
    let event: Value = serde_json::from_slice(req.body()).map_err(|_| Error::new(400, "Invalid payload."))?;
    let sub = &event["data"];
    match event["event_type"].as_str().unwrap_or("") {
        "subscription.created" => {
            let user_id = sub["custom_data"]["user_id"].as_i64().unwrap_or(0);
            let paddle_id = sub["id"].as_str().unwrap_or_default();
            if user_id > 0 && table("paddle_subscriptions").where_("paddle_id", paddle_id).count().await? == 0 {
                let now = rustvel_core::time::now();
                table("paddle_subscriptions")
                    .insert(json!({
                        "user_id": user_id,
                        "name": sub["custom_data"]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("default"),
                        "paddle_id": paddle_id,
                        "customer_id": sub["customer_id"],
                        "status": sub["status"],
                        "created_at": now,
                        "updated_at": now,
                    }))
                    .await?;
            }
            sync(sub).await?;
        }
        kind if kind.starts_with("subscription.") => sync(sub).await?,
        _ => {}
    }
    rustvel_events::dispatch(PaddleWebhookReceived(event)).await;
    rustvel_http::response::text("Webhook handled")
}

/// The `paddle_subscriptions` table.
pub struct PaddleSubscriptionsTable;

impl Migration for PaddleSubscriptionsTable {
    fn name(&self) -> &'static str {
        "0001_01_01_000006_create_paddle_subscriptions_table"
    }

    fn up(&self, s: &mut Schema) {
        s.create("paddle_subscriptions", |t| {
            t.id();
            t.foreign_id("user_id");
            t.string("name", 100);
            t.string("paddle_id", 255).unique();
            t.string("customer_id", 255);
            t.string("status", 50);
            t.string("price_id", 255).nullable();
            t.integer("quantity").nullable();
            t.datetime("trial_ends_at").nullable();
            t.datetime("ends_at").nullable();
            t.timestamps();
            t.index(&["user_id", "name"]);
        });
    }

    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("paddle_subscriptions");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::body::Bytes;
    use axum::extract::Path;
    use axum::http::{HeaderMap, Method};
    use axum::routing::any;
    use axum::Router;

    use super::*;

    async fn fake_paddle() -> String {
        static SUB: Mutex<Option<Value>> = Mutex::new(None);
        async fn handle(method: Method, Path(path): Path<String>, body: Bytes) -> axum::Json<Value> {
            let body: Value = serde_json::from_slice(&body).unwrap_or_default();
            let mut sub = SUB.lock().unwrap();
            let sub = sub.get_or_insert_with(|| {
                json!({ "id": "sub_1", "status": "active", "customer_id": "ctm_1", "custom_data": { "user_id": 7, "name": "pro" },
                        "items": [{ "price": { "id": "pri_basic" }, "quantity": 1 }], "scheduled_change": null })
            });
            let data = match (method.as_str(), path.as_str()) {
                ("POST", "customers") => json!({ "id": "ctm_1" }),
                ("POST", "transactions") => {
                    assert_eq!(body["custom_data"]["user_id"], 7);
                    json!({ "id": "txn_1", "checkout": { "url": "https://pay.paddle.test/txn_1" } })
                }
                ("POST", "subscriptions/sub_1/cancel") if body["effective_from"] == "immediately" => {
                    sub["status"] = json!("canceled");
                    sub["canceled_at"] = json!("2026-01-01T00:00:00Z");
                    sub.clone()
                }
                ("POST", "subscriptions/sub_1/cancel") => {
                    sub["scheduled_change"] = json!({ "action": "cancel", "effective_at": "2099-01-01T00:00:00.000Z" });
                    sub.clone()
                }
                ("PATCH", "subscriptions/sub_1") => {
                    if body.get("scheduled_change").is_some() {
                        sub["scheduled_change"] = Value::Null;
                    }
                    if let Some(price) = body["items"][0]["price_id"].as_str() {
                        sub["items"][0]["price"]["id"] = json!(price);
                    }
                    sub.clone()
                }
                _ => sub.clone(),
            };
            axum::Json(json!({ "data": data }))
        }
        let app = Router::new().route("/{*path}", any(handle));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn signed(body: &str) -> HeaderMap {
        let ts = rustvel_core::time::unix();
        let mut mac = Hmac::<Sha256>::new_from_slice(b"pdl_secret").unwrap();
        mac.update(format!("{ts}:{body}").as_bytes());
        let h1: String = mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect();
        let mut headers = HeaderMap::new();
        headers.insert("paddle-signature", format!("ts={ts};h1={h1}").parse().unwrap());
        headers
    }

    fn request(body: &str, headers: HeaderMap) -> Request {
        Request::new(Method::POST, "/paddle/webhook".parse().unwrap(), headers, Bytes::from(body.to_string()))
    }

    #[tokio::test]
    async fn checkout_webhooks_and_changes() {
        let _turn = crate::tests::SERIAL.lock().await;
        let base = fake_paddle().await;
        rustvel_core::config::set(rustvel_core::Config::from_sections([(
            "services",
            format!("[paddle]\napi_key = \"pdl_key\"\nwebhook_secret = \"pdl_secret\"\nbase = \"{base}\"").as_str(),
        )]));
        rustvel_db::connect("sqlite::memory:").await.unwrap();
        rustvel_db::migrate::run(&[Box::new(PaddleSubscriptionsTable)]).await.unwrap();

        let url = checkout("pro", "pri_basic").for_user(7, "param@example.com").create().await.unwrap();
        assert_eq!(url, "https://pay.paddle.test/txn_1");

        let created = json!({ "event_type": "subscription.created", "data": {
            "id": "sub_1", "status": "active", "customer_id": "ctm_1", "custom_data": { "user_id": 7, "name": "pro" },
            "items": [{ "price": { "id": "pri_basic" }, "quantity": 1 }] } })
        .to_string();
        assert!(webhook(request(&created, HeaderMap::new())).await.is_err(), "unsigned is refused");
        webhook(request(&created, signed(&created))).await.unwrap();
        assert!(subscribed(7, "pro").await.unwrap());

        swap(7, "pro", "pri_premium").await.unwrap();
        assert_eq!(subscription(7, "pro").await.unwrap().unwrap().price_id.as_deref(), Some("pri_premium"));
        cancel(7, "pro").await.unwrap();
        let sub = subscription(7, "pro").await.unwrap().unwrap();
        assert!(sub.cancelled() && sub.on_grace_period() && sub.valid());
        resume(7, "pro").await.unwrap();
        assert!(!subscription(7, "pro").await.unwrap().unwrap().cancelled());
        cancel_now(7, "pro").await.unwrap();
        assert!(!subscribed(7, "pro").await.unwrap());

        // with no webhook secret configured, nothing is trusted
        rustvel_core::config::set(rustvel_core::Config::from_sections([(
            "services",
            format!("[paddle]\napi_key = \"pdl_key\"\nbase = \"{base}\"").as_str(),
        )]));
        let forged = created.replace("sub_1", "sub_2").replace("\"user_id\":7", "\"user_id\":8");
        assert!(webhook(request(&forged, HeaderMap::new())).await.is_err());
        assert!(!subscribed(8, "pro").await.unwrap());
    }
}
