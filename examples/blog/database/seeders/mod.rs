use rustvel::prelude::*;

use crate::models::User;

/// `cargo run -- db:seed` runs this.
pub async fn run() -> rustvel::db::Result<()> {
    let password = hash::make("password").map_err(|e| rustvel::db::Error::Decode(e.to_string()))?;
    User::first_or_create(json_value!({ "name": "Test User", "email": "test@example.com", "password": password }))
        .await?;
    factory::<User>().count(10).create().await?;
    Ok(())
}
