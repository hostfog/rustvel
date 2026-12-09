use rustvel::prelude::*;

use crate::models::User;

pub async fn welcome() -> Result {
    let user: Option<User> = auth::user().await?;
    view("welcome", context! { user })
}

pub async fn dashboard() -> Result {
    let user: User = auth::user().await?.ok_or_else(|| abort(401))?;
    view("dashboard", context! { user })
}
