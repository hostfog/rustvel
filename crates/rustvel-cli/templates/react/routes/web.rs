use rustvel::prelude::*;

use crate::controllers::{
    account_controller as account, auth_controller as auth_pages, billing_controller as billing, home_controller,
    users_controller as users,
};

pub fn web() {
    route::get("/", home_controller::welcome).name("home");

    route::middleware(auth::guest_only).group(|| {
        route::get("/login", auth_pages::show_login).name("login");
        route::post("/login", auth_pages::login).middleware(throttle(5, 1));
        route::get("/two-factor-challenge", auth_pages::show_two_factor_challenge).name("two-factor.login");
        route::post("/two-factor-challenge", auth_pages::two_factor_challenge).middleware(throttle(5, 1));
        route::get("/register", auth_pages::show_register).name("register");
        route::post("/register", auth_pages::register);
        route::get("/forgot-password", auth_pages::show_forgot).name("password.request");
        route::post("/forgot-password", auth_pages::send_reset_link).middleware(throttle(5, 1)).name("password.email");
        route::get("/reset-password/{token}", auth_pages::show_reset).name("password.reset");
        route::post("/reset-password", auth_pages::reset).name("password.update");
    });

    route::middleware(auth::authenticate).group(|| {
        route::get("/email/verify", auth_pages::verify_notice).name("verification.notice");
        route::get("/email/verify/{id}/{hash}", auth_pages::verify).middleware(signed).name("verification.verify");
        route::post("/email/verification-notification", auth_pages::resend_verification)
            .middleware(throttle(6, 1))
            .name("verification.send");
        route::post("/logout", auth_pages::logout).name("logout");
    });

    route::middleware(auth::authenticate).middleware(auth::ensure_verified).group(|| {
        route::get("/dashboard", home_controller::dashboard).name("dashboard");

        route::prefix("/account").group(|| {
            route::get("/profile", account::profile).name("account.profile");
            route::put("/profile", account::update_profile);
            route::get("/security", account::security).name("account.security");
            route::put("/password", account::update_password);
            route::post("/two-factor", account::start_two_factor);
            route::post("/two-factor/confirm", account::confirm_two_factor);
            route::post("/two-factor/recovery-codes", account::renew_recovery_codes);
            route::delete("/two-factor", account::disable_two_factor);
            route::get("/tokens", account::tokens).name("account.tokens");
            route::post("/tokens", account::create_token);
            route::delete("/tokens/{id}", account::revoke_token);
        });

        route::get("/users", users::index).name("users");
        route::get("/data/users", users::data);

        route::get("/billing", billing::index).name("billing");
        route::post("/billing/checkout", billing::checkout);
        route::post("/billing/portal", billing::portal);
    });
}
