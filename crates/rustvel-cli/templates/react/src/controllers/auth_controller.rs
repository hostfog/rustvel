use rustvel::prelude::*;

use crate::jobs::SendWelcomeMail;
use crate::mail::{ResetPasswordMail, VerifyEmailMail};
use crate::models::User;
use crate::requests::{LoginRequest, RegisterRequest, ResetPasswordRequest, TwoFactorChallengeRequest};

pub async fn show_login() -> Result {
    inertia::render("Auth/Login", json_value!({}))
}

pub async fn login(req: Request) -> Result {
    let input: LoginRequest = req.validate().await?;
    let Some(user) = auth::check_credentials::<User>(&input.email, &input.password).await? else {
        return Err(Error::invalid("email", __("auth.failed", &[])));
    };
    let remember = input.remember.unwrap_or(false);
    if two_factor::enabled(user.id).await? {
        two_factor::begin(user.id, remember);
        return redirect(route("two-factor.login", ()));
    }
    if remember {
        auth::remember(&user).await?;
    }
    auth::login(&user);
    auth::redirect_intended(&route("dashboard", ()))
}

pub async fn show_two_factor_challenge() -> Result {
    if two_factor::pending().is_none() {
        return redirect(route("login", ()));
    }
    inertia::render("Auth/TwoFactorChallenge", json_value!({}))
}

/// The second step of signing in: a code from the authenticator app, or a recovery code.
pub async fn two_factor_challenge(req: Request) -> Result {
    let input: TwoFactorChallengeRequest = req.validate().await?;
    let remember = two_factor::pending_remember();
    let Some(id) = two_factor::attempt(&input.code).await? else {
        return Err(Error::invalid("code", "That code didn't work."));
    };
    auth::login_id(id);
    if remember {
        auth::remember(&User::find_or_fail(id).await?).await?;
    }
    auth::redirect_intended(&route("dashboard", ()))
}

pub async fn show_register() -> Result {
    inertia::render("Auth/Register", json_value!({}))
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
    mail::to(&user.email).send(&VerifyEmailMail { link: verification_link(&user) }).await?;
    SendWelcomeMail { user_id: user.id }.dispatch().await?;
    redirect(route("dashboard", ())).with("status", "Welcome aboard!")
}

pub async fn logout() -> Result {
    auth::logout_everywhere().await?;
    redirect("/")
}

pub fn verification_link(user: &User) -> String {
    format!("{}{}", config::<String>("app.url"), auth::verification_url(user.id, &user.email))
}

pub async fn verify_notice() -> Result {
    if auth::verified().await? {
        return redirect(route("dashboard", ()));
    }
    inertia::render("Auth/VerifyEmail", json_value!({}))
}

/// The link in the mail. The `signed` middleware has already checked it wasn't changed and hasn't expired.
pub async fn verify(req: Request) -> Result {
    let id: i64 = req.param("id").and_then(|v| v.parse().ok()).unwrap_or(0);
    abort_if!(auth::id() != Some(id), 403, "This link is for another account.");
    if !auth::verify_email(id, req.param("hash").unwrap_or_default()).await? {
        abort!(403, "This link is for another email address.");
    }
    redirect(route("dashboard", ())).with("status", "Your email address is verified.")
}

pub async fn resend_verification() -> Result {
    let user: User = auth::user().await?.ok_or_else(|| abort(401))?;
    mail::to(&user.email).send(&VerifyEmailMail { link: verification_link(&user) }).await?;
    back().with("status", "A new verification link has been sent to your email address.")
}

pub async fn show_forgot() -> Result {
    inertia::render("Auth/ForgotPassword", json_value!({}))
}

/// Always says the same thing, so the form can't be used to find out who has an account.
pub async fn send_reset_link(req: Request) -> Result {
    let data = req.validate_with(&[("email", "required|email")]).await?;
    let email = data["email"].as_str().unwrap_or_default();
    if User::query().where_("email", email).exists().await? {
        let token = auth::passwords::create_token(email).await?;
        let link = format!("{}{}?email={email}", config::<String>("app.url"), route("password.reset", token.as_str()));
        mail::to(email).send(&ResetPasswordMail { link }).await?;
    }
    back().with("status", "If that address has an account, a reset link is on its way.")
}

pub async fn show_reset(req: Request) -> Result {
    let token = req.param("token").unwrap_or_default();
    inertia::render("Auth/ResetPassword", json_value!({ "token": token, "email": req.query("email") }))
}

pub async fn reset(req: Request) -> Result {
    let input: ResetPasswordRequest = req.validate().await?;
    if !auth::passwords::reset::<User>(&input.email, &input.token, &input.password).await? {
        return Err(Error::invalid("email", "This password reset link is invalid or has expired."));
    }
    redirect(route("login", ())).with("status", "Your password has been reset. Sign in with the new one.")
}
