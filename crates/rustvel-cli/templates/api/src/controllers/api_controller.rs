use rustvel::prelude::*;

use crate::jobs::SendWelcomeMail;
use crate::models::User;
use crate::requests::RegisterRequest;
use crate::resources::UserResource;

pub async fn index() -> Result {
    json(json_value!({ "name": config::<String>("app.name"), "status": "ok" }))
}

/// Makes an account and signs it in: the answer holds the token to use from now on.
pub async fn register(req: Request) -> Result {
    let input: RegisterRequest = req.validate().await?;
    let user = User::create(json_value!({
        "name": input.name,
        "email": input.email,
        "password": hash::make(&input.password)?,
    }))
    .await?;
    SendWelcomeMail { user_id: user.id }.dispatch().await?;
    let token = auth::create_token(user.id, input.device.as_deref().unwrap_or("default")).await?;
    json(json_value!({ "token": token, "user": UserResource::to_json(&user) }))
}

/// Swaps an email and password for an API token.
pub async fn create_token(req: Request) -> Result {
    let data = req
        .validate_with(&[("email", "required|email|exists:users,email"), ("password", "required"), ("device", "required|max:100")])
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

/// Revokes every token of the signed-in user.
pub async fn logout() -> Result {
    let id = auth::id().ok_or_else(|| abort(401))?;
    auth::revoke_tokens(id).await?;
    json(json_value!({ "message": "Signed out." }))
}
