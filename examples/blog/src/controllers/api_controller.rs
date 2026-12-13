use rustvel::prelude::*;

use crate::models::User;
use crate::resources::UserResource;

/// Swaps an email and password for an API token: `Authorization: Bearer <token>`.
pub async fn create_token(req: Request) -> Result {
    let data = req
        .validate_with(&[
            ("email", "required|email|exists:users,email"),
            ("password", "required"),
            ("device", "required|max:100"),
        ])
        .await?;
    let user = User::first_where("email", &data["email"]).await?;
    let Some(user) = user.filter(|u| auth::validate(u, data["password"].as_str().unwrap_or_default())) else {
        return Err(Error::invalid("email", __("auth.failed", &[])));
    };
    let token = auth::create_token(user.id, data["device"].as_str().unwrap_or_default()).await?;
    json(json_value!({ "token": token }))
}

pub async fn user() -> Result {
    let user: User = auth::user().await?.ok_or_else(|| abort(401))?;
    UserResource::make(&user)
}
