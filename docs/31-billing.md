# Billing with Stripe

Stripe Checkout, subscriptions, the billing portal and webhooks.

```toml
# config/services.toml
[stripe]
secret = "${STRIPE_SECRET:}"
webhook_secret = "${STRIPE_WEBHOOK_SECRET:}"
```

Add `Box::new(rustvel::billing::SubscriptionsTable)` to your migrations.

## Subscribing

```rust
pub async fn subscribe() -> Result {
    let user: User = auth::user().await?.ok_or_else(|| abort(401))?;
    let url = billing::Checkout::subscription("default", "price_1Pro")
        .for_user(user.id, &user.email)
        .trial_days(14)
        .success_url("https://example.com/billing?done=1")
        .cancel_url("https://example.com/billing")
        .create()
        .await?;
    redirect(url)
}
```

One-off payments: `Checkout::payment("price_1Book", 2)`. Any other Checkout parameter: `.with("allow_promotion_codes", "true")`.

## Webhooks

Stripe tells the app what happened. The route must skip CSRF, so add it with `App::routes`:

```rust
App::new().web(routes::web).routes(|| {
    route::post("/stripe/webhook", billing::webhook);
})
```

The signature is checked against `webhook_secret`. Finished checkouts become rows in `subscriptions`; updates
and cancellations keep them current. Every event is also dispatched as `billing::WebhookReceived`, for the rest:

```rust
event::listen(|billing::WebhookReceived(event)| async move {
    if event["type"] == "invoice.payment_failed" { /* ... */ }
});
```

## Checking and changing

```rust
billing::subscribed(user.id, "default").await?                   // active, trialing, or cancelled but paid up
billing::subscribed_to_price(user.id, "default", "price_1Pro").await?
let sub = billing::subscription(user.id, "default").await?;       // on_trial(), cancelled(), on_grace_period()

billing::swap(user.id, "default", "price_1Team").await?;
billing::cancel(user.id, "default").await?;                       // at the end of the paid period
billing::resume(user.id, "default").await?;
billing::cancel_now(user.id, "default").await?;

let portal = billing::billing_portal(&sub.unwrap().stripe_customer, "https://example.com/billing").await?;
```

`billing::stripe("POST", "/v1/...", &params)` calls any other Stripe API.

## Paddle

Paddle is a merchant of record: it collects sales tax and VAT for you.

```toml
[paddle]
api_key = "${PADDLE_API_KEY:}"
webhook_secret = "${PADDLE_WEBHOOK_SECRET:}"
sandbox = true
```

```rust
use rustvel::billing::paddle;

let url = paddle::checkout("default", "pri_01abc").for_user(user.id, &user.email).create().await?;
redirect(url)

// App::routes, without CSRF
route::post("/paddle/webhook", paddle::webhook);

paddle::subscribed(user.id, "default").await?;
paddle::swap(user.id, "default", "pri_01team").await?;
paddle::cancel(user.id, "default").await?;        // at the end of the billing period
paddle::resume(user.id, "default").await?;
```

Add `Box::new(billing::paddle::PaddleSubscriptionsTable)` to your migrations. Webhooks are checked against
`webhook_secret` and dispatched as `paddle::PaddleWebhookReceived`.
