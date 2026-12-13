use std::sync::Mutex;

use axum::body::Bytes;
use axum::extract::Path;
use axum::http::{HeaderMap, Method};
use axum::routing::any;
use axum::Router;
use hmac::{Hmac, Mac};
use serde_json::json;

use super::*;

static CALLS: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());

/// Config and the database are global, so the tests take turns.
pub(crate) static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A small Stripe: checkout sessions, and one subscription whose state follows the calls.
async fn fake_stripe() -> String {
    static STATE: Mutex<Option<Value>> = Mutex::new(None);
    async fn handle(method: Method, Path(path): Path<String>, headers: HeaderMap, body: Bytes) -> axum::Json<Value> {
        let body = String::from_utf8_lossy(&body).into_owned();
        let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        CALLS.lock().unwrap().push((format!("{method} /{path}"), body.clone(), auth));
        let mut state = STATE.lock().unwrap();
        let sub = state.get_or_insert_with(|| {
            json!({ "id": "sub_1", "status": "active", "cancel_at_period_end": false, "current_period_end": 4102444800i64,
                    "metadata": { "name": "pro" }, "items": { "data": [{ "id": "si_1", "quantity": 1, "price": { "id": "price_basic" } }] } })
        });
        let reply = match (method.as_str(), path.as_str()) {
            ("POST", "v1/checkout/sessions") => json!({ "id": "cs_1", "url": "https://checkout.stripe.test/cs_1" }),
            ("POST", "v1/billing_portal/sessions") => json!({ "url": "https://billing.stripe.test/p_1" }),
            ("POST", "v1/subscriptions/sub_1") => {
                if body.contains("cancel_at_period_end=true") {
                    sub["cancel_at_period_end"] = json!(true);
                }
                if body.contains("cancel_at_period_end=false") {
                    sub["cancel_at_period_end"] = json!(false);
                }
                if body.contains("price_premium") {
                    sub["items"]["data"][0]["price"]["id"] = json!("price_premium");
                }
                sub.clone()
            }
            ("DELETE", "v1/subscriptions/sub_1") => {
                sub["status"] = json!("canceled");
                sub["ended_at"] = json!(1_700_000_000);
                sub.clone()
            }
            _ => sub.clone(),
        };
        axum::Json(reply)
    }
    let app = Router::new().route("/{*path}", any(handle));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn signed(body: &str, secret: &str) -> String {
    let t = rustvel_core::time::unix();
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{t}.{body}").as_bytes());
    let sig: String = mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect();
    format!("t={t},v1={sig}")
}

fn webhook_request(body: &str, signature: &str) -> Request {
    let mut headers = HeaderMap::new();
    headers.insert("stripe-signature", signature.parse().unwrap());
    Request::new(Method::POST, "/stripe/webhook".parse().unwrap(), headers, Bytes::from(body.to_string()))
}

#[tokio::test]
async fn checkout_webhooks_and_subscription_changes() {
    let _turn = SERIAL.lock().await;
    let base = fake_stripe().await;
    rustvel_core::config::set(rustvel_core::Config::from_sections([(
        "services",
        format!("[stripe]\nsecret = \"sk_test_1\"\nwebhook_secret = \"whsec_1\"\nbase = \"{base}\"").as_str(),
    )]));
    rustvel_db::connect("sqlite::memory:").await.unwrap();
    rustvel_db::migrate::run(&[Box::new(SubscriptionsTable)]).await.unwrap();

    let url = Checkout::subscription("pro", "price_basic")
        .for_user(7, "param@example.com")
        .trial_days(14)
        .success_url("https://app.test/billing?done=1")
        .cancel_url("https://app.test/billing")
        .create()
        .await
        .unwrap();
    assert_eq!(url, "https://checkout.stripe.test/cs_1");
    let (call, body, auth) = CALLS.lock().unwrap()[0].clone();
    assert_eq!(call, "POST /v1/checkout/sessions");
    assert_eq!(auth, "Bearer sk_test_1");
    for part in [
        "mode=subscription",
        "client_reference_id=7",
        "line_items%5B0%5D%5Bprice%5D=price_basic",
        "subscription_data%5Btrial_period_days%5D=14",
    ] {
        assert!(body.contains(part), "{part} in {body}");
    }
    assert_eq!(billing_portal("cus_1", "https://app.test").await.unwrap(), "https://billing.stripe.test/p_1");

    // a forged webhook is refused; a signed one records the subscription
    let completed = json!({ "type": "checkout.session.completed", "data": { "object": {
        "mode": "subscription", "client_reference_id": "7", "customer": "cus_1", "subscription": "sub_1" } } })
    .to_string();
    let forged = webhook(webhook_request(&completed, "t=1,v1=00")).await.unwrap_err();
    assert!(forged.to_string().contains("400"));
    webhook(webhook_request(&completed, &signed(&completed, "whsec_1"))).await.unwrap();
    webhook(webhook_request(&completed, &signed(&completed, "whsec_1"))).await.unwrap();
    assert_eq!(table("subscriptions").count().await.unwrap(), 1, "a repeated webhook adds nothing");

    let sub = subscription(7, "pro").await.unwrap().unwrap();
    assert_eq!((sub.stripe_status.as_str(), sub.stripe_price.as_deref()), ("active", Some("price_basic")));
    assert!(subscribed(7, "pro").await.unwrap());
    assert!(!subscribed(8, "pro").await.unwrap());

    swap(7, "pro", "price_premium").await.unwrap();
    assert!(subscribed_to_price(7, "pro", "price_premium").await.unwrap());

    cancel(7, "pro").await.unwrap();
    let sub = subscription(7, "pro").await.unwrap().unwrap();
    assert!(sub.cancelled() && sub.on_grace_period() && sub.valid(), "{sub:?}");
    resume(7, "pro").await.unwrap();
    assert!(!subscription(7, "pro").await.unwrap().unwrap().cancelled());

    cancel_now(7, "pro").await.unwrap();
    assert!(!subscribed(7, "pro").await.unwrap());

    // Stripe's own updates arrive by webhook too
    let updated = json!({ "type": "customer.subscription.updated", "data": { "object": {
        "id": "sub_1", "status": "past_due", "items": { "data": [{ "price": { "id": "price_basic" }, "quantity": 2 }] } } } })
    .to_string();
    webhook(webhook_request(&updated, &signed(&updated, "whsec_1"))).await.unwrap();
    let sub = subscription(7, "pro").await.unwrap().unwrap();
    assert_eq!((sub.stripe_status.as_str(), sub.quantity), ("past_due", Some(2)));

    // with no webhook secret configured, nothing is trusted
    rustvel_core::config::set(rustvel_core::Config::from_sections([(
        "services",
        format!("[stripe]\nsecret = \"sk_test_1\"\nbase = \"{base}\"").as_str(),
    )]));
    let active = updated.replace("past_due", "active");
    assert!(webhook(webhook_request(&active, "t=1,v1=00")).await.is_err());
    assert_eq!(subscription(7, "pro").await.unwrap().unwrap().stripe_status, "past_due");
}
