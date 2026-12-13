use rustvel::prelude::*;

use crate::models::User;
use crate::requests::{ConfirmTwoFactorRequest, CreateTokenRequest, DisableTwoFactorRequest, UpdatePasswordRequest, UpdateProfileRequest};

use super::auth_controller::verification_link;
use super::page;

async fn current() -> std::result::Result<User, Error> {
    auth::user().await?.ok_or_else(|| abort(401))
}

/// The user's password has to be right before anything sensitive changes.
fn check_password(user: &User, field: &str, password: &str) -> std::result::Result<(), Error> {
    if auth::validate(user, password) {
        Ok(())
    } else {
        Err(Error::invalid(field, "The password is incorrect."))
    }
}

// ---- profile

pub async fn profile() -> Result {
    page("Account/Profile", json_value!({})).await
}

pub async fn update_profile(req: Request) -> Result {
    let user = current().await?;
    let input: UpdateProfileRequest = req.validate().await?;
    // A rule that needs this user's id, so the derive can't hold it.
    req.validate_with(&[("email", format!("unique:users,email,{}", user.id).as_str())]).await?;

    let changed = input.email != user.email;
    User::query()
        .where_("id", user.id)
        .update(json_value!({
            "name": input.name,
            "email": input.email,
            "email_verified_at": if changed { Value::Null } else { json_value!(user.email_verified_at) },
        }))
        .await?;
    if changed {
        let updated = User::find_or_fail(user.id).await?;
        mail::to(&updated.email).send(&crate::mail::VerifyEmailMail { link: verification_link(&updated) }).await?;
        return redirect(route("verification.notice", ())).with("status", "Confirm your new email address with the link we sent.");
    }
    redirect(route("account.profile", ())).with("status", "Profile saved.")
}

// ---- password and two-factor

pub async fn security() -> Result {
    let id = auth::id().ok_or_else(|| abort(401))?;
    let recovery_codes: Vec<String> = session().pull::<String>("recovery_codes").map(|c| c.split(' ').map(str::to_string).collect()).unwrap_or_default();
    page(
        "Account/Security",
        json_value!({
            "two_factor": {
                "enabled": two_factor::enabled(id).await?,
                "recovery_codes_left": two_factor::recovery_codes_left(id).await?,
                "setup": two_factor::pending_setup(id).await?,
            },
            "recovery_codes": recovery_codes,
        }),
    )
    .await
}

pub async fn update_password(req: Request) -> Result {
    let user = current().await?;
    let input: UpdatePasswordRequest = req.validate().await?;
    check_password(&user, "current_password", &input.current_password)?;
    User::query().where_("id", user.id).update(json_value!({ "password": hash::make(&input.password)? })).await?;
    redirect(route("account.security", ())).with("status", "Password changed.")
}

pub async fn start_two_factor() -> Result {
    two_factor::enable(auth::id().ok_or_else(|| abort(401))?).await?;
    redirect(route("account.security", ()))
}

pub async fn confirm_two_factor(req: Request) -> Result {
    let input: ConfirmTwoFactorRequest = req.validate().await?;
    let id = auth::id().ok_or_else(|| abort(401))?;
    let Some(codes) = two_factor::confirm(id, &input.code).await? else {
        return Err(Error::invalid("code", "That code didn't work."));
    };
    redirect(route("account.security", ())).with("status", "Two-factor sign in is on.").with("recovery_codes", codes.join(" "))
}

pub async fn renew_recovery_codes() -> Result {
    let codes = two_factor::regenerate_recovery_codes(auth::id().ok_or_else(|| abort(401))?).await?;
    redirect(route("account.security", ())).with("recovery_codes", codes.join(" "))
}

pub async fn disable_two_factor(req: Request) -> Result {
    let user = current().await?;
    let input: DisableTwoFactorRequest = req.validate().await?;
    check_password(&user, "password", &input.password)?;
    two_factor::disable(user.id).await?;
    redirect(route("account.security", ())).with("status", "Two-factor sign in is off.")
}

// ---- API tokens

pub async fn tokens() -> Result {
    let id = auth::id().ok_or_else(|| abort(401))?;
    page("Account/Tokens", json_value!({ "tokens": auth::tokens(id).await?, "new_token": session().pull::<String>("new_token") })).await
}

pub async fn create_token(req: Request) -> Result {
    let input: CreateTokenRequest = req.validate().await?;
    let token = auth::create_token(auth::id().ok_or_else(|| abort(401))?, &input.name).await?;
    redirect(route("account.tokens", ())).with("new_token", token)
}

pub async fn revoke_token(req: Request) -> Result {
    let id: i64 = req.param("id").and_then(|v| v.parse().ok()).ok_or_else(|| abort(404))?;
    auth::revoke_token(auth::id().ok_or_else(|| abort(401))?, id).await?;
    redirect(route("account.tokens", ())).with("status", "Token revoked.")
}
