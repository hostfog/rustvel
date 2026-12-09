use rustvel::prelude::*;

use crate::models::User;

use super::page;

pub async fn welcome() -> Result {
    let user: Option<User> = auth::user().await?;
    inertia::render("Welcome", json_value!({ "user": user.map(|u| u.public()) }))
}

pub async fn dashboard() -> Result {
    let id = auth::id().ok_or_else(|| abort(401))?;
    let user: User = User::find_or_fail(id).await?;
    page(
        "Dashboard",
        json_value!({
            "stats": {
                "tokens": auth::tokens(id).await?.len(),
                "two_factor": two_factor::enabled(id).await?,
                "verified": user.email_verified_at.is_some(),
            }
        }),
    )
    .await
}
