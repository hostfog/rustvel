//! Billing: Stripe (Checkout, subscriptions, the billing portal and webhooks), and Paddle in
//! the [`paddle`] module.
//!
//! `config/services.toml`:
//!
//! ```toml
//! [stripe]
//! secret = "${STRIPE_SECRET:}"
//! webhook_secret = "${STRIPE_WEBHOOK_SECRET:}"
//! ```
//!
//! ```ignore
//! // send the user to Stripe's checkout page
//! let url = Checkout::subscription("default", "price_123")
//!     .for_user(user.id, &user.email)
//!     .success_url(url("/billing?done=1"))
//!     .cancel_url(url("/billing"))
//!     .create()
//!     .await?;
//! redirect(url)
//!
//! // Stripe tells the app what happened. Add the route without CSRF (`App::routes`, not `App::web`):
//! route::post("/stripe/webhook", billing::webhook);
//!
//! // then, anywhere
//! if billing::subscribed(user.id, "default").await? { ... }
//! billing::cancel(user.id, "default").await?;       // at the end of the paid period
//! ```
//!
//! Every webhook is also dispatched as a [`WebhookReceived`] event, for anything Billing doesn't track.

pub mod paddle;

use std::sync::OnceLock;

use hmac::{Hmac, Mac};
use rustvel_db::{table, Migration, Schema};
use rustvel_http::{Error, Request};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;

pub type Result<T> = std::result::Result<T, Error>;

fn setting(key: &str, default: &str) -> String {
    rustvel_core::config::get_or(&format!("services.stripe.{key}"), default.to_string())
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

fn failed(message: impl std::fmt::Display) -> Error {
    tracing::error!("stripe: {message}");
    Error::new(502, "The payment service didn't answer. Please try again.")
}

/// Calls the Stripe API with form parameters (`line_items[0][price]` style keys).
pub async fn stripe(method: &str, path: &str, params: &[(String, String)]) -> Result<Value> {
    let base = setting("base", "https://api.stripe.com");
    let body: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{}={}", rustvel_storage::aws_encode(k, false), rustvel_storage::aws_encode(v, false)))
        .collect();
    let request = match method {
        "GET" => client().get(format!("{base}{path}?{}", body.join("&"))),
        "DELETE" => client().delete(format!("{base}{path}")),
        _ => client()
            .post(format!("{base}{path}"))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body.join("&")),
    };
    let res = request.bearer_auth(setting("secret", "")).send().await.map_err(failed)?;
    let status = res.status();
    let reply: Value = res.json().await.map_err(failed)?;
    if !status.is_success() {
        return Err(failed(format!("{path} answered {status}: {}", reply["error"]["message"])));
    }
    Ok(reply)
}

fn pair(k: &str, v: impl ToString) -> (String, String) {
    (k.to_string(), v.to_string())
}

/// A Stripe Checkout page: a subscription or a one-off payment.
pub struct Checkout {
    mode: &'static str,
    name: String,
    prices: Vec<(String, u32)>,
    params: Vec<(String, String)>,
}

impl Checkout {
    /// A subscription to `price`, stored under `name` (`default` for most apps).
    pub fn subscription(name: &str, price: &str) -> Self {
        Self { mode: "subscription", name: name.to_string(), prices: vec![(price.to_string(), 1)], params: Vec::new() }
    }

    /// A one-off payment for `quantity` of `price`.
    pub fn payment(price: &str, quantity: u32) -> Self {
        Self { mode: "payment", name: String::new(), prices: vec![(price.to_string(), quantity)], params: Vec::new() }
    }

    /// Links the checkout to your user, so the webhook knows whose subscription it is.
    pub fn for_user(mut self, user_id: i64, email: &str) -> Self {
        self.params.push(pair("client_reference_id", user_id));
        self.params.push(pair("customer_email", email));
        self
    }

    /// Bills an existing Stripe customer instead of making one.
    pub fn customer(mut self, customer_id: &str) -> Self {
        self.params.retain(|(k, _)| k != "customer_email");
        self.params.push(pair("customer", customer_id));
        self
    }

    pub fn trial_days(mut self, days: u32) -> Self {
        self.params.push(pair("subscription_data[trial_period_days]", days));
        self
    }

    pub fn success_url(mut self, url: impl Into<String>) -> Self {
        self.params.push(pair("success_url", url.into()));
        self
    }

    pub fn cancel_url(mut self, url: impl Into<String>) -> Self {
        self.params.push(pair("cancel_url", url.into()));
        self
    }

    /// Any other Checkout Session parameter: `.with("allow_promotion_codes", "true")`.
    pub fn with(mut self, key: &str, value: &str) -> Self {
        self.params.push(pair(key, value));
        self
    }

