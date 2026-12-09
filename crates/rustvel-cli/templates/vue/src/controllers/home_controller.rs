use rustvel::prelude::*;

use crate::models::User;

pub async fn welcome() -> Result {
    let user: Option<User> = auth::user().await?;
    inertia::render("Welcome", json_value!({ "user": user.map(|u| u.public()) }))
}

pub async fn dashboard() -> Result {
    let user: User = auth::user().await?.ok_or_else(|| abort(401))?;
    inertia::render("Dashboard", json_value!({ "user": user.public() }))
}
