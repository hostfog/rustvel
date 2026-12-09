use rustvel::prelude::*;

use crate::models::User;
use crate::requests::{CreateTokenRequest, LoginRequest, RegisterRequest};

/// Every page of the React app is this one HTML shell; the browser's router takes it from there.
pub async fn shell() -> Result {
    view("spa", context! {})
}

fn signed_in_as(user: Option<&User>) -> Result {
    json(json_value!({ "user": user.map(|u| u.public()) }))
}

/// Who is signed in, for the app to ask once when it starts.
pub async fn me() -> Result {
    let user: Option<User> = auth::user().await?;
    signed_in_as(user.as_ref())
}

pub async fn login(req: Request) -> Result {
    let input: LoginRequest = req.validate().await?;
    let Some(user) = auth::attempt::<User>(&input.email, &input.password).await? else {
        return Err(Error::invalid("email", __("auth.failed", &[])));
    };
    if input.remember.unwrap_or(false) {
        auth::remember(&user).await?;
    }
    signed_in_as(Some(&user))
}

pub async fn register(req: Request) -> Result {
    let input: RegisterRequest = req.validate().await?;
    let user = User::create(json_value!({
        "name": input.name,
        "email": input.email,
        "password": hash::make(&input.password)?,
    }))
    .await?;
    auth::login(&user);
    signed_in_as(Some(&user))
}

pub async fn logout() -> Result {
    auth::logout_everywhere().await?;
    json(json_value!({ "ok": true }))
}

pub async fn tokens() -> Result {
    let id = auth::id().ok_or_else(|| abort(401))?;
    json(json_value!({ "data": auth::tokens(id).await? }))
}

pub async fn create_token(req: Request) -> Result {
    let input: CreateTokenRequest = req.validate().await?;
    let token = auth::create_token(auth::id().ok_or_else(|| abort(401))?, &input.name).await?;
    json(json_value!({ "token": token }))
}

pub async fn revoke_token(req: Request) -> Result {
    let id: i64 = req.param("id").and_then(|v| v.parse().ok()).ok_or_else(|| abort(404))?;
    auth::revoke_token(auth::id().ok_or_else(|| abort(401))?, id).await?;
    json(json_value!({ "ok": true }))
}