    /// Makes the session and returns the URL to send the browser to.
    pub async fn create(self) -> Result<String> {
        let mut params = self.params;
        params.push(pair("mode", self.mode));
        for (i, (price, quantity)) in self.prices.iter().enumerate() {
            params.push(pair(&format!("line_items[{i}][price]"), price));
            params.push(pair(&format!("line_items[{i}][quantity]"), quantity));
        }
        if self.mode == "subscription" {
            params.push(pair("subscription_data[metadata][name]", &self.name));
        }
        let session = stripe("POST", "/v1/checkout/sessions", &params).await?;
        session["url"].as_str().map(str::to_string).ok_or_else(|| failed("no url in the checkout session"))
    }
}

/// The Stripe-hosted page where a customer updates cards, sees invoices and cancels.
pub async fn billing_portal(customer_id: &str, return_url: &str) -> Result<String> {
    let session =
        stripe("POST", "/v1/billing_portal/sessions", &[pair("customer", customer_id), pair("return_url", return_url)])
            .await?;
    session["url"].as_str().map(str::to_string).ok_or_else(|| failed("no url in the portal session"))
}

/// A row of the `subscriptions` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    pub stripe_id: String,
    pub stripe_customer: String,
    pub stripe_status: String,
    pub stripe_price: Option<String>,
    pub quantity: Option<i64>,
    pub trial_ends_at: Option<String>,
    pub ends_at: Option<String>,
}

impl Subscription {
    /// Paid up, trialing, or cancelled but still inside the paid period.
    pub fn valid(&self) -> bool {
        matches!(self.stripe_status.as_str(), "active" | "trialing") || self.on_grace_period()
    }

    pub fn on_trial(&self) -> bool {
        self.stripe_status == "trialing"
    }

    pub fn cancelled(&self) -> bool {
        self.ends_at.is_some()
    }

    /// Cancelled, with time left before it ends.
    pub fn on_grace_period(&self) -> bool {
        self.ends_at.as_deref().is_some_and(|end| end > rustvel_core::time::now().as_str())
            && self.stripe_status != "canceled"
    }
}

pub async fn subscription(user_id: i64, name: &str) -> Result<Option<Subscription>> {
    let row = table("subscriptions").where_("user_id", user_id).where_("name", name).latest("id").first().await?;
    Ok(row.and_then(|r| rustvel_db::from_row(r).ok()))
}

/// Whether the user has a valid subscription called `name`, optionally to one price.
pub async fn subscribed(user_id: i64, name: &str) -> Result<bool> {
    Ok(subscription(user_id, name).await?.is_some_and(|s| s.valid()))
}

pub async fn subscribed_to_price(user_id: i64, name: &str, price: &str) -> Result<bool> {
    Ok(subscription(user_id, name).await?.is_some_and(|s| s.valid() && s.stripe_price.as_deref() == Some(price)))
}

/// Cancels at the end of the period already paid for.
pub async fn cancel(user_id: i64, name: &str) -> Result<()> {
    let Some(sub) = subscription(user_id, name).await? else { return Ok(()) };
    let reply =
        stripe("POST", &format!("/v1/subscriptions/{}", sub.stripe_id), &[pair("cancel_at_period_end", "true")])
            .await?;
    sync(&reply).await
}

/// Cancels straight away.
pub async fn cancel_now(user_id: i64, name: &str) -> Result<()> {
    let Some(sub) = subscription(user_id, name).await? else { return Ok(()) };
    let reply = stripe("DELETE", &format!("/v1/subscriptions/{}", sub.stripe_id), &[]).await?;
    sync(&reply).await
}

/// Undoes [`cancel`] while still in the grace period.
pub async fn resume(user_id: i64, name: &str) -> Result<()> {
    let Some(sub) = subscription(user_id, name).await? else { return Ok(()) };
    let reply =
        stripe("POST", &format!("/v1/subscriptions/{}", sub.stripe_id), &[pair("cancel_at_period_end", "false")])
            .await?;
    sync(&reply).await
}

/// Moves the subscription to another price.
pub async fn swap(user_id: i64, name: &str, price: &str) -> Result<()> {
    let Some(sub) = subscription(user_id, name).await? else { return Err(Error::status(404)) };
    let current = stripe("GET", &format!("/v1/subscriptions/{}", sub.stripe_id), &[]).await?;
    let item = current["items"]["data"][0]["id"].as_str().unwrap_or_default().to_string();
    let reply = stripe(
        "POST",
        &format!("/v1/subscriptions/{}", sub.stripe_id),
        &[pair("items[0][id]", item), pair("items[0][price]", price), pair("proration_behavior", "create_prorations")],
    )
    .await?;
    sync(&reply).await
}

fn stamp(value: &Value) -> Option<String> {
    value.as_i64().map(|t| rustvel_core::time::DateTime::from_unix(t).to_string())
}

