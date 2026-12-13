use rustvel::billing;
use rustvel::prelude::*;

use crate::models::User;

use super::page;

/// `(key, name, price shown, features)`. The Stripe price ids are in config/billing.toml.
const PLANS: [(&str, &str, &str, [&str; 3]); 3] = [
    ("starter", "Starter", "£9 a month", ["1 project", "Community support", "Daily backups"]),
    ("team", "Team", "£29 a month", ["10 projects", "Email support", "Hourly backups"]),
    ("business", "Business", "£99 a month", ["Unlimited projects", "Priority support", "Point-in-time restore"]),
];

fn price_id(key: &str) -> String {
    rustvel::core::config::get_or(&format!("billing.{key}_price"), String::new())
}

fn stripe_ready() -> bool {
    !rustvel::core::config::get_or("services.stripe.secret", String::new()).is_empty()
}

pub async fn index() -> Result {
    let id = auth::id().ok_or_else(|| abort(401))?;
    let subscription = billing::subscription(id, "default").await?.filter(|s| s.valid()).map(|s| {
        let plan = PLANS.iter().find(|(key, ..)| s.stripe_price.as_deref() == Some(price_id(key).as_str())).map_or("Custom", |p| p.1);
        json_value!({ "plan": plan, "status": s.stripe_status, "ends_at": s.ends_at, "on_trial": s.on_trial() })
    });
    let plans: Vec<Value> = PLANS
        .iter()
        .map(|(key, name, price, features)| {
            json_value!({ "key": key, "name": name, "price": price, "features": features, "available": !price_id(key).is_empty() })
        })
        .collect();
    page("Billing/Index", json_value!({ "plans": plans, "subscription": subscription, "configured": stripe_ready() })).await
}

pub async fn checkout(req: Request) -> Result {
    let data = req.validate_with(&[("plan", "required|in:starter,team,business")]).await?;
    let price = price_id(data["plan"].as_str().unwrap_or_default());
    if !stripe_ready() || price.is_empty() {
        return redirect(route("billing", ())).with("status", "Stripe isn't set up for that plan yet.");
    }
    let user: User = auth::user().await?.ok_or_else(|| abort(401))?;
    let base = config::<String>("app.url");
    let url = billing::Checkout::subscription("default", &price)
        .for_user(user.id, &user.email)
        .success_url(format!("{base}/billing"))
        .cancel_url(format!("{base}/billing"))
        .create()
        .await?;
    inertia::location(&url)
}

pub async fn portal() -> Result {
    let id = auth::id().ok_or_else(|| abort(401))?;
    let Some(subscription) = billing::subscription(id, "default").await? else {
        return redirect(route("billing", ())).with("status", "There's no subscription to manage yet.");
    };
    let url = billing::billing_portal(&subscription.stripe_customer, &format!("{}/billing", config::<String>("app.url"))).await?;
    inertia::location(&url)
}