/// Writes a Stripe subscription object into the `subscriptions` table.
async fn sync(sub: &Value) -> Result<()> {
    let stripe_id = sub["id"].as_str().unwrap_or_default();
    let ends_at = if sub["status"] == "canceled" {
        stamp(&sub["ended_at"]).or_else(|| Some(rustvel_core::time::now()))
    } else if sub["cancel_at_period_end"] == true {
        stamp(&sub["current_period_end"]).or_else(|| stamp(&sub["items"]["data"][0]["current_period_end"]))
    } else {
        None
    };
    table("subscriptions")
        .where_("stripe_id", stripe_id)
        .update(json!({
            "stripe_status": sub["status"],
            "stripe_price": sub["items"]["data"][0]["price"]["id"],
            "quantity": sub["items"]["data"][0]["quantity"],
            "trial_ends_at": stamp(&sub["trial_end"]),
            "ends_at": ends_at,
            "updated_at": rustvel_core::time::now(),
        }))
        .await?;
    Ok(())
}

/// Every webhook Stripe sends, after the signature checks out.
#[derive(Debug, Clone)]
pub struct WebhookReceived(pub Value);

/// Checks a `Stripe-Signature` header: `t=<time>,v1=<hmac>`, signed over `"<time>.<body>"`, at most 5 minutes old.
pub fn verify_signature(body: &[u8], header: &str, secret: &str) -> bool {
    let mut time = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.split_once('=') {
            Some(("t", t)) => time = t.parse::<i64>().ok(),
            Some(("v1", s)) => signatures.push(s),
            _ => {}
        }
    }
    let Some(time) = time else { return false };
    if (rustvel_core::time::unix() - time).abs() > 300 {
        return false;
    }
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else { return false };
    mac.update(format!("{time}.").as_bytes());
    mac.update(body);
    let expected: String = mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect();
    signatures.iter().any(|s| constant_eq(s, &expected))
}

pub(crate) fn constant_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The webhook route: `route::post("/stripe/webhook", billing::webhook)`.
pub async fn webhook(req: Request) -> rustvel_http::Result {
    let secret = setting("webhook_secret", "");
    // Without a secret anyone could post a webhook, so refuse them all until one is set.
    if secret.is_empty() {
        tracing::error!("stripe: webhook refused: `services.stripe.webhook_secret` isn't set");
        return Err(Error::new(400, "Invalid signature."));
    }
    if !verify_signature(req.body(), req.header("stripe-signature").unwrap_or(""), &secret) {
        return Err(Error::new(400, "Invalid signature."));
    }
    let event: Value = serde_json::from_slice(req.body()).map_err(|_| Error::new(400, "Invalid payload."))?;
    let object = &event["data"]["object"];
    match event["type"].as_str().unwrap_or("") {
        "checkout.session.completed" if object["mode"] == "subscription" => {
            let user_id: i64 = object["client_reference_id"].as_str().and_then(|id| id.parse().ok()).unwrap_or(0);
            let stripe_id = object["subscription"].as_str().unwrap_or_default();
            if user_id > 0 && table("subscriptions").where_("stripe_id", stripe_id).count().await? == 0 {
                let sub = stripe("GET", &format!("/v1/subscriptions/{stripe_id}"), &[]).await?;
                let now = rustvel_core::time::now();
                table("subscriptions")
                    .insert(json!({
                        "user_id": user_id,
                        "name": sub["metadata"]["name"].as_str().filter(|n| !n.is_empty()).unwrap_or("default"),
                        "stripe_id": stripe_id,
                        "stripe_customer": object["customer"],
                        "stripe_status": sub["status"],
                        "created_at": now,
                        "updated_at": now,
                    }))
                    .await?;
                sync(&sub).await?;
            }
        }
        "customer.subscription.updated" | "customer.subscription.deleted" | "customer.subscription.created" => {
            sync(object).await?;
        }
        _ => {}
    }
    rustvel_events::dispatch(WebhookReceived(event)).await;
    rustvel_http::response::text("Webhook handled")
}

/// The `subscriptions` table. Add `Box::new(billing::SubscriptionsTable)` to your migrations.
pub struct SubscriptionsTable;

impl Migration for SubscriptionsTable {
    fn name(&self) -> &'static str {
        "0001_01_01_000004_create_subscriptions_table"
    }

    fn up(&self, s: &mut Schema) {
        s.create("subscriptions", |t| {
            t.id();
            t.foreign_id("user_id");
            t.string("name", 100);
            t.string("stripe_id", 255).unique();
            t.string("stripe_customer", 255);
            t.string("stripe_status", 50);
            t.string("stripe_price", 255).nullable();
            t.integer("quantity").nullable();
            t.datetime("trial_ends_at").nullable();
            t.datetime("ends_at").nullable();
            t.timestamps();
            t.index(&["user_id", "name"]);
        });
    }

    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("subscriptions");
    }
}

#[cfg(test)]
mod tests;
